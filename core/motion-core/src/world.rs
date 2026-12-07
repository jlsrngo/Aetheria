//! Simulation World & Fixed-Timestep Execution Pipeline (`world.rs`).
//!
//! Unifies Motion IR, Transform Hierarchy, 16-Op Motion Kernel, FK/IK Kinematics,
//! Physics Kernel, Cloth Simulation, and Deterministic Caching & Replay into one
//! coherent engine lifecycle:
//! `UniversalMotionDoc -> MotionIrProgram -> SimulationWorld::step_fixed() -> WorldSnapshot`.

use crate::contract::UniversalMotionDoc;
use crate::kernel::{compose_hierarchy, evaluate_motion_op, KinematicChain, TransformState};
use crate::motion_ir::{parse_universal_doc_to_ir, MotionIrProgram};
use crate::physics::{ClothSim, ContactEvent, PhysicsWorld, RigidBodyState};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Immutable snapshot of the Simulation World at a specific simulation timestamp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSnapshot {
    pub time: f32,
    pub step_index: u64,
    pub transforms: BTreeMap<String, TransformState>,
    pub contacts: Vec<ContactEvent>,
}

/// Unified Motion + Physics Simulation World.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationWorld {
    pub sim_time: f32,
    pub fixed_dt: f32,
    pub step_index: u64,
    pub program: Option<MotionIrProgram>,
    pub parents: BTreeMap<String, Option<String>>,
    pub eval_order: Vec<String>,
    pub local_states: BTreeMap<String, TransformState>,
    pub world_states: BTreeMap<String, TransformState>,
    pub physics: PhysicsWorld,
    pub cloths: BTreeMap<String, ClothSim>,
    pub chains: BTreeMap<String, KinematicChain>,
    pub cache: Vec<WorldSnapshot>,
}

impl Default for SimulationWorld {
    fn default() -> Self {
        Self {
            sim_time: 0.0,
            fixed_dt: 1.0 / 60.0,
            step_index: 0,
            program: None,
            parents: BTreeMap::new(),
            eval_order: Vec::new(),
            local_states: BTreeMap::new(),
            world_states: BTreeMap::new(),
            physics: PhysicsWorld::default(),
            cloths: BTreeMap::new(),
            chains: BTreeMap::new(),
            cache: Vec::new(),
        }
    }
}

impl SimulationWorld {
    /// Constructs a live `SimulationWorld` directly from a compiled `MotionIrProgram`.
    pub fn from_ir_program(ir: MotionIrProgram) -> Self {
        let mut world = Self {
            fixed_dt: ir.solver.fixed_dt,
            eval_order: ir.eval_order.clone(),
            physics: PhysicsWorld {
                gravity: ir.solver.gravity,
                solver_iterations: ir.solver.solver_iterations,
                ..Default::default()
            },
            ..Default::default()
        };
        for (id, ent) in &ir.entities {
            world.parents.insert(id.clone(), ent.parent.clone());
            let st = TransformState {
                pos: ent.initial_pos,
                rot: ent.initial_rot,
                scale: ent.initial_scale,
                linear_vel: Vec3::ZERO,
                angular_vel: Vec3::ZERO,
            };
            world.local_states.insert(id.clone(), st);
            if ent.dynamic_physics {
                world.physics.add_body(RigidBodyState::dynamic_sphere(
                    id.clone(),
                    ent.initial_pos,
                    0.5,
                    ent.mass,
                ));
            }
        }
        world.world_states =
            compose_hierarchy(&world.eval_order, &world.parents, &world.local_states);
        world.program = Some(ir);
        world
    }

    /// Compiles a `UniversalMotionDoc` through the full Motion Grammar -> Parser -> Motion IR ->
    /// Semantic Analysis pipeline into a live `SimulationWorld`.
    pub fn from_universal_doc(doc: &UniversalMotionDoc) -> Result<Self, String> {
        let ir = parse_universal_doc_to_ir(doc)?;
        Ok(Self::from_ir_program(ir))
    }

    pub fn add_entity(
        &mut self,
        id: impl Into<String>,
        parent: Option<String>,
        state: TransformState,
    ) {
        let id_s = id.into();
        self.parents.insert(id_s.clone(), parent);
        self.local_states.insert(id_s.clone(), state);
        if !self.eval_order.contains(&id_s) {
            self.eval_order.push(id_s);
        }
        self.world_states = compose_hierarchy(&self.eval_order, &self.parents, &self.local_states);
    }

