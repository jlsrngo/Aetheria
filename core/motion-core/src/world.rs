//! Simulation World & Fixed-Timestep Execution Pipeline (`world.rs`).
//!
//! Unifies Motion IR, Transform Hierarchy, 16-Op Motion Kernel, FK/IK Kinematics,
//! Physics Kernel, Cloth Simulation, and Deterministic Caching & Replay into one
//! coherent engine lifecycle:
//! `UniversalMotionDoc -> MotionIrProgram -> SimulationWorld::step_fixed() -> WorldSnapshot`.

use crate::contract::UniversalMotionDoc;
use crate::jolt_physics::{BodyCreationSettings, JoltPhysicsSystem, MotionType};
use crate::kernel::{compose_hierarchy, evaluate_motion_op, KinematicChain, TransformState};
use crate::motion_ir::{parse_universal_doc_to_ir, MotionIrProgram, MotionOpKind};
use crate::physics::{ClothSim, ColliderShape, ContactEvent, PhysicsWorld, RigidBodyState};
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
    /// Authoritative pure-Rust JoltPhysics backend unified inside `SimulationWorld` (`M <--> P`).
    #[serde(default)]
    pub jolt: Option<JoltPhysicsSystem>,
    pub cloths: BTreeMap<String, ClothSim>,
    pub chains: BTreeMap<String, KinematicChain>,
    #[serde(default)]
    pub chain_targets: BTreeMap<String, Vec3>,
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
            jolt: None,
            cloths: BTreeMap::new(),
            chains: BTreeMap::new(),
            chain_targets: BTreeMap::new(),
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

    pub fn add_chain(&mut self, id: impl Into<String>, chain: KinematicChain) {
        self.chains.insert(id.into(), chain);
    }

    pub fn set_chain_target(&mut self, chain_id: impl Into<String>, target: Vec3) {
        self.chain_targets.insert(chain_id.into(), target);
    }

    /// Enables the authoritative pure-Rust `JoltPhysicsSystem` backend inside `SimulationWorld`,
    /// installing a static ground plane at `ground_y` and migrating any dynamic rigid bodies.
    pub fn enable_jolt_physics(&mut self, ground_y: f32) -> &mut JoltPhysicsSystem {
        let mut jolt = JoltPhysicsSystem::new();
        jolt.gravity = self.physics.gravity;
        jolt.add_body(BodyCreationSettings::static_plane(
            "ground_plane",
            Vec3::Y,
            ground_y,
        ));
        for (id, body) in &self.physics.bodies {
            if !body.is_static {
                let settings = match body.collider {
                    ColliderShape::Box { half_extents } => BodyCreationSettings::dynamic_box(
                        id.clone(),
                        body.pos,
                        half_extents.max(Vec3::splat(0.05)),
                        body.mass.max(0.1),
                    ),
                    ColliderShape::Sphere { radius } => BodyCreationSettings::dynamic_sphere(
                        id.clone(),
                        body.pos,
                        radius.max(0.05),
                        body.mass.max(0.1),
                    ),
                    _ => BodyCreationSettings::dynamic_sphere(
                        id.clone(),
                        body.pos,
                        0.25,
                        body.mass.max(0.1),
                    ),
                };
                jolt.add_body(settings);
            }
        }
        self.jolt = Some(jolt);
        self.jolt.as_mut().expect("just inserted jolt")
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

        // 2. Step Physics Kernel (authoritative JoltPhysicsSystem when enabled, else fallback PhysicsWorld)
        let substeps = self
            .program
            .as_ref()
            .map(|p| p.solver.substeps)
            .unwrap_or(2)
            .max(1);
        let sub_dt = self.fixed_dt / substeps as f32;
        if let Some(ref mut jolt) = self.jolt {
            for _ in 0..substeps {
                jolt.update(sub_dt);
            }
        } else {
            for _ in 0..substeps {
                self.physics.step(sub_dt);
            }
        }

        // 3. Step PBD Cloth simulations
        let g = self
            .jolt
            .as_ref()
            .map(|j| j.gravity)
            .unwrap_or(self.physics.gravity);
        for cloth in self.cloths.values_mut() {
            cloth.step(self.fixed_dt, g, 6);
        }

        // 4. Sync physics body states into local_states & compose world hierarchy
        if let Some(ref jolt) = self.jolt {
            for body in jolt.bodies.values() {
                if body.motion_type == MotionType::Dynamic {
                    let id = &body.label;
                    self.local_states.insert(
                        id.clone(),
                        TransformState {
                            pos: body.position,
                            rot: body.rotation,
                            scale: self
                                .local_states
                                .get(id)
                                .map(|s| s.scale)
                                .unwrap_or(Vec3::ONE),
                            linear_vel: body.linear_velocity,
                            angular_vel: body.angular_velocity,
                        },
                    );
                    if !self.eval_order.contains(id) {
                        self.eval_order.push(id.clone());
                        self.parents.insert(id.clone(), None);
                    }
                }
            }
        } else {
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
        }
        self.world_states = compose_hierarchy(&self.eval_order, &self.parents, &self.local_states);

        // 5. Evaluate articulated KinematicChains (FK or FABRIK IK) and export joint transforms
        let active_constrain_targets: BTreeMap<String, Vec3> = self
            .program
            .as_ref()
            .map(|ir| {
                let mut m = BTreeMap::new();
                for op in &ir.ops {
                    if op.op == MotionOpKind::Constrain
                        && self.sim_time >= op.t_start
                        && self.sim_time <= op.t_end
                    {
                        if let Some(tgt) = op
                            .secondary_target
                            .as_ref()
                            .and_then(|sid| self.world_states.get(sid))
                            .map(|st| st.pos)
                            .or_else(|| (op.vec_param.length_squared() > 1e-8).then_some(op.vec_param))
                        {
                            m.insert(op.target.clone(), tgt);
                        }
                    }
                }
                m
            })
            .unwrap_or_default();

        for (chain_id, chain) in &mut self.chains {
            if let Some(root_ws) = self.world_states.get(chain_id) {
                chain.root_pos = root_ws.pos;
                chain.root_rot = root_ws.rot;
            }
            let ik_target = self
                .chain_targets
                .get(chain_id)
                .copied()
                .or_else(|| active_constrain_targets.get(chain_id).copied());
            let pts = if let Some(tgt) = ik_target {
                chain.solve_ik_fabrik(tgt, 16, 1e-4)
            } else {
                chain.solve_fk()
            };
            let mut cur_rot = chain.root_rot.normalize();
            for (ji, joint) in chain.joints.iter().enumerate() {
                cur_rot = (cur_rot * joint.local_rot.normalize()).normalize();
                if !joint.name.trim().is_empty() {
                    let pos = pts.get(ji).copied().unwrap_or(chain.root_pos);
                    self.world_states.insert(
                        joint.name.clone(),
                        TransformState {
                            pos,
                            rot: cur_rot,
                            scale: Vec3::ONE,
                            linear_vel: Vec3::ZERO,
                            angular_vel: Vec3::ZERO,
                        },
                    );
                }
            }
        }

        let contacts = if let Some(ref jolt) = self.jolt {
            jolt.last_contacts
                .iter()
                .map(|c| ContactEvent {
                    body_a: c.label_a.clone(),
                    body_b: c.label_b.clone(),
                    point: c.point,
                    normal: c.normal,
                    penetration: c.penetration,
                })
                .collect()
        } else {
            self.physics.last_contacts.clone()
        };

        WorldSnapshot {
            time: self.sim_time,
            step_index: self.step_index,
            transforms: self.world_states.clone(),
            contacts,
        }
    }

    /// Bakes a deterministic simulation cache from `0..=duration` for instant scrubbing/replay.
    pub fn bake(&mut self, duration: f32) -> usize {
        self.sim_time = 0.0;
        self.step_index = 0;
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

    /// Deterministically interpolates (`lerp` translation/scale/velocity, `slerp` rotation) between
    /// adjacent fixed-timestep `WorldSnapshot` entries in the baked simulation cache.
    pub fn sample_interpolated(&self, t: f32) -> Option<WorldSnapshot> {
        if self.cache.is_empty() {
            return None;
        }
        if self.cache.len() == 1 {
            return Some(self.cache[0].clone());
        }
        let dt = self.fixed_dt.max(1e-5);
        // cache[i] holds snapshot at time (i + 1) * dt
        let continuous = (t.max(0.0) / dt - 1.0).clamp(0.0, (self.cache.len() - 1) as f32);
        let i0 = continuous.floor() as usize;
        let i1 = (i0 + 1).min(self.cache.len() - 1);
        let alpha = (continuous - i0 as f32).clamp(0.0, 1.0);
        let s0 = &self.cache[i0];
        let s1 = &self.cache[i1];
        if i0 == i1 || alpha <= 1e-6 {
            return Some(s0.clone());
        }

        let mut transforms = BTreeMap::new();
        for (id, st0) in &s0.transforms {
            let interpolated = if let Some(st1) = s1.transforms.get(id) {
                TransformState {
                    pos: st0.pos.lerp(st1.pos, alpha),
                    rot: st0.rot.normalize().slerp(st1.rot.normalize(), alpha),
                    scale: st0.scale.lerp(st1.scale, alpha),
                    linear_vel: st0.linear_vel.lerp(st1.linear_vel, alpha),
                    angular_vel: st0.angular_vel.lerp(st1.angular_vel, alpha),
                }
            } else {
                *st0
            };
            transforms.insert(id.clone(), interpolated);
        }
        for (id, st1) in &s1.transforms {
            transforms.entry(id.clone()).or_insert(*st1);
        }

        Some(WorldSnapshot {
            time: s0.time + (s1.time - s0.time) * alpha,
            step_index: s0.step_index,
            transforms,
            contacts: s0.contacts.clone(),
        })
    }

    /// Converts a `WorldSnapshot` into `(local_pos, local_rot)` entries consumable by `rig_core::RigSystem::apply_bone_poses`.
    pub fn snapshot_to_pose_map(snap: &WorldSnapshot) -> BTreeMap<String, (Vec3, Quat)> {
        snap.transforms
            .iter()
            .map(|(k, st)| (k.clone(), (st.pos, st.rot.normalize())))
            .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::KinematicJoint;

    #[test]
    fn step_fixed_evaluates_kinematic_chains_fk_and_ik() {
        let mut world = SimulationWorld::default();
        world.add_chain(
            "arm",
            KinematicChain {
                root_pos: Vec3::ZERO,
                root_rot: Quat::IDENTITY,
                joints: vec![
                    KinematicJoint {
                        name: "upper".into(),
                        length: 1.0,
                        local_rot: Quat::IDENTITY,
                        max_bend_rad: std::f32::consts::PI,
                    },
                    KinematicJoint {
                        name: "fore".into(),
                        length: 1.0,
                        local_rot: Quat::from_rotation_z(0.5),
                        max_bend_rad: std::f32::consts::PI,
                    },
                ],
            },
        );
        let snap_fk = world.step_fixed();
        assert!(snap_fk.transforms.contains_key("upper"));
        assert!(snap_fk.transforms.contains_key("fore"));
        assert!(
            snap_fk.transforms["fore"].rot.angle_between(Quat::IDENTITY) > 0.3,
            "FK joint rotation should propagate into WorldSnapshot"
        );

        let target = Vec3::new(1.2, 1.1, 0.0);
        world.set_chain_target("arm", target);
        let snap_ik = world.step_fixed();
        let solved_tip = world.chains["arm"].solve_fk().pop().unwrap();
        assert!(
            (solved_tip - target).length() < 1e-2,
            "IK chain tip should reach target; solved={solved_tip:?}"
        );
        assert!(snap_ik.transforms.contains_key("fore"));
    }

    #[test]
    fn sample_interpolated_is_continuous_and_deterministic() {
        let mut world = SimulationWorld::default();
        world.add_entity("mover", None, TransformState::default());
        world.fixed_dt = 0.5;
        let s1 = world.step_fixed();
        let mut t1 = world.local_states["mover"];
        t1.pos = Vec3::new(2.0, 0.0, 0.0);
        t1.rot = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        world.local_states.insert("mover".into(), t1);
        let mut w2 = world.clone();
        world.cache = vec![
            s1,
            WorldSnapshot {
                time: 1.0,
                step_index: 2,
                transforms: [("mover".into(), t1)].into_iter().collect(),
                contacts: vec![],
            },
        ];
        w2.cache = world.cache.clone();

        let mid = world.sample_interpolated(0.75).expect("mid snapshot");
        let mid2 = w2.sample_interpolated(0.75).expect("repeat mid snapshot");
        assert!((mid.transforms["mover"].pos.x - 1.0).abs() < 1e-4);
        assert!((mid.transforms["mover"].pos - mid2.transforms["mover"].pos).length() < 1e-6);
        let poses = SimulationWorld::snapshot_to_pose_map(&mid);
        assert!(poses.contains_key("mover"));
    }

    #[test]
    fn rebake_resets_sim_time_deterministically() {
        let mut world = SimulationWorld::default();
        world.fixed_dt = 0.25;
        let count1 = world.bake(1.0);
        let t0_first = world.cache[0].time;
        let count2 = world.bake(1.0);
        assert_eq!(count1, count2);
        assert!((world.cache[0].time - t0_first).abs() < 1e-6);
    }

    #[test]
    fn simulation_world_unified_jolt_physics_drives_transforms_and_contacts() {
        let mut world = SimulationWorld::default();
        world.fixed_dt = 1.0 / 60.0;
        let jolt = world.enable_jolt_physics(0.0);
        jolt.add_body(BodyCreationSettings::dynamic_sphere(
            "drop_ball",
            Vec3::new(0.0, 1.2, 0.0),
            0.25,
            1.0,
        ));
        let mut saw_contact = false;
        let mut last_y = 1.2f32;
        for _ in 0..90 {
            let snap = world.step_fixed();
            if let Some(st) = snap.transforms.get("drop_ball") {
                last_y = st.pos.y;
            }
            if !snap.contacts.is_empty() {
                saw_contact = true;
            }
        }
        assert!(saw_contact, "Jolt ground contact must propagate into WorldSnapshot.contacts");
        assert!(
            last_y >= 0.20 && last_y <= 0.40,
            "Jolt rigid body must rest on y=0 plane (r=0.25), got y={last_y:.3}"
        );
    }
}
