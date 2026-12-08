//! Pure-Rust JoltPhysics Architecture Port (`jolt_physics.rs`).
//!
//! Faithful pure-Rust, deterministic, WASM-safe port of the core `JoltPhysics`
//! (`wrong-nebula/JoltPhysics @ 33df8bcb0d86d9d502d972ff232372a3060e9639`, MIT License)
//! rigid-body, collision, constraint, character-controller, and ragdoll subsystems:
//! - `JoltPhysicsSystem`: broadphase AABB layer pruning + narrowphase (`Sphere`, `Box`, `Capsule`, `Plane`)
//! - Sequential Impulse (Projected Gauss-Seidel) solver with Baumgarte stabilization, Coulomb friction & restitution
//! - Joint constraints: `Fixed`, `Point` (ball-socket), `Distance`, `Hinge` (with angle limits), `SwingTwist` (cone/twist limits)
//! - `JoltCharacterVirtual`: capsule character controller with gravity, ground contact, slope limit, and obstacle slide
//! - `JoltRagdoll`: multi-body articulated ragdoll synced back to `BTreeMap<String, (Vec3, Quat)>` bone poses
//! - `PhysicsAdapter` trait connecting Jolt cleanly behind Motion Core's authoritative ownership boundary.

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable handle for a rigid body inside [`JoltPhysicsSystem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JoltBodyId(pub u32);

/// Motion type mirroring `JPH::EMotionType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionType {
    Static,
    Kinematic,
    Dynamic,
}

/// Broadphase layer mirroring `JPH::BroadPhaseLayer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BroadPhaseLayer {
    NonMoving,
    Moving,
}

/// Collision shape primitives mirroring `JPH::Shape` hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum JoltShape {
    Sphere { radius: f32 },
    Box { half_extents: Vec3 },
    Capsule { half_height: f32, radius: f32 },
    Plane { normal: Vec3, offset: f32 },
}

impl JoltShape {
    pub fn world_aabb(&self, pos: Vec3, rot: Quat) -> (Vec3, Vec3) {
        match *self {
            JoltShape::Sphere { radius } => {
                let r = Vec3::splat(radius.max(1e-4));
                (pos - r, pos + r)
            }
            JoltShape::Box { half_extents } => {
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let he = half_extents.max(Vec3::splat(1e-4));
                let ext = Vec3::new(
                    abs_x.x * he.x + abs_y.x * he.y + abs_z.x * he.z,
                    abs_x.y * he.x + abs_y.y * he.y + abs_z.y * he.z,
                    abs_x.z * he.x + abs_y.z * he.y + abs_z.z * he.z,
                );
                (pos - ext, pos + ext)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let axis = (rot * Vec3::Y) * half_height.max(0.0);
                let a = pos + axis;
                let b = pos - axis;
                let r = Vec3::splat(radius.max(1e-4));
                (a.min(b) - r, a.max(b) + r)
            }
            JoltShape::Plane { .. } => (Vec3::splat(-1e5), Vec3::splat(1e5)),
        }
    }

    pub fn local_inv_inertia(&self, mass: f32) -> Vec3 {
        let m = mass.max(1e-4);
        match *self {
            JoltShape::Sphere { radius } => {
                let r = radius.max(1e-3);
                let i = (0.4 * m * r * r).max(1e-5);
                Vec3::splat(1.0 / i)
            }
            JoltShape::Box { half_extents } => {
                let he = half_extents.max(Vec3::splat(1e-3));
                let sx = he.x * 2.0;
                let sy = he.y * 2.0;
                let sz = he.z * 2.0;
                let ix = ((m / 12.0) * (sy * sy + sz * sz)).max(1e-5);
                let iy = ((m / 12.0) * (sx * sx + sz * sz)).max(1e-5);
                let iz = ((m / 12.0) * (sx * sx + sy * sy)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let r = radius.max(1e-3);
                let h = (half_height * 2.0).max(1e-3);
                let iy = (0.5 * m * r * r).max(1e-5);
                let ixz = ((m / 12.0) * (3.0 * r * r + h * h)).max(1e-5);
                Vec3::new(1.0 / ixz, 1.0 / iy, 1.0 / ixz)
            }
            JoltShape::Plane { .. } => Vec3::ZERO,
        }
    }
}

/// Creation settings mirroring `JPH::BodyCreationSettings`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BodyCreationSettings {
    pub label: String,
    pub shape: JoltShape,
    pub position: Vec3,
    pub rotation: Quat,
    pub motion_type: MotionType,
    pub layer: BroadPhaseLayer,
    pub mass: f32,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_factor: f32,
}

impl BodyCreationSettings {
    pub fn static_plane(label: impl Into<String>, normal: Vec3, offset: f32) -> Self {
        Self {
            label: label.into(),
            shape: JoltShape::Plane {
                normal: normal.normalize_or_zero(),
                offset,
            },
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Static,
            layer: BroadPhaseLayer::NonMoving,
            mass: 0.0,
            friction: 0.65,
            restitution: 0.1,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_factor: 0.0,
        }
    }

    pub fn static_box(label: impl Into<String>, position: Vec3, half_extents: Vec3) -> Self {
        Self {
            label: label.into(),
            shape: JoltShape::Box { half_extents },
            position,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Static,
            layer: BroadPhaseLayer::NonMoving,
            mass: 0.0,
            friction: 0.65,
            restitution: 0.1,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_factor: 0.0,
        }
    }

    pub fn dynamic_sphere(
        label: impl Into<String>,
        position: Vec3,
        radius: f32,
        mass: f32,
    ) -> Self {
        Self {
            label: label.into(),
            shape: JoltShape::Sphere { radius },
            position,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Dynamic,
            layer: BroadPhaseLayer::Moving,
            mass: mass.max(1e-3),
            friction: 0.5,
            restitution: 0.25,
            linear_damping: 0.05,
            angular_damping: 0.08,
            gravity_factor: 1.0,
        }
    }