    /// Executes one deterministic fixed-timestep tick of Motion Kernel + Physics Kernel + Cloth.
    pub fn step_fixed(&mut self) -> WorldSnapshot {
        self.sim_time += self.fixed_dt;
        self.step_index += 1;

        // 1. Evaluate Motion IR operations for kinematic entities
        if let Some(ref ir) = self.program {
            let mut updated_locals = BTreeMap::new();
            for (id, ent) in &ir.entities {
                updated_locals.insert(
                    id.clone(),
                    TransformState {
                        pos: ent.initial_pos,
                        rot: ent.initial_rot,
                        scale: ent.initial_scale,
                        linear_vel: Vec3::ZERO,
                        angular_vel: Vec3::ZERO,
                    },
                );
            }
            let prev_world = self.world_states.clone();
            for op in &ir.ops {
                if let Some(base) = updated_locals.get(&op.target).copied() {
                    let next = evaluate_motion_op(op, base, &prev_world, self.sim_time);
                    updated_locals.insert(op.target.clone(), next);
                }
            }
            self.local_states = updated_locals;
        }

        // 2. Step Physics Kernel (rigid bodies, collisions, joints, springs)
        let substeps = self
            .program
            .as_ref()
            .map(|p| p.solver.substeps)
            .unwrap_or(2)
            .max(1);
        let sub_dt = self.fixed_dt / substeps as f32;
        for _ in 0..substeps {
            self.physics.step(sub_dt);
        }

        // 3. Step PBD Cloth simulations
        let g = self.physics.gravity;
        for cloth in self.cloths.values_mut() {
            cloth.step(self.fixed_dt, g, 6);
        }

        // 4. Sync physics body states into local_states & compose world hierarchy
        for (id, body) in &self.physics.bodies {
            if !body.is_static {
                self.local_states.insert(
                    id.clone(),
                    TransformState {
                        pos: body.pos,
                        rot: body.rot,
                        scale: self
                            .local_states
                            .get(id)
                            .map(|s| s.scale)
                            .unwrap_or(Vec3::ONE),
                        linear_vel: body.linear_vel,
                        angular_vel: body.angular_vel,
                    },
                );
                if !self.eval_order.contains(id) {
                    self.eval_order.push(id.clone());
                    self.parents.insert(id.clone(), None);
                }
            }
        }
        self.world_states = compose_hierarchy(&self.eval_order, &self.parents, &self.local_states);

        WorldSnapshot {
            time: self.sim_time,
            step_index: self.step_index,
            transforms: self.world_states.clone(),
            contacts: self.physics.last_contacts.clone(),
        }
    }

    /// Bakes a deterministic simulation cache from `0..=duration` for instant scrubbing/replay.
    pub fn bake(&mut self, duration: f32) -> usize {
        self.cache.clear();
        let steps = ((duration.max(0.0) / self.fixed_dt).ceil() as usize).clamp(1, 36_000);
        for _ in 0..steps {
            let snap = self.step_fixed();
            self.cache.push(snap);
        }
        self.cache.len()
    }

    /// Samples a baked snapshot by timestamp `t` with O(1) lookup.
    pub fn sample_cached(&self, t: f32) -> Option<&WorldSnapshot> {
        if self.cache.is_empty() {
            return None;
        }
        let idx = ((t.max(0.0) / self.fixed_dt).round() as usize).min(self.cache.len() - 1);
        self.cache.get(idx)
    }

    pub fn entity_world_transform(&self, id: &str) -> Option<TransformState> {
        self.world_states.get(id).copied().or_else(|| {
            self.physics.bodies.get(id).map(|b| TransformState {
                pos: b.pos,
                rot: b.rot,
                scale: Vec3::ONE,
                linear_vel: b.linear_vel,
                angular_vel: b.angular_vel,
            })
        })
    }

    pub fn reset_body_pose(&mut self, id: &str, pos: Vec3, rot: Quat) {
        if let Some(b) = self.physics.bodies.get_mut(id) {
            b.pos = pos;
            b.rot = rot;
            b.linear_vel = Vec3::ZERO;
            b.angular_vel = Vec3::ZERO;
        }
    }
}
