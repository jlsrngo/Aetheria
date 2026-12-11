//! Authoritative `JoltPhysicsSystem` state, body accessors, and adapter contract.
use super::body::{BodyCreationSettings, JoltBody};
use super::contact::JoltContactManifold;
use super::joint::JoltConstraint;
use super::types::{JoltBodyId, MotionType};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
        }
    }

    pub fn add_impulse(&mut self, id: JoltBodyId, impulse: Vec3) {
        if let Some(b) = self.bodies.get_mut(&id) {
            if b.inv_mass > 0.0 {
                b.linear_velocity += impulse * b.inv_mass;
            }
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