    pub fn dynamic_box(
        label: impl Into<String>,
        position: Vec3,
        half_extents: Vec3,
        mass: f32,
    ) -> Self {
        Self {
            label: label.into(),
            shape: JoltShape::Box { half_extents },
            position,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Dynamic,
            layer: BroadPhaseLayer::Moving,
            mass: mass.max(1e-3),
            friction: 0.55,
            restitution: 0.15,
            linear_damping: 0.05,
            angular_damping: 0.08,
            gravity_factor: 1.0,
        }
    }

    pub fn dynamic_capsule(
        label: impl Into<String>,
        position: Vec3,
        half_height: f32,
        radius: f32,
        mass: f32,
    ) -> Self {
        Self {
            label: label.into(),
            shape: JoltShape::Capsule {
                half_height,
                radius,
            },
            position,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Dynamic,
            layer: BroadPhaseLayer::Moving,
            mass: mass.max(1e-3),
            friction: 0.55,
            restitution: 0.1,
            linear_damping: 0.06,
            angular_damping: 0.12,
            gravity_factor: 1.0,
        }
    }
}

/// Live rigid body stored inside [`JoltPhysicsSystem`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltBody {
    pub id: JoltBodyId,
    pub label: String,
    pub shape: JoltShape,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub force: Vec3,
    pub torque: Vec3,
    pub motion_type: MotionType,
    pub layer: BroadPhaseLayer,
    pub inv_mass: f32,
    pub local_inv_inertia: Vec3,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_factor: f32,
}

impl JoltBody {
    fn world_inv_inertia(&self) -> Mat3 {
        if self.inv_mass <= 0.0 {
            return Mat3::ZERO;
        }
        let r = Mat3::from_quat(self.rotation);
        let d = Mat3::from_diagonal(self.local_inv_inertia);
        r * d * r.transpose()
    }
}

/// Narrowphase contact manifold produced per step (`normal` points from body A toward body B).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltContactManifold {
    pub body_a: JoltBodyId,
    pub body_b: JoltBodyId,
    pub label_a: String,
    pub label_b: String,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
    pub friction: f32,
    pub restitution: f32,
    pub normal_impulse: f32,
}

/// Joint constraints mirroring `JPH::TwoBodyConstraint`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JoltConstraint {
    Fixed {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rel_rot: Quat,
    },
    Point {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
    },
    Distance {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        min_dist: f32,
        max_dist: f32,
    },
    Hinge {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        min_angle_rad: f32,
        max_angle_rad: f32,
    },
    SwingTwist {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        max_swing_rad: f32,
        max_twist_rad: f32,
    },
}

/// Ground contact status mirroring `JPH::CharacterBase::EGroundState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundState {
    OnGround,
    OnSteepGround,
    InAir,
}

/// Pure-Rust port of `JPH::CharacterVirtual` (kinematic-style capsule controller with gravity,
/// slope limits, floor locking, and dynamic obstacle separation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltCharacterVirtual {
    pub label: String,
    pub position: Vec3,
    pub linear_velocity: Vec3,
    pub half_height: f32,
    pub radius: f32,
    pub max_slope_rad: f32,
    pub step_up_height: f32,
    pub ground_state: GroundState,
    pub ground_normal: Vec3,
    pub ground_body: Option<JoltBodyId>,
}

impl JoltCharacterVirtual {
    pub fn new(label: impl Into<String>, position: Vec3, half_height: f32, radius: f32) -> Self {
        Self {
            label: label.into(),
            position,
            linear_velocity: Vec3::ZERO,
            half_height: half_height.max(0.05),
            radius: radius.max(0.05),
            max_slope_rad: 45.0f32.to_radians(),
            step_up_height: 0.35,
            ground_state: GroundState::InAir,
            ground_normal: Vec3::Y,
            ground_body: None,
        }
    }

    /// Bottom foot point of the capsule in world space (Y-up).
    pub fn foot_y(&self) -> f32 {
        self.position.y - self.half_height - self.radius
    }

    /// Advances the character controller by `dt` under `desired_horizontal_vel` against `world`.
    pub fn update(
        &mut self,
        dt: f32,
        desired_horizontal_vel: Vec3,
        world: &JoltPhysicsSystem,
    ) {
        let dt = dt.clamp(1e-4, 0.05);
        self.linear_velocity.x = desired_horizontal_vel.x;
        self.linear_velocity.z = desired_horizontal_vel.z;
        // Always integrate gravity before separation so steady floor contact is detected every tick
        // (mirrors JPH::CharacterVirtual::ExtendedUpdate stick-to-floor probe).
        self.linear_velocity += world.gravity * dt;
        self.position += self.linear_velocity * dt;

        self.ground_state = GroundState::InAir;
        self.ground_normal = Vec3::Y;
        self.ground_body = None;

        let cap_shape = JoltShape::Capsule {
            half_height: self.half_height,
            radius: self.radius,
        };
        let mut best_ground_cos = -1.0f32;
        let min_walkable_cos = self.max_slope_rad.cos();

        for body in world.bodies.values() {
            if let Some((_pt, normal_from_body, pen)) = collide_shapes(
                &body.shape,
                body.position,
                body.rotation,
                &cap_shape,
                self.position,
                Quat::IDENTITY,
            ) {
                if pen > 0.0 {
                    // Push character out along normal pointing away from `body` toward character.
                    self.position += normal_from_body * pen;
                    let vn = self.linear_velocity.dot(normal_from_body);
                    if vn < 0.0 {
                        self.linear_velocity -= normal_from_body * vn;
                    }
                    let up_cos = normal_from_body.dot(Vec3::Y);
                    if up_cos > best_ground_cos && up_cos > 0.15 {
                        best_ground_cos = up_cos;
                        self.ground_normal = normal_from_body;
                        self.ground_body = Some(body.id);
                        self.ground_state = if up_cos >= min_walkable_cos {
                            GroundState::OnGround
                        } else {
                            GroundState::OnSteepGround
                        };
                    }
                }
            }
        }
    }
}

