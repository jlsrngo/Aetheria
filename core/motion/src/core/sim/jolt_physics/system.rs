//! Authoritative `JoltPhysicsSystem` state, body accessors, and adapter contract.
use super::backend::RapierBackend;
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

/// Per-body state snapshot for deterministic timeline scrubbing & caching (`MOT-03`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltBodySnapshot {
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub sleeping: bool,
    pub sleep_time: f32,
}

/// Complete world snapshot at one simulation frame/time (`MOT-03`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltWorldSnapshot {
    pub frame: i32,
    pub time_s: f32,
    pub bodies: BTreeMap<JoltBodyId, JoltBodySnapshot>,
}

/// Complete deterministic pure-Rust `JoltPhysicsSystem`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltPhysicsSystem {
    pub gravity: Vec3,
    pub velocity_steps: usize,
    pub position_steps: usize,
    pub baumgarte: f32,
    pub slop: f32,
    /// Substeps per `update(dt)` call (Blender `rigidbody.cc` default = 10).
    #[serde(default = "default_jolt_substeps")]
    pub substeps: u32,
    /// Accumulated simulation time in seconds advanced via `update(dt)`.
    #[serde(default)]
    pub sim_time_s: f32,
    pub bodies: BTreeMap<JoltBodyId, JoltBody>,
    pub constraints: Vec<JoltConstraint>,
    pub last_contacts: Vec<JoltContactManifold>,
    /// K-SIM8 allow sleeping (deactivation) globally.
    #[serde(default = "default_true_sleep")]
    pub allow_sleeping: bool,
    /// K-SIM9 breakable-constraint break events accumulated this session.
    #[serde(default)]
    pub broken_constraints: Vec<BrokenConstraintEvent>,
    /// Cached rigid-body snapshots keyed by frame index for backward/forward scrubbing.
    #[serde(default)]
    pub snapshots: BTreeMap<i32, JoltWorldSnapshot>,
    next_id: u32,
    #[serde(skip, default)]
    pub(crate) backend: RapierBackend,
}

fn default_true_sleep() -> bool {
    true
}

fn default_jolt_substeps() -> u32 {
    10
}

impl Default for JoltPhysicsSystem {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            velocity_steps: 10,
            position_steps: 4,
            baumgarte: 0.22,
            slop: 0.002,
            substeps: 10,
            sim_time_s: 0.0,
            bodies: BTreeMap::new(),
            constraints: Vec::new(),
            last_contacts: Vec::new(),
            allow_sleeping: true,
            broken_constraints: Vec::new(),
            snapshots: BTreeMap::new(),
            next_id: 1,
            backend: RapierBackend::default(),
        }
    }
}

impl JoltPhysicsSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// Executes one deterministic `Update(dt)` backed by `rapier3d`,
    /// splitting `dt` into at least `self.substeps` equal substeps so slow-FPS
    /// frames never suffer silent `dt` clamping (`MOT-03`).
    pub fn update(&mut self, dt: f32) -> &[JoltContactManifold] {
        if !dt.is_finite() || dt <= 0.0 {
            return &self.last_contacts;
        }
        let mut backend = std::mem::take(&mut self.backend);
        let contacts = backend.step_system(self, dt);
        self.backend = backend;
        self.last_contacts = contacts;
        self.sim_time_s += dt;
        &self.last_contacts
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
            ccd_enabled: settings.ccd_enabled,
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

    /// Captures all body transforms and velocities at `(frame, time_s)`.
    pub fn record_snapshot(&mut self, frame: i32, time_s: f32) {
        let mut snap_bodies = BTreeMap::new();
        for (&id, b) in &self.bodies {
            snap_bodies.insert(
                id,
                JoltBodySnapshot {
                    position: b.position,
                    rotation: b.rotation,
                    linear_velocity: b.linear_velocity,
                    angular_velocity: b.angular_velocity,
                    sleeping: b.sleeping,
                    sleep_time: b.sleep_time,
                },
            );
        }
        self.snapshots.insert(
            frame,
            JoltWorldSnapshot {
                frame,
                time_s,
                bodies: snap_bodies,
            },
        );
    }

    /// Restores rigid body transforms/velocities from cached `frame` (`false` if missing).
    pub fn restore_snapshot(&mut self, frame: i32) -> bool {
        let Some(snap) = self.snapshots.get(&frame).cloned() else {
            return false;
        };
        for (&id, bs) in &snap.bodies {
            if let Some(b) = self.bodies.get_mut(&id) {
                b.position = bs.position;
                b.rotation = bs.rotation;
                b.linear_velocity = bs.linear_velocity;
                b.angular_velocity = bs.angular_velocity;
                b.sleeping = bs.sleeping;
                b.sleep_time = bs.sleep_time;
            }
        }
        self.sim_time_s = snap.time_s;
        true
    }

    /// Looks up the latest snapshot at or near `time_s` for non-destructive timeline scrubbing.
    pub fn snapshot_at_time(&self, time_s: f32) -> Option<&JoltWorldSnapshot> {
        let mut best: Option<&JoltWorldSnapshot> = None;
        let mut best_diff = f32::INFINITY;
        for snap in self.snapshots.values() {
            if snap.time_s <= time_s + 1e-4 {
                let d = (time_s - snap.time_s).abs();
                if d < best_diff {
                    best_diff = d;
                    best = Some(snap);
                }
            }
        }
        best.or_else(|| self.snapshots.values().next())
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
