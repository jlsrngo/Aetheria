//! Authoritative `JoltPhysicsSystem` state, body accessors, and adapter contract.
use super::body::{BodyCreationSettings, JoltBody};
use super::contact::JoltContactManifold;
use super::joint::JoltConstraint;
use super::types::{JoltBodyId, MotionType};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// K-SIM9 record of a breakable constraint that exceeded its threshold.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrokenConstraintEvent {
    pub body_a: JoltBodyId,
    pub body_b: JoltBodyId,
    pub impulse: f32,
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
    /// K-SIM8 allow sleeping (deactivation) globally.
    #[serde(default = "default_true_sleep")]
    pub allow_sleeping: bool,
    /// K-SIM9 breakable-constraint break events accumulated this session.
    #[serde(default)]
    pub broken_constraints: Vec<BrokenConstraintEvent>,
    next_id: u32,
}

fn default_true_sleep() -> bool {
    true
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
            allow_sleeping: true,
            broken_constraints: Vec::new(),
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
                settings
                    .local_inv_inertia_override
                    .filter(|v| v.length_squared() > 0.0)
                    .unwrap_or_else(|| settings.shape.local_inv_inertia(settings.mass)),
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
            sleeping: settings.start_deactivated,
            sleep_time: 0.0,
            collision_collections: settings.collision_collections,
            sleep_linear_threshold: settings.sleep_linear_threshold,
            sleep_angular_threshold: settings.sleep_angular_threshold,
        };
        self.bodies.insert(id, body);
        id
    }

    pub fn add_constraint(&mut self, c: JoltConstraint) {
        self.constraints.push(c);
    }

    /// K-SIM9 Connect: chains consecutive bodies with Point constraints
    /// (anchors at the midpoint between current centers, in local space).
    /// Returns the number of constraints created.
    pub fn connect_chain(&mut self, ids: &[JoltBodyId]) -> Result<usize, String> {
        if ids.len() < 2 {
            return Err("[CHECK] connect_chain needs at least 2 bodies".into());
        }
        let mut created = 0usize;
        for pair in ids.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (pa, ra, pb, rb) = match (self.bodies.get(&a), self.bodies.get(&b)) {
                (Some(x), Some(y)) => (x.position, x.rotation, y.position, y.rotation),
                _ => return Err(format!("[CHECK] connect_chain: unknown body {a:?} or {b:?}")),
            };
            let mid = (pa + pb) * 0.5;
            let anchor_a = ra.inverse() * (mid - pa);
            let anchor_b = rb.inverse() * (mid - pb);
            self.constraints.push(JoltConstraint::Point {
                body_a: a,
                body_b: b,
                anchor_a,
                anchor_b,
                break_threshold: 0.0,
                disable_linked_collisions: false,
                override_iterations: 0,
            });
            created += 1;
        }
        Ok(created)
    }

    pub fn body(&self, id: JoltBodyId) -> Option<&JoltBody> {
        self.bodies.get(&id)
    }

    pub fn body_mut(&mut self, id: JoltBodyId) -> Option<&mut JoltBody> {
        self.bodies.get_mut(&id)
    }

    pub fn body_by_label(&self, label: &str) -> Option<&JoltBody> {
        self.bodies.values().find(|b| b.label == label)
    }

    pub fn body_by_label_mut(&mut self, label: &str) -> Option<&mut JoltBody> {
        self.bodies.values_mut().find(|b| b.label == label)
    }

    pub fn remove_bodies_by_label(&mut self, label: &str) {
        self.bodies.retain(|_, b| b.label != label);
    }

    pub fn set_linear_velocity(&mut self, id: JoltBodyId, vel: Vec3) {
        if let Some(b) = self.bodies.get_mut(&id) {
            b.linear_velocity = vel;
            b.sleeping = false;
            b.sleep_time = 0.0;
        }
    }

    pub fn add_impulse(&mut self, id: JoltBodyId, impulse: Vec3) {
        if let Some(b) = self.bodies.get_mut(&id) {
            if b.inv_mass > 0.0 {
                b.linear_velocity += impulse * b.inv_mass;
                b.sleeping = false;
                b.sleep_time = 0.0;
            }
        }
    }

    /// K-SIM8 wake helper (also used internally by contact wakes).
    pub fn wake_body(&mut self, id: JoltBodyId) {
        if let Some(b) = self.bodies.get_mut(&id) {
            b.sleeping = false;
            b.sleep_time = 0.0;
        }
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