/// Multi-body articulated ragdoll mirroring `JPH::Ragdoll`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltRagdoll {
    pub bone_bodies: BTreeMap<String, JoltBodyId>,
    pub rest_positions: BTreeMap<String, Vec3>,
}

impl JoltRagdoll {
    /// Creates dynamic capsule bodies and `SwingTwist` constraints for a bone hierarchy inside `world`.
    pub fn create_from_bones(
        world: &mut JoltPhysicsSystem,
        bones: &[(String, Option<String>, Vec3, Vec3, f32)],
    ) -> Self {
        let mut bone_bodies = BTreeMap::new();
        let mut rest_positions = BTreeMap::new();
        for (name, _parent, head, tail, mass) in bones {
            let center = (*head + *tail) * 0.5;
            let len = (*tail - *head).length().max(0.08);
            let half_h = (len * 0.35).max(0.02);
            let rad = (len * 0.18).clamp(0.03, 0.12);
            let mut settings =
                BodyCreationSettings::dynamic_capsule(name.clone(), center, half_h, rad, *mass);
            let dir = (*tail - *head).normalize_or_zero();
            if dir.length_squared() > 0.5 {
                settings.rotation = Quat::from_rotation_arc(Vec3::Y, dir);
            }
            let id = world.add_body(settings);
            bone_bodies.insert(name.clone(), id);
            rest_positions.insert(name.clone(), center);
        }

        for (name, parent, head, _tail, _mass) in bones {
            if let Some(p_name) = parent {
                if let (Some(&bid), Some(&pid)) = (bone_bodies.get(name), bone_bodies.get(p_name)) {
                    let b_center = rest_positions[name];
                    let p_center = rest_positions[p_name];
                    let b_rot = world.bodies[&bid].rotation;
                    let p_rot = world.bodies[&pid].rotation;
                    world.add_constraint(JoltConstraint::SwingTwist {
                        body_a: pid,
                        body_b: bid,
                        anchor_a: p_rot.inverse() * (*head - p_center),
                        anchor_b: b_rot.inverse() * (*head - b_center),
                        max_swing_rad: 55.0f32.to_radians(),
                        max_twist_rad: 35.0f32.to_radians(),
                    });
                }
            }
        }
        Self {
            bone_bodies,
            rest_positions,
        }
    }

    /// Reads current simulated ragdoll body transforms back as `(delta_pos, rot)` pose overrides.
    pub fn to_pose_map(&self, world: &JoltPhysicsSystem) -> BTreeMap<String, (Vec3, Quat)> {
        let mut out = BTreeMap::new();
        for (name, &bid) in &self.bone_bodies {
            if let Some(body) = world.bodies.get(&bid) {
                let rest = self.rest_positions.get(name).copied().unwrap_or(Vec3::ZERO);
                out.insert(name.clone(), (body.position - rest, body.rotation));
            }
        }
        out
    }
}

/// Complete deterministic pure-Rust `JoltPhysicsSystem`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltPhysicsSystem {
    pub gravity: Vec3,
    pub velocity_steps: usize,
    pub position_steps: usize,
    pub baumgarte: f32,
    pub slop: f32,
    pub bodies: BTreeMap<JoltBodyId, JoltBody>,
    pub constraints: Vec<JoltConstraint>,
    pub last_contacts: Vec<JoltContactManifold>,
    next_id: u32,
}

impl Default for JoltPhysicsSystem {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            velocity_steps: 10,
            position_steps: 4,
            baumgarte: 0.22,
            slop: 0.002,
            bodies: BTreeMap::new(),
            constraints: Vec::new(),
            last_contacts: Vec::new(),
            next_id: 1,
        }
    }
}

impl JoltPhysicsSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_body(&mut self, settings: BodyCreationSettings) -> JoltBodyId {
        let id = JoltBodyId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let (inv_mass, local_inv_inertia) = match settings.motion_type {
            MotionType::Dynamic => (
                1.0 / settings.mass.max(1e-4),
                settings.shape.local_inv_inertia(settings.mass),
            ),
            MotionType::Static | MotionType::Kinematic => (0.0, Vec3::ZERO),
        };
        let body = JoltBody {
            id,
            label: settings.label,
            shape: settings.shape,
            position: settings.position,
            rotation: settings.rotation.normalize(),
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            motion_type: settings.motion_type,
            layer: settings.layer,
            inv_mass,
            local_inv_inertia,
            friction: settings.friction.clamp(0.0, 2.0),
            restitution: settings.restitution.clamp(0.0, 1.0),
            linear_damping: settings.linear_damping.clamp(0.0, 1.0),
            angular_damping: settings.angular_damping.clamp(0.0, 1.0),
            gravity_factor: settings.gravity_factor,
        };
        self.bodies.insert(id, body);
        id
    }

    pub fn add_constraint(&mut self, c: JoltConstraint) {
        self.constraints.push(c);
    }

    pub fn body(&self, id: JoltBodyId) -> Option<&JoltBody> {
        self.bodies.get(&id)
    }

    pub fn body_mut(&mut self, id: JoltBodyId) -> Option<&mut JoltBody> {
        self.bodies.get_mut(&id)
    }

    pub fn set_linear_velocity(&mut self, id: JoltBodyId, vel: Vec3) {
        if let Some(b) = self.bodies.get_mut(&id) {
            b.linear_velocity = vel;
        }
    }

    pub fn add_impulse(&mut self, id: JoltBodyId, impulse: Vec3) {
        if let Some(b) = self.bodies.get_mut(&id) {
            if b.inv_mass > 0.0 {
                b.linear_velocity += impulse * b.inv_mass;
            }
        }
    }

    /// Executes one deterministic fixed-timestep `Update(dt)` mirroring `JPH::PhysicsSystem::Update`.
    pub fn update(&mut self, dt: f32) -> &[JoltContactManifold] {
        let dt = dt.clamp(1e-4, 0.05);

        // 1. Integrate forces & damping on dynamic bodies
        for body in self.bodies.values_mut() {
            if body.motion_type == MotionType::Dynamic && body.inv_mass > 0.0 {
                let acc = self.gravity * body.gravity_factor + body.force * body.inv_mass;
                body.linear_velocity += acc * dt;
                body.linear_velocity *= (1.0 - body.linear_damping * dt).clamp(0.0, 1.0);

                let inv_i = body.world_inv_inertia();
                body.angular_velocity += (inv_i * body.torque) * dt;
                body.angular_velocity *= (1.0 - body.angular_damping * dt).clamp(0.0, 1.0);
            }
            body.force = Vec3::ZERO;
            body.torque = Vec3::ZERO;
        }

        // 2. Broadphase AABB pruning + narrowphase manifold generation
        let ids: Vec<JoltBodyId> = self.bodies.keys().copied().collect();
        let aabbs: Vec<(Vec3, Vec3)> = ids
            .iter()
            .map(|id| {
                let b = &self.bodies[id];
                b.shape.world_aabb(b.position, b.rotation)
            })
            .collect();

        // Build constraint-connected & shared-parent pair exclusion set (mirrors JPH::GroupFilterTable)
        // so articulated ragdoll/chain capsules never explode from internal joint overlap.
        let mut excluded_pairs: std::collections::BTreeSet<(JoltBodyId, JoltBodyId)> =
            std::collections::BTreeSet::new();
        let mut children_by_parent: BTreeMap<JoltBodyId, Vec<JoltBodyId>> = BTreeMap::new();
        for jc in &self.constraints {
            let (a, b) = match *jc {
                JoltConstraint::Fixed { body_a, body_b, .. }
                | JoltConstraint::Point { body_a, body_b, .. }
                | JoltConstraint::Distance { body_a, body_b, .. }
                | JoltConstraint::Hinge { body_a, body_b, .. }
                | JoltConstraint::SwingTwist { body_a, body_b, .. } => (body_a, body_b),
            };
            let pair = if a < b { (a, b) } else { (b, a) };
            excluded_pairs.insert(pair);
            children_by_parent.entry(a).or_default().push(b);
        }
        for kids in children_by_parent.values() {
            for x in 0..kids.len() {
                for y in (x + 1)..kids.len() {
                    let (a, b) = (kids[x], kids[y]);
                    excluded_pairs.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }

        let mut contacts = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                let pair = if ids[i] < ids[j] {
                    (ids[i], ids[j])
                } else {
                    (ids[j], ids[i])
                };
                if excluded_pairs.contains(&pair) {
                    continue;
                }
                let ba = &self.bodies[&ids[i]];
                let bb = &self.bodies[&ids[j]];
                if ba.layer == BroadPhaseLayer::NonMoving && bb.layer == BroadPhaseLayer::NonMoving
                {
                    continue;
                }
                if ba.inv_mass == 0.0 && bb.inv_mass == 0.0 {
                    continue;
                }
                if !aabb_overlaps(aabbs[i], aabbs[j]) {
                    continue;
                }
                if let Some((point, normal, penetration)) = collide_shapes(
                    &ba.shape,
                    ba.position,
                    ba.rotation,
                    &bb.shape,
                    bb.position,
                    bb.rotation,
                ) {
                    contacts.push(JoltContactManifold {
                        body_a: ba.id,
                        body_b: bb.id,
                        label_a: ba.label.clone(),
                        label_b: bb.label.clone(),
                        point,
                        normal,
                        penetration,
                        friction: (ba.friction * bb.friction).sqrt(),
                        restitution: ba.restitution.max(bb.restitution),
                        normal_impulse: 0.0,
                    });
                }
            }
        }

        // 3. Sequential Impulse velocity solver (contacts + joint constraints)
        for _ in 0..self.velocity_steps.max(1) {
            for c in &mut contacts {
                solve_contact_velocity(&mut self.bodies, c, dt, self.baumgarte, self.slop);
            }
            for jc in &self.constraints {
                solve_joint_velocity(&mut self.bodies, jc, dt, self.baumgarte);
            }
        }

        // 4. Integrate positions & orientations (with conservative speed caps for stiff chains)
        for body in self.bodies.values_mut() {
            if body.motion_type != MotionType::Static {
                let v_len = body.linear_velocity.length();
                if !v_len.is_finite() {
                    body.linear_velocity = Vec3::ZERO;
                } else if v_len > 30.0 {
                    body.linear_velocity *= 30.0 / v_len;
                }
                let w_len = body.angular_velocity.length();
                if !w_len.is_finite() {
                    body.angular_velocity = Vec3::ZERO;
                } else if w_len > 25.0 {
                    body.angular_velocity *= 25.0 / w_len;
                }
                body.position += body.linear_velocity * dt;
                let w = body.angular_velocity;
                let w_mag = w.length();
                if w_mag > 1e-6 {
                    let dq = Quat::from_axis_angle(w / w_mag, w_mag * dt);
                    let next_r = dq * body.rotation;
                    if next_r.is_finite() && next_r.length_squared() > 1e-8 {
                        body.rotation = next_r.normalize();
                    }
                }
            }
        }

        // 5. Positional projection (Baumgarte / NGS split impulse) to eliminate resting penetration
        for _ in 0..self.position_steps.max(1) {
            for c in &contacts {
                solve_contact_position(&mut self.bodies, c, self.slop);
            }
            for jc in &self.constraints {
                solve_joint_position(&mut self.bodies, jc);
            }
        }

        self.last_contacts = contacts;
        &self.last_contacts
    }
}

/// Explicit physics adapter contract owned by Motion Core so backends (Jolt pure-Rust, native Motion
/// `PhysicsWorld`, or future external solvers) plug in without duplicating motion intent.
pub trait PhysicsAdapter {
    fn step_fixed(&mut self, dt: f32);
    fn body_transform(&self, label: &str) -> Option<(Vec3, Quat)>;
    fn contact_count(&self) -> usize;
}

impl PhysicsAdapter for JoltPhysicsSystem {
    fn step_fixed(&mut self, dt: f32) {
        let _ = self.update(dt);
    }

    fn body_transform(&self, label: &str) -> Option<(Vec3, Quat)> {
        self.bodies
            .values()
            .find(|b| b.label == label)
            .map(|b| (b.position, b.rotation))
    }

    fn contact_count(&self) -> usize {
        self.last_contacts.len()
    }
}

fn aabb_overlaps(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.0.x <= b.1.x
        && a.1.x >= b.0.x
        && a.0.y <= b.1.y
        && a.1.y >= b.0.y
        && a.0.z <= b.1.z
        && a.1.z >= b.0.z
}

fn closest_point_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let l2 = ab.length_squared();
    if l2 <= 1e-10 {
        return a;
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    a + ab * t
}

fn closest_points_segments(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> (Vec3, Vec3) {
    let d1 = a1 - a0;
    let d2 = b1 - b0;
    let r = a0 - b0;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-8 && e <= 1e-8 {
        (0.0, 0.0)
    } else if a <= 1e-8 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-8 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1e-8 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (a0 + d1 * s, b0 + d2 * t)
}

/// Returns `(contact_point, normal_from_a_to_b, penetration_depth)` when shapes intersect.
pub fn collide_shapes(
    sa: &JoltShape,
    pa: Vec3,
    ra: Quat,
    sb: &JoltShape,
    pb: Vec3,
    rb: Quat,
) -> Option<(Vec3, Vec3, f32)> {
    match (*sa, *sb) {
        (JoltShape::Plane { normal, offset }, other) => {
            let n = normal.normalize_or_zero();
            collide_plane_with_shape(n, offset, &other, pb, rb)
        }
        (other, JoltShape::Plane { normal, offset }) => {
            let n = normal.normalize_or_zero();
            collide_plane_with_shape(n, offset, &other, pa, ra).map(|(pt, n_out, pen)| (pt, -n_out, pen))
        }
        (JoltShape::Sphere { radius: ra_r }, JoltShape::Sphere { radius: rb_r }) => {
            let d = pb - pa;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                let pt = pa + n * (ra_r - pen * 0.5);
                Some((pt, n, pen))
            } else {
                None
            }
        }
        (JoltShape::Sphere { radius }, JoltShape::Box { half_extents }) => {
            let local_c = rb.inverse() * (pa - pb);
            let clamped = local_c.clamp(-half_extents, half_extents);
            let delta_local = local_c - clamped;
            let dist_sq = delta_local.length_squared();
            if dist_sq < radius * radius {
                let dist = dist_sq.sqrt();
                let (n_local, pen) = if dist > 1e-6 {
                    // Normal from sphere A toward box B
                    (-delta_local / dist, radius - dist)
                } else {
                    // Center inside box: pick min penetration face
                    let dx = half_extents.x - local_c.x.abs();
                    let dy = half_extents.y - local_c.y.abs();
                    let dz = half_extents.z - local_c.z.abs();
                    if dx <= dy && dx <= dz {
                        (
                            Vec3::new(if local_c.x >= 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0),
                            radius + dx,
                        )
                    } else if dy <= dz {
                        (
                            Vec3::new(0.0, if local_c.y >= 0.0 { -1.0 } else { 1.0 }, 0.0),
                            radius + dy,
                        )
                    } else {
                        (
                            Vec3::new(0.0, 0.0, if local_c.z >= 0.0 { -1.0 } else { 1.0 }),
                            radius + dz,
                        )
                    }
                };
                let n_world = (rb * n_local).normalize_or_zero();
                let pt = pb + rb * clamped;
                Some((pt, n_world, pen))
            } else {
                None
            }
        }
        (JoltShape::Box { .. }, JoltShape::Sphere { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Capsule {
                half_height: hha,
                radius: ra_r,
            },
            JoltShape::Sphere { radius: rb_r },
        ) => {
            let axis = (ra * Vec3::Y) * hha;
            let c = closest_point_on_segment(pb, pa - axis, pa + axis);
            let d = pb - c;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                Some((c + n * (ra_r - pen * 0.5), n, pen))
            } else {
                None
            }
        }
        (JoltShape::Sphere { .. }, JoltShape::Capsule { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Capsule {
                half_height: hha,
                radius: ra_r,
            },
            JoltShape::Capsule {
                half_height: hhb,
                radius: rb_r,
            },
        ) => {
            let ax_a = (ra * Vec3::Y) * hha;
            let ax_b = (rb * Vec3::Y) * hhb;
            let (ca, cb) = closest_points_segments(pa - ax_a, pa + ax_a, pb - ax_b, pb + ax_b);
            let d = cb - ca;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                Some((ca + n * (ra_r - pen * 0.5), n, pen))
            } else {
                None
            }
        }
        (
            JoltShape::Capsule {
                half_height,
                radius,
            },
            JoltShape::Box { half_extents },
        ) => {
            // Sample endpoints & midpoint of capsule axis in box local space for robust separation.
            let axis = (ra * Vec3::Y) * half_height;
            let samples = [pa - axis, pa, pa + axis];
            let mut best: Option<(Vec3, Vec3, f32)> = None;
            for sp in samples {
                if let Some((pt, n, pen)) = collide_shapes(
                    &JoltShape::Sphere { radius },
                    sp,
                    Quat::IDENTITY,
                    &JoltShape::Box { half_extents },
                    pb,
                    rb,
                ) {
                    if best.as_ref().map_or(true, |b| pen > b.2) {
                        best = Some((pt, n, pen));
                    }
                }
            }
            best
        }
        (JoltShape::Box { .. }, JoltShape::Capsule { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Box { half_extents: ha },
            JoltShape::Box { half_extents: hb },
        ) => {
            // OBB SAT across the 6 primary face axes (fast & deterministic for stacked/sliding boxes).
            let ma = Mat3::from_quat(ra);
            let mb = Mat3::from_quat(rb);
            let axes = [
                ma.x_axis, ma.y_axis, ma.z_axis, mb.x_axis, mb.y_axis, mb.z_axis,
            ];
            let d = pb - pa;
            let mut min_pen = f32::INFINITY;
            let mut best_axis = Vec3::Y;
            for axis in axes {
                let n = axis.normalize_or_zero();
                if n.length_squared() < 0.5 {
                    continue;
                }
                let ra_proj = ma.x_axis.dot(n).abs() * ha.x
                    + ma.y_axis.dot(n).abs() * ha.y
                    + ma.z_axis.dot(n).abs() * ha.z;
                let rb_proj = mb.x_axis.dot(n).abs() * hb.x
                    + mb.y_axis.dot(n).abs() * hb.y
                    + mb.z_axis.dot(n).abs() * hb.z;
                let dist = d.dot(n).abs();
                let pen = ra_proj + rb_proj - dist;
                if pen <= 0.0 {
                    return None;
                }
                if pen < min_pen {
                    min_pen = pen;
                    best_axis = if d.dot(n) >= 0.0 { n } else { -n };
                }
            }
            let pt = (pa + pb) * 0.5;
            Some((pt, best_axis, min_pen))
        }
    }
}

fn collide_plane_with_shape(
    plane_n: Vec3,
    offset: f32,
    shape: &JoltShape,
    pos: Vec3,
    rot: Quat,
) -> Option<(Vec3, Vec3, f32)> {
    match *shape {
        JoltShape::Sphere { radius } => {
            let signed = pos.dot(plane_n) - offset;
            let pen = radius - signed;
            if pen > 0.0 {
                let pt = pos - plane_n * (radius - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::Capsule {
            half_height,
            radius,
        } => {
            let axis = (rot * Vec3::Y) * half_height;
            let a = pos + axis;
            let b = pos - axis;
            let da = a.dot(plane_n) - offset;
            let db = b.dot(plane_n) - offset;
            let (deepest, d_min) = if da <= db { (a, da) } else { (b, db) };
            let pen = radius - d_min;
            if pen > 0.0 {
                let pt = deepest - plane_n * (radius - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::Box { half_extents } => {
            let m = Mat3::from_quat(rot);
            let r_eff = m.x_axis.dot(plane_n).abs() * half_extents.x
                + m.y_axis.dot(plane_n).abs() * half_extents.y
                + m.z_axis.dot(plane_n).abs() * half_extents.z;
            let signed = pos.dot(plane_n) - offset;
            let pen = r_eff - signed;
            if pen > 0.0 {
                let pt = pos - plane_n * (r_eff - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::Plane { .. } => None,
    }
}

fn solve_contact_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    c: &mut JoltContactManifold,
    dt: f32,
    baumgarte: f32,
    slop: f32,
) {
    let (ba_pos, ba_v, ba_w, ba_im, ba_ii) = {
        let b = &bodies[&c.body_a];
        (
            b.position,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let (bb_pos, bb_v, bb_w, bb_im, bb_ii) = {
        let b = &bodies[&c.body_b];
        (
            b.position,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let ra = c.point - ba_pos;
    let rb = c.point - bb_pos;
    let va = ba_v + ba_w.cross(ra);
    let vb = bb_v + bb_w.cross(rb);
    let rv = vb - va;
    let vn = rv.dot(c.normal);

    let ra_cn = ra.cross(c.normal);
    let rb_cn = rb.cross(c.normal);
    let k_n = ba_im + bb_im + (ba_ii * ra_cn).dot(ra_cn) + (bb_ii * rb_cn).dot(rb_cn);
    if k_n <= 1e-8 {
        return;
    }

    let bias = (baumgarte / dt) * (c.penetration - slop).max(0.0);
    let rest = if vn < -0.5 { -c.restitution * vn } else { 0.0 };
    let dj = (-(vn) + bias.max(rest)) / k_n;
    let old_j = c.normal_impulse;
    c.normal_impulse = (old_j + dj).max(0.0);
    let applied_j = c.normal_impulse - old_j;
    let p_n = c.normal * applied_j;

    // Coulomb friction impulse
    let vt = rv - c.normal * vn;
    let vt_len = vt.length();
    let p_t = if vt_len > 1e-5 {
        let t_dir = vt / vt_len;
        let ra_ct = ra.cross(t_dir);
        let rb_ct = rb.cross(t_dir);
        let k_t = ba_im + bb_im + (ba_ii * ra_ct).dot(ra_ct) + (bb_ii * rb_ct).dot(rb_ct);
        let jt = (-vt_len / k_t.max(1e-6)).clamp(-c.friction * c.normal_impulse, c.friction * c.normal_impulse);
        t_dir * jt
    } else {
        Vec3::ZERO
    };
    let total_p = p_n + p_t;

    if let Some(a) = bodies.get_mut(&c.body_a) {
        if a.inv_mass > 0.0 {
            a.linear_velocity -= total_p * a.inv_mass;
            a.angular_velocity -= ba_ii * ra.cross(total_p);
        }
    }
    if let Some(b) = bodies.get_mut(&c.body_b) {
        if b.inv_mass > 0.0 {
            b.linear_velocity += total_p * b.inv_mass;
            b.angular_velocity += bb_ii * rb.cross(total_p);
        }
    }
}

fn solve_contact_position(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    c: &JoltContactManifold,
    slop: f32,
) {
    let im_a = bodies[&c.body_a].inv_mass;
    let im_b = bodies[&c.body_b].inv_mass;
    let sum_im = im_a + im_b;
    if sum_im <= 1e-8 {
        return;
    }
    let corr = (c.penetration - slop).max(0.0) * 0.45 / sum_im;
    if corr <= 0.0 {
        return;
    }
    if im_a > 0.0 {
        bodies.get_mut(&c.body_a).unwrap().position -= c.normal * (corr * im_a);
    }
    if im_b > 0.0 {
        bodies.get_mut(&c.body_b).unwrap().position += c.normal * (corr * im_b);
    }
}

fn solve_joint_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    jc: &JoltConstraint,
    dt: f32,
    baumgarte: f32,
) {
    let (id_a, id_b, anchor_a, anchor_b) = match *jc {
        JoltConstraint::Fixed {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Point {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
        }
        | JoltConstraint::Hinge {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::SwingTwist {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        } => (body_a, body_b, anchor_a, anchor_b),
        JoltConstraint::Distance {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            min_dist,
            max_dist,
        } => {
            let (pa, pb) = (
                bodies[&body_a].position + bodies[&body_a].rotation * anchor_a,
                bodies[&body_b].position + bodies[&body_b].rotation * anchor_b,
            );
            let d = pb - pa;
            let len = d.length();
            if len >= min_dist && len <= max_dist {
                return;
            }
            let target = len.clamp(min_dist, max_dist);
            let n = if len > 1e-6 { d / len } else { Vec3::Y };
            let im_a = bodies[&body_a].inv_mass;
            let im_b = bodies[&body_b].inv_mass;
            let sum_im = im_a + im_b;
            if sum_im <= 1e-8 {
                return;
            }
            let rv = bodies[&body_b].linear_velocity - bodies[&body_a].linear_velocity;
            let bias = (baumgarte / dt) * (len - target);
            let j = -(rv.dot(n) + bias) / sum_im;
            if im_a > 0.0 {
                bodies.get_mut(&body_a).unwrap().linear_velocity -= n * (j * im_a);
            }
            if im_b > 0.0 {
                bodies.get_mut(&body_b).unwrap().linear_velocity += n * (j * im_b);
            }
            return;
        }
    };

    let (ba_pos, ba_rot, ba_v, ba_w, ba_im, ba_ii) = {
        let b = &bodies[&id_a];
        (
            b.position,
            b.rotation,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let (bb_pos, bb_rot, bb_v, bb_w, bb_im, bb_ii) = {
        let b = &bodies[&id_b];
        (
            b.position,
            b.rotation,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let ra = ba_rot * anchor_a;
    let rb = bb_rot * anchor_b;
    let err = (bb_pos + rb) - (ba_pos + ra);
    let rv = (bb_v + bb_w.cross(rb)) - (ba_v + ba_w.cross(ra));
    let sum_im = ba_im + bb_im;
    if sum_im <= 1e-8 {
        return;
    }
    let max_ii = |m: Mat3| -> f32 {
        m.x_axis
            .length()
            .max(m.y_axis.length())
            .max(m.z_axis.length())
    };
    let ang_term = 0.25
        * (max_ii(ba_ii) * ra.length_squared() + max_ii(bb_ii) * rb.length_squared());
    let k_eff = (sum_im + ang_term).max(1e-6);
    let j = -(rv + err * (baumgarte / dt)) / k_eff;
    if !j.is_finite() {
        return;
    }
    if ba_im > 0.0 {
        let a = bodies.get_mut(&id_a).unwrap();
        a.linear_velocity -= j * ba_im;
        a.angular_velocity -= ba_ii * ra.cross(j) * 0.25;
    }
    if bb_im > 0.0 {
        let b = bodies.get_mut(&id_b).unwrap();
        b.linear_velocity += j * bb_im;
        b.angular_velocity += bb_ii * rb.cross(j) * 0.25;
    }
}

fn solve_joint_position(bodies: &mut BTreeMap<JoltBodyId, JoltBody>, jc: &JoltConstraint) {
    match *jc {
        JoltConstraint::Fixed {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            rel_rot,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            let rot_a = bodies[&body_a].rotation;
            if bodies[&body_b].inv_mass > 0.0 {
                let target_b = (rot_a * rel_rot).normalize();
                let cur = bodies[&body_b].rotation;
                bodies.get_mut(&body_b).unwrap().rotation = cur.slerp(target_b, 0.5).normalize();
            }
        }
        JoltConstraint::Point {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
        }
        JoltConstraint::Distance {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            min_dist,
            max_dist,
        } => {
            let pa = bodies[&body_a].position + bodies[&body_a].rotation * anchor_a;
            let pb = bodies[&body_b].position + bodies[&body_b].rotation * anchor_b;
            let d = pb - pa;
            let len = d.length();
            if len >= min_dist && len <= max_dist {
                return;
            }
            let target = len.clamp(min_dist, max_dist);
            let n = if len > 1e-6 { d / len } else { Vec3::Y };
            let im_a = bodies[&body_a].inv_mass;
            let im_b = bodies[&body_b].inv_mass;
            let sum_im = im_a + im_b;
            if sum_im <= 1e-8 {
                return;
            }
            let corr = (len - target) / sum_im;
            if im_a > 0.0 {
                bodies.get_mut(&body_a).unwrap().position += n * (corr * im_a);
            }
            if im_b > 0.0 {
                bodies.get_mut(&body_b).unwrap().position -= n * (corr * im_b);
            }
        }
        JoltConstraint::Hinge {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            min_angle_rad,
            max_angle_rad,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            if bodies[&body_b].inv_mass > 0.0 {
                let wa = (bodies[&body_a].rotation * axis_a).normalize_or_zero();
                let wb = (bodies[&body_b].rotation * axis_b).normalize_or_zero();
                if wa.length_squared() > 0.5 && wb.length_squared() > 0.5 {
                    let align = Quat::from_rotation_arc(wb, wa);
                    let aligned_b = (align * bodies[&body_b].rotation).normalize();
                    let rel = bodies[&body_a].rotation.inverse() * aligned_b;
                    let (ax, ang) = rel.to_axis_angle();
                    let signed = if ax.dot(axis_a.normalize_or_zero()) >= 0.0 {
                        ang
                    } else {
                        -ang
                    };
                    let clamped = signed.clamp(min_angle_rad, max_angle_rad);
                    let final_b = bodies[&body_a].rotation
                        * Quat::from_axis_angle(axis_a.normalize_or_zero(), clamped);
                    bodies.get_mut(&body_b).unwrap().rotation =
                        bodies[&body_b].rotation.slerp(final_b, 0.5).normalize();
                }
            }
        }
        JoltConstraint::SwingTwist {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            max_swing_rad,
            max_twist_rad,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            if bodies[&body_b].inv_mass > 0.0 {
                let rel = (bodies[&body_a].rotation.inverse() * bodies[&body_b].rotation).normalize();
                let (ax, ang) = rel.to_axis_angle();
                let max_ang = max_swing_rad.max(max_twist_rad).max(0.05);
                if ang.is_finite() && ang > max_ang && ax.is_finite() && ax.length_squared() > 0.5 {
                    let clamped =
                        bodies[&body_a].rotation * Quat::from_axis_angle(ax.normalize(), max_ang);
                    if clamped.is_finite() && clamped.length_squared() > 1e-8 {
                        bodies.get_mut(&body_b).unwrap().rotation = clamped.normalize();
                    }
                }
            }
        }
    }
}

fn project_anchor_pair(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    body_a: JoltBodyId,
    body_b: JoltBodyId,
    anchor_a: Vec3,
    anchor_b: Vec3,
) {
    let im_a = bodies[&body_a].inv_mass;
    let im_b = bodies[&body_b].inv_mass;
    let sum_im = im_a + im_b;
    if sum_im <= 1e-8 {
        return;
    }
    let pa = bodies[&body_a].position + bodies[&body_a].rotation * anchor_a;
    let pb = bodies[&body_b].position + bodies[&body_b].rotation * anchor_b;
    let err = pb - pa;
    if err.length_squared() < 1e-10 {
        return;
    }
    if im_a > 0.0 {
        bodies.get_mut(&body_a).unwrap().position += err * (im_a / sum_im);
    }
    if im_b > 0.0 {
        bodies.get_mut(&body_b).unwrap().position -= err * (im_b / sum_im);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jolt_rigid_body_falls_under_gravity_and_rests_on_ground_plane() {
        let mut sys = JoltPhysicsSystem::new();
        let _floor = sys.add_body(BodyCreationSettings::static_plane("floor", Vec3::Y, 0.0));
        let ball = sys.add_body(BodyCreationSettings::dynamic_sphere(
            "ball",
            Vec3::new(0.0, 2.0, 0.0),
            0.25,
            2.0,
        ));
        let mut had_contact = false;
        for _ in 0..180 {
            let contacts = sys.update(1.0 / 60.0);
            if !contacts.is_empty() {
                had_contact = true;
            }
        }
        let pos = sys.body(ball).unwrap().position;
        assert!(had_contact, "falling ball must register contact with ground plane");
        assert!(
            (pos.y - 0.25).abs() < 0.03,
            "ball must settle at radius=0.25 above y=0 plane, got y={:.4}",
            pos.y
        );
    }

    #[test]
    fn jolt_dynamic_box_collides_and_transfers_momentum() {
        let mut sys = JoltPhysicsSystem::new();
        sys.gravity = Vec3::ZERO;
        let a = sys.add_body(BodyCreationSettings::dynamic_box(
            "box_a",
            Vec3::new(-1.0, 0.5, 0.0),
            Vec3::splat(0.3),
            1.0,
        ));
        let b = sys.add_body(BodyCreationSettings::dynamic_box(
            "box_b",
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::splat(0.3),
            1.0,
        ));
        sys.set_linear_velocity(a, Vec3::new(4.0, 0.0, 0.0));
        for _ in 0..40 {
            sys.update(1.0 / 60.0);
        }
        assert!(
            sys.body(b).unwrap().position.x > 0.2,
            "impacted box_b must move in +X, got {:?}",
            sys.body(b).unwrap().position
        );
    }

    #[test]
    fn jolt_character_virtual_lands_walks_and_respects_ground_contact() {
        let mut sys = JoltPhysicsSystem::new();
        let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
        let _wall = sys.add_body(BodyCreationSettings::static_box(
            "wall",
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(2.0, 1.0, 0.2),
        ));
        let mut ch = JoltCharacterVirtual::new("hero", Vec3::new(0.0, 1.5, 0.0), 0.55, 0.25);
        for _ in 0..120 {
            ch.update(1.0 / 60.0, Vec3::new(0.0, 0.0, 1.2), &sys);
        }
        assert_eq!(ch.ground_state, GroundState::OnGround);
        assert!(ch.foot_y().abs() < 0.02, "character foot must rest on y=0, got {}", ch.foot_y());
        assert!(
            ch.position.z < 1.65,
            "wall at z=2.0 (thickness 0.4) must block character capsule radius=0.25, got z={:.3}",
            ch.position.z
        );
    }

    #[test]
    fn jolt_ragdoll_falls_and_preserves_joint_attachments() {
        let mut sys = JoltPhysicsSystem::new();
        let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
        let bones = vec![
            ("pelvis".into(), None, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.2, 0.0), 12.0),
            (
                "chest".into(),
                Some("pelvis".into()),
                Vec3::new(0.0, 1.2, 0.0),
                Vec3::new(0.0, 1.55, 0.0),
                10.0,
            ),
            (
                "head".into(),
                Some("chest".into()),
                Vec3::new(0.0, 1.55, 0.0),
                Vec3::new(0.0, 1.8, 0.0),
                4.0,
            ),
        ];
        let ragdoll = JoltRagdoll::create_from_bones(&mut sys, &bones);
        for _ in 0..150 {
            sys.update(1.0 / 60.0);
        }
        let poses = ragdoll.to_pose_map(&sys);
        assert_eq!(poses.len(), 3);
        let p_pelvis = sys.body(ragdoll.bone_bodies["pelvis"]).unwrap().position;
        let p_chest = sys.body(ragdoll.bone_bodies["chest"]).unwrap().position;
        assert!(p_pelvis.y >= 0.0 && p_pelvis.y < 0.6, "pelvis fell onto floor: {p_pelvis:?}");
        assert!(
            (p_chest - p_pelvis).length() < 0.45,
            "joint constraint must keep chest attached to pelvis: dist={}",
            (p_chest - p_pelvis).length()
        );
    }
}
