//! Deterministic Rapier 3D rigid body, collider, contact-event, and joint constraint solver
//! for `BLENDER-PARITY-ROADMAP.md` (P0 G-01..G-03).
//!
//! Uses `rapier3d` with `enhanced-determinism` and ordered `BTreeMap` storage so repeated runs
//! produce identical transforms, contacts, and impulse responses.

use rapier3d::dynamics::{
    CCDSolver, CoefficientCombineRule, FixedJointBuilder, GenericJoint, ImpulseJointSet,
    IntegrationParameters, IslandManager, MultibodyJointSet, PrismaticJointBuilder,
    RevoluteJointBuilder, RigidBodyBuilder, RigidBodyHandle, RigidBodySet, RopeJointBuilder,
    SoftBodySet, SpringJointBuilder,
};
use rapier3d::geometry::{
    BroadPhaseBvh, ColliderBuilder, ColliderHandle, ColliderSet, CollisionEvent, Group,
    InteractionGroups, InteractionTestMode, NarrowPhase, SharedShape,
};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::pipeline::{ActiveEvents, ChannelEventCollector, PhysicsPipeline};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::Receiver;

pub const PHYSICS_SOLVER_VERSION: u32 = 1;
pub const DEFAULT_GRAVITY_M_S2: [f32; 3] = [0.0, -9.81, 0.0];
pub const DEFAULT_FIXED_DT: f32 = 1.0 / 240.0;
pub const MAX_PHYSICS_BODIES: usize = 512;
pub const MAX_PHYSICS_JOINTS: usize = 512;
pub const MAX_SIM_DURATION_SEC: f32 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PhysicsBodyKind {
    #[default]
    Dynamic,
    Fixed,
    KinematicPosition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompoundPartSpec {
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default = "default_identity_quat")]
    pub rotation_xyzw: [f32; 4],
    pub shape: Box<PhysicsShapeSpec>,
}

fn default_identity_quat() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PhysicsShapeSpec {
    Sphere {
        #[serde(alias = "radiusM")]
        radius_m: f32,
    },
    Box {
        #[serde(alias = "halfExtentsM")]
        half_extents_m: [f32; 3],
    },
    Capsule {
        #[serde(alias = "halfHeightM")]
        half_height_m: f32,
        #[serde(alias = "radiusM")]
        radius_m: f32,
    },
    Plane {
        normal: [f32; 3],
    },
    ConvexHull {
        points: Vec<[f32; 3]>,
    },
    TriMesh {
        vertices: Vec<[f32; 3]>,
        indices: Vec<[u32; 3]>,
    },
    /// Reference to a scene prop, set, or glTF asset (`prop:<id>`, `set:<id>`, or path)
    /// resolved into a static `TriMesh` before simulation.
    MeshRef {
        source: String,
    },
    Compound {
        parts: Vec<CompoundPartSpec>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsBodySpec {
    pub id: String,
    #[serde(default)]
    pub kind: PhysicsBodyKind,
    pub shape: PhysicsShapeSpec,
    #[serde(default = "default_mass_kg", alias = "massKg")]
    pub mass_kg: f32,
    #[serde(default = "default_restitution")]
    pub restitution: f32,
    #[serde(default = "default_friction")]
    pub friction: f32,
    #[serde(default, alias = "linearDamping")]
    pub linear_damping: f32,
    #[serde(default = "default_angular_damping", alias = "angularDamping")]
    pub angular_damping: f32,
    #[serde(default, alias = "pos")]
    pub position: [f32; 3],
    #[serde(default = "default_quat", alias = "rotQuat")]
    pub rotation_xyzw: [f32; 4],
    #[serde(default, alias = "vel")]
    pub linear_velocity: [f32; 3],
    #[serde(default, alias = "angVel")]
    pub angular_velocity: [f32; 3],
    #[serde(default = "default_mask", alias = "collisionGroup")]
    pub collision_group: u32,
    #[serde(default = "default_mask", alias = "collisionMask")]
    pub collision_mask: u32,
    #[serde(default, alias = "isSensor")]
    pub is_sensor: bool,
    #[serde(default = "default_true", alias = "canSleep")]
    pub can_sleep: bool,
    #[serde(default = "default_true", alias = "enableCcd")]
    pub enable_ccd: bool,
}

fn default_mass_kg() -> f32 {
    1.0
}
fn default_restitution() -> f32 {
    0.3
}
fn default_friction() -> f32 {
    0.5
}
fn default_angular_damping() -> f32 {
    0.05
}
fn default_quat() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}
fn default_mask() -> u32 {
    0xFFFF_FFFF
}
fn default_true() -> bool {
    true
}

impl PhysicsBodySpec {
    pub fn sphere(id: impl Into<String>, mass_kg: f32, radius_m: f32) -> Self {
        Self {
            id: id.into(),
            kind: PhysicsBodyKind::Dynamic,
            shape: PhysicsShapeSpec::Sphere { radius_m },
            mass_kg,
            restitution: 0.3,
            friction: 0.5,
            linear_damping: 0.0,
            angular_damping: 0.05,
            position: [0.0, 0.0, 0.0],
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            linear_velocity: [0.0, 0.0, 0.0],
            angular_velocity: [0.0, 0.0, 0.0],
            collision_group: 0xFFFF_FFFF,
            collision_mask: 0xFFFF_FFFF,
            is_sensor: false,
            can_sleep: true,
            enable_ccd: true,
        }
    }

    pub fn cuboid(id: impl Into<String>, mass_kg: f32, half_extents_m: [f32; 3]) -> Self {
        Self {
            shape: PhysicsShapeSpec::Box { half_extents_m },
            ..Self::sphere(id, mass_kg, 0.5)
        }
    }

    pub fn fixed_floor(id: impl Into<String>, y_m: f32) -> Self {
        Self {
            id: id.into(),
            kind: PhysicsBodyKind::Fixed,
            shape: PhysicsShapeSpec::Plane {
                normal: [0.0, 1.0, 0.0],
            },
            mass_kg: 1.0,
            // Unit floor restitution paired with `Multiply` combine preserves colliding object's `e`.
            restitution: 1.0,
            friction: 0.6,
            linear_damping: 0.0,
            angular_damping: 0.0,
            position: [0.0, y_m, 0.0],
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            linear_velocity: [0.0, 0.0, 0.0],
            angular_velocity: [0.0, 0.0, 0.0],
            collision_group: 0xFFFF_FFFF,
            collision_mask: 0xFFFF_FFFF,
            is_sensor: false,
            can_sleep: false,
            enable_ccd: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PhysicsJointKind {
    Hinge {
        axis: [f32; 3],
        #[serde(default, alias = "limitsRad")]
        limits_rad: Option<[f32; 2]>,
        #[serde(default, alias = "motorTargetVel")]
        motor_target_vel: Option<f32>,
        #[serde(default, alias = "motorMaxForce")]
        motor_max_force: Option<f32>,
    },
    Slider {
        axis: [f32; 3],
        #[serde(default, alias = "limitsM")]
        limits_m: Option<[f32; 2]>,
        #[serde(default, alias = "motorTargetVel")]
        motor_target_vel: Option<f32>,
        #[serde(default, alias = "motorMaxForce")]
        motor_max_force: Option<f32>,
    },
    Fixed,
    Distance {
        #[serde(default, alias = "maxDistanceM")]
        max_distance_m: f32,
    },
    Spring {
        #[serde(alias = "restLengthM")]
        rest_length_m: f32,
        stiffness: f32,
        damping: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsJointSpec {
    pub id: String,
    #[serde(alias = "bodyA")]
    pub body_a: String,
    #[serde(alias = "bodyB")]
    pub body_b: String,
    #[serde(default, alias = "anchorA")]
    pub anchor_a: [f32; 3],
    #[serde(default, alias = "anchorB")]
    pub anchor_b: [f32; 3],
    pub kind: PhysicsJointKind,
    #[serde(default, alias = "contactsEnabled")]
    pub contacts_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedImpulseSpec {
    #[serde(alias = "atSec")]
    pub at_sec: f32,
    #[serde(alias = "bodyId")]
    pub body_id: String,
    pub impulse: [f32; 3],
    #[serde(default, alias = "torqueImpulse")]
    pub torque_impulse: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsSceneSpec {
    #[serde(default = "default_gravity")]
    pub gravity: [f32; 3],
    #[serde(default = "default_dt", alias = "fixedDt")]
    pub fixed_dt: f32,
    #[serde(default)]
    pub bodies: Vec<PhysicsBodySpec>,
    #[serde(default)]
    pub joints: Vec<PhysicsJointSpec>,
    #[serde(default)]
    pub impulses: Vec<TimedImpulseSpec>,
    #[serde(default, alias = "wind")]
    pub force_field: Option<crate::sim_core::SimForceField>,
}

fn default_gravity() -> [f32; 3] {
    DEFAULT_GRAVITY_M_S2
}
fn default_dt() -> f32 {
    DEFAULT_FIXED_DT
}

impl Default for PhysicsSceneSpec {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY_M_S2,
            fixed_dt: DEFAULT_FIXED_DT,
            bodies: Vec::new(),
            joints: Vec::new(),
            impulses: Vec::new(),
            force_field: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyPoseSnapshot {
    pub position: [f32; 3],
    pub rotation_xyzw: [f32; 4],
    pub linear_velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsStepFrame {
    pub time_sec: f32,
    pub bodies: BTreeMap<String, BodyPoseSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactEventRecord {
    pub step: usize,
    pub body_a: String,
    pub body_b: String,
    pub started: bool,
    pub sensor: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsSimResult {
    pub solver_version: u32,
    pub fixed_dt: f32,
    pub sample_fps: f32,
    pub duration_sec: f32,
    pub frames: Vec<PhysicsStepFrame>,
    pub contact_events: Vec<ContactEventRecord>,
}

fn check_vec3(v: [f32; 3], ctx: &str) -> Result<(), String> {
    if !v.iter().all(|x| x.is_finite()) {
        return Err(format!("[PERIKSA] Non-finite vec3 in {}", ctx));
    }
    Ok(())
}

fn validate_shape(id: &str, shape: &PhysicsShapeSpec, depth: usize) -> Result<(), String> {
    if depth > 2 {
        return Err(format!(
            "[PERIKSA] compound shape nesting depth exceeds limit on body '{}'",
            id
        ));
    }
    match shape {
        PhysicsShapeSpec::Sphere { radius_m } => {
            if !radius_m.is_finite() || *radius_m <= 0.0 || *radius_m > 1000.0 {
                return Err(format!(
                    "[PERIKSA] sphere body '{}' radius_m ({}) must be in (0, 1000]",
                    id, radius_m
                ));
            }
        }
        PhysicsShapeSpec::Box { half_extents_m } => {
            check_vec3(*half_extents_m, &format!("box '{}'.half_extents_m", id))?;
            if half_extents_m.iter().any(|&v| v <= 0.0 || v > 1000.0) {
                return Err(format!(
                    "[PERIKSA] box body '{}' half_extents_m {:?} must be in (0, 1000]",
                    id, half_extents_m
                ));
            }
        }
        PhysicsShapeSpec::Capsule {
            half_height_m,
            radius_m,
        } => {
            if !half_height_m.is_finite()
                || *half_height_m <= 0.0
                || !radius_m.is_finite()
                || *radius_m <= 0.0
            {
                return Err(format!("[PERIKSA] capsule body '{}' invalid dimensions", id));
            }
        }
        PhysicsShapeSpec::Plane { normal } => {
            check_vec3(*normal, &format!("plane '{}'.normal", id))?;
            let len2 = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
            if len2 < 1e-6 {
                return Err(format!("[PERIKSA] plane '{}' has zero normal", id));
            }
        }
        PhysicsShapeSpec::ConvexHull { points } => {
            if points.len() < 4 || points.len() > 4096 {
                return Err(format!(
                    "[PERIKSA] convexHull body '{}' needs 4..=4096 points",
                    id
                ));
            }
            for p in points {
                check_vec3(*p, &format!("convexHull '{}'.points", id))?;
            }
        }
        PhysicsShapeSpec::TriMesh { vertices, indices } => {
            if vertices.len() < 3 || vertices.len() > 65_536 {
                return Err(format!(
                    "[PERIKSA] triMesh body '{}' needs 3..=65536 vertices",
                    id
                ));
            }
            if indices.is_empty() || indices.len() > 20_000 {
                return Err(format!(
                    "[PERIKSA] triMesh body '{}' needs 1..=20000 triangles (got {})",
                    id,
                    indices.len()
                ));
            }
            for v in vertices {
                check_vec3(*v, &format!("triMesh '{}'.vertices", id))?;
            }
            let n = vertices.len() as u32;
            for (t_idx, tri) in indices.iter().enumerate() {
                if tri[0] >= n || tri[1] >= n || tri[2] >= n {
                    return Err(format!(
                        "[PERIKSA] triMesh body '{}' index {:?} >= vertex count {}",
                        id, tri, n
                    ));
                }
                if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                    return Err(format!(
                        "[PERIKSA] triMesh body '{}' triangle {} has duplicate vertex indices {:?}",
                        id, t_idx, tri
                    ));
                }
                let a = glam::Vec3::from(vertices[tri[0] as usize]);
                let b = glam::Vec3::from(vertices[tri[1] as usize]);
                let c = glam::Vec3::from(vertices[tri[2] as usize]);
                if (b - a).cross(c - a).length_squared() < 1e-12 {
                    return Err(format!(
                        "[PERIKSA] triMesh body '{}' triangle {} is degenerate (zero area)",
                        id, t_idx
                    ));
                }
            }
        }
        PhysicsShapeSpec::MeshRef { source } => {
            if source.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] meshRef body '{}' requires a non-empty source",
                    id
                ));
            }
        }
        PhysicsShapeSpec::Compound { parts } => {
            if parts.is_empty() || parts.len() > 16 {
                return Err(format!(
                    "[PERIKSA] compound body '{}' needs 1..=16 parts (got {})",
                    id,
                    parts.len()
                ));
            }
            for (idx, part) in parts.iter().enumerate() {
                match part.shape.as_ref() {
                    PhysicsShapeSpec::Plane { .. }
                    | PhysicsShapeSpec::TriMesh { .. }
                    | PhysicsShapeSpec::MeshRef { .. }
                    | PhysicsShapeSpec::Compound { .. } => {
                        return Err(format!(
                            "[PERIKSA] compound '{}'.parts[{}] must be a convex shape (Sphere/Box/Capsule/ConvexHull)",
                            id, idx
                        ));
                    }
                    _ => {}
                }
                check_vec3(part.position, &format!("compound '{}'.parts[{}].position", id, idx))?;
                if !part.rotation_xyzw.iter().all(|v| v.is_finite()) {
                    return Err(format!(
                        "[PERIKSA] compound '{}'.parts[{}] has non-finite rotation",
                        id, idx
                    ));
                }
                validate_shape(id, &part.shape, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn check_quat(q: [f32; 4], ctx: &str) -> Result<[f32; 4], String> {
    if !q.iter().all(|x| x.is_finite()) {
        return Err(format!("[PERIKSA] Non-finite quaternion in {}", ctx));
    }
    let len2 = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if len2 < 1e-8 {
        return Err(format!("[PERIKSA] Zero quaternion in {}", ctx));
    }
    let inv = 1.0 / len2.sqrt();
    Ok([q[0] * inv, q[1] * inv, q[2] * inv, q[3] * inv])
}

/// Strictly validates physics parameters with `[PERIKSA]` diagnostics against NaN/Inf and invalid ranges.
pub fn validate_physics_scene(scene: &PhysicsSceneSpec) -> Result<(), String> {
    check_vec3(scene.gravity, "scene.gravity")?;
    if !scene.fixed_dt.is_finite() || scene.fixed_dt <= 1e-5 || scene.fixed_dt > 0.1 {
        return Err(format!(
            "[PERIKSA] fixed_dt ({}) must be finite in (1e-5, 0.1]",
            scene.fixed_dt
        ));
    }
    if scene.bodies.len() > MAX_PHYSICS_BODIES {
        return Err(format!(
            "[PERIKSA] bodies count {} exceeds MAX_PHYSICS_BODIES {}",
            scene.bodies.len(),
            MAX_PHYSICS_BODIES
        ));
    }
    if scene.joints.len() > MAX_PHYSICS_JOINTS {
        return Err(format!(
            "[PERIKSA] joints count {} exceeds MAX_PHYSICS_JOINTS {}",
            scene.joints.len(),
            MAX_PHYSICS_JOINTS
        ));
    }

    let mut seen_ids = BTreeSet::new();
    for b in &scene.bodies {
        let id = b.id.trim();
        if id.is_empty() {
            return Err("[PERIKSA] physics body id must not be empty".to_string());
        }
        if !seen_ids.insert(id.to_string()) {
            return Err(format!("[PERIKSA] duplicate physics body id '{}'", id));
        }
        if b.kind == PhysicsBodyKind::Dynamic && (!b.mass_kg.is_finite() || b.mass_kg <= 0.0 || b.mass_kg > 1e6) {
            return Err(format!(
                "[PERIKSA] dynamic body '{}' mass_kg ({}) must be finite in (0, 1e6]",
                id, b.mass_kg
            ));
        }
        if !b.restitution.is_finite() || !(0.0..=1.0).contains(&b.restitution) {
            return Err(format!(
                "[PERIKSA] body '{}' restitution ({}) must be finite in [0, 1]",
                id, b.restitution
            ));
        }
        if !b.friction.is_finite() || !(0.0..=10.0).contains(&b.friction) {
            return Err(format!(
                "[PERIKSA] body '{}' friction ({}) must be finite in [0, 10]",
                id, b.friction
            ));
        }
        if !b.linear_damping.is_finite() || b.linear_damping < 0.0 {
            return Err(format!("[PERIKSA] body '{}' invalid linear_damping", id));
        }
        if !b.angular_damping.is_finite() || b.angular_damping < 0.0 {
            return Err(format!("[PERIKSA] body '{}' invalid angular_damping", id));
        }
        check_vec3(b.position, &format!("body '{}'.position", id))?;
        let _ = check_quat(b.rotation_xyzw, &format!("body '{}'.rotation_xyzw", id))?;
        check_vec3(b.linear_velocity, &format!("body '{}'.linear_velocity", id))?;
        check_vec3(b.angular_velocity, &format!("body '{}'.angular_velocity", id))?;

        if matches!(
            b.shape,
            PhysicsShapeSpec::TriMesh { .. } | PhysicsShapeSpec::MeshRef { .. }
        ) && b.kind != PhysicsBodyKind::Fixed
        {
            return Err(format!(
                "[PERIKSA] triMesh/meshRef body '{}' is only valid for Fixed bodies",
                id
            ));
        }

        validate_shape(id, &b.shape, 0)?;
    }

    let mut joint_ids = BTreeSet::new();
    for j in &scene.joints {
        let jid = j.id.trim();
        if jid.is_empty() || !joint_ids.insert(jid.to_string()) {
            return Err(format!("[PERIKSA] invalid or duplicate joint id '{}'", j.id));
        }
        if j.body_a == j.body_b {
            return Err(format!("[PERIKSA] joint '{}' cannot attach body '{}' to itself", jid, j.body_a));
        }
        if !seen_ids.contains(j.body_a.trim()) || !seen_ids.contains(j.body_b.trim()) {
            return Err(format!(
                "[PERIKSA] joint '{}' references unknown body ('{}' / '{}')",
                jid, j.body_a, j.body_b
            ));
        }
        check_vec3(j.anchor_a, &format!("joint '{}'.anchor_a", jid))?;
        check_vec3(j.anchor_b, &format!("joint '{}'.anchor_b", jid))?;
        match &j.kind {
            PhysicsJointKind::Hinge { axis, limits_rad: limits, .. }
            | PhysicsJointKind::Slider { axis, limits_m: limits, .. } => {
                check_vec3(*axis, &format!("joint '{}'.axis", jid))?;
                if axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2] < 1e-8 {
                    return Err(format!("[PERIKSA] joint '{}' has zero axis", jid));
                }
                if let Some([lo, hi]) = limits {
                    if !lo.is_finite() || !hi.is_finite() || lo > hi {
                        return Err(format!("[PERIKSA] joint '{}' invalid limits {:?}", jid, limits));
                    }
                }
            }
            PhysicsJointKind::Fixed => {}
            PhysicsJointKind::Distance { max_distance_m } => {
                if !max_distance_m.is_finite() || *max_distance_m < 0.0 {
                    return Err(format!("[PERIKSA] distance joint '{}' invalid max_distance_m", jid));
                }
            }
            PhysicsJointKind::Spring {
                rest_length_m,
                stiffness,
                damping,
            } => {
                if !rest_length_m.is_finite()
                    || *rest_length_m < 0.0
                    || !stiffness.is_finite()
                    || *stiffness < 0.0
                    || !damping.is_finite()
                    || *damping < 0.0
                {
                    return Err(format!("[PERIKSA] spring joint '{}' invalid params", jid));
                }
            }
        }
    }

    for imp in &scene.impulses {
        if !seen_ids.contains(imp.body_id.trim()) {
            return Err(format!("[PERIKSA] impulse references unknown body '{}'", imp.body_id));
        }
        if !imp.at_sec.is_finite() || imp.at_sec < 0.0 {
            return Err(format!("[PERIKSA] impulse invalid at_sec {}", imp.at_sec));
        }
        check_vec3(imp.impulse, &format!("impulse '{}'.impulse", imp.body_id))?;
        if let Some(t) = imp.torque_impulse {
            check_vec3(t, &format!("impulse '{}'.torque", imp.body_id))?;
        }
    }
    if let Some(ref ff) = scene.force_field {
        check_vec3(ff.gravity, "force_field.gravity")?;
        check_vec3(ff.wind_accel, "force_field.wind_accel")?;
        check_vec3(ff.wind_gust_amp, "force_field.wind_gust_amp")?;
        if !ff.wind_gust_hz.is_finite() || ff.wind_gust_hz < 0.0 {
            return Err("[PERIKSA] force_field.wind_gust_hz must be finite >= 0".to_string());
        }
    }
    Ok(())
}

/// Stateful deterministic Rapier 3D simulation world.
pub struct PhysicsWorld {
    gravity: Vector,
    integration_parameters: IntegrationParameters,
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
    event_collector: ChannelEventCollector,
    collision_rx: Receiver<CollisionEvent>,
    body_handles: BTreeMap<String, RigidBodyHandle>,
    collider_to_body_id: HashMap<ColliderHandle, String>,
    step_count: usize,
    sim_time_sec: f32,
    force_field: Option<crate::sim_core::SimForceField>,
    pub contact_events: Vec<ContactEventRecord>,
}

impl PhysicsWorld {
    pub fn from_scene(scene: &PhysicsSceneSpec) -> Result<Self, String> {
        validate_physics_scene(scene)?;

        let mut integration_parameters = IntegrationParameters::default();
        integration_parameters.dt = scene.fixed_dt;

        let (collision_tx, collision_rx) = std::sync::mpsc::channel();
        let (force_tx, _force_rx) = std::sync::mpsc::channel();
        let (tear_tx, _tear_rx) = std::sync::mpsc::channel();
        let event_collector = ChannelEventCollector::new(collision_tx, force_tx, tear_tx);

        let mut world = Self {
            gravity: Vector::new(scene.gravity[0], scene.gravity[1], scene.gravity[2]),
            integration_parameters,
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad_phase: BroadPhaseBvh::new(),
            narrow_phase: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::new(),
            ccd_solver: CCDSolver::new(),
            event_collector,
            collision_rx,
            body_handles: BTreeMap::new(),
            collider_to_body_id: HashMap::new(),
            step_count: 0,
            sim_time_sec: 0.0,
            force_field: scene.force_field,
            contact_events: Vec::new(),
        };

        // Insert bodies in deterministic sorted `id` order.
        let mut sorted_bodies = scene.bodies.clone();
        sorted_bodies.sort_by(|a, b| a.id.cmp(&b.id));
        for spec in &sorted_bodies {
            world.insert_body(spec)?;
        }

        let mut sorted_joints = scene.joints.clone();
        sorted_joints.sort_by(|a, b| a.id.cmp(&b.id));
        for joint in &sorted_joints {
            world.insert_joint(joint)?;
        }

        Ok(world)
    }

    fn insert_body(&mut self, spec: &PhysicsBodySpec) -> Result<RigidBodyHandle, String> {
        let q = check_quat(spec.rotation_xyzw, &spec.id)?;
        let pose = Pose::from_parts(
            Vector::new(spec.position[0], spec.position[1], spec.position[2]),
            Rotation::from_xyzw(q[0], q[1], q[2], q[3]),
        );

        let mut rb_builder = match spec.kind {
            PhysicsBodyKind::Dynamic => RigidBodyBuilder::dynamic(),
            PhysicsBodyKind::Fixed => RigidBodyBuilder::fixed(),
            PhysicsBodyKind::KinematicPosition => RigidBodyBuilder::kinematic_position_based(),
        };
        rb_builder = rb_builder
            .pose(pose)
            .linvel(Vector::new(
                spec.linear_velocity[0],
                spec.linear_velocity[1],
                spec.linear_velocity[2],
            ))
            .angvel(Vector::new(
                spec.angular_velocity[0],
                spec.angular_velocity[1],
                spec.angular_velocity[2],
            ))
            .linear_damping(spec.linear_damping)
            .angular_damping(spec.angular_damping)
            .can_sleep(spec.can_sleep)
            .ccd_enabled(spec.enable_ccd);

        let rb_handle = self.bodies.insert(rb_builder.build());

        let shared_shape = build_shared_shape(&spec.id, &spec.shape)?;
        let mut col_builder = ColliderBuilder::new(shared_shape);

        if spec.kind == PhysicsBodyKind::Dynamic && !spec.is_sensor {
            col_builder = col_builder.mass(spec.mass_kg);
        }

        let groups = InteractionGroups::new(
            Group::from_bits_truncate(spec.collision_group),
            Group::from_bits_truncate(spec.collision_mask),
            InteractionTestMode::And,
        );

        col_builder = col_builder
            .friction(spec.friction)
            .restitution(spec.restitution)
            .restitution_combine_rule(CoefficientCombineRule::Multiply)
            .collision_groups(groups)
            .sensor(spec.is_sensor)
            .active_events(ActiveEvents::COLLISION_EVENTS);

        let col_handle =
            self.colliders
                .insert_with_parent(col_builder.build(), rb_handle, &mut self.bodies);

        let id = spec.id.trim().to_string();
        self.body_handles.insert(id.clone(), rb_handle);
        self.collider_to_body_id.insert(col_handle, id);
        Ok(rb_handle)
    }

    fn insert_joint(&mut self, joint: &PhysicsJointSpec) -> Result<(), String> {
        let ha = *self
            .body_handles
            .get(joint.body_a.trim())
            .ok_or_else(|| format!("[PERIKSA] Missing joint body_a '{}'", joint.body_a))?;
        let hb = *self
            .body_handles
            .get(joint.body_b.trim())
            .ok_or_else(|| format!("[PERIKSA] Missing joint body_b '{}'", joint.body_b))?;
        let anchor1 = Vector::new(joint.anchor_a[0], joint.anchor_a[1], joint.anchor_a[2]);
        let anchor2 = Vector::new(joint.anchor_b[0], joint.anchor_b[1], joint.anchor_b[2]);

        let generic: GenericJoint = match &joint.kind {
            PhysicsJointKind::Hinge {
                axis,
                limits_rad,
                motor_target_vel,
                motor_max_force,
            } => {
                let ax = Vector::new(axis[0], axis[1], axis[2]).normalize();
                let mut b = RevoluteJointBuilder::new(ax)
                    .local_anchor1(anchor1)
                    .local_anchor2(anchor2)
                    .contacts_enabled(joint.contacts_enabled);
                if let Some(lim) = limits_rad {
                    b = b.limits(*lim);
                }
                if let Some(vel) = motor_target_vel {
                    b = b.motor_velocity(*vel, motor_max_force.unwrap_or(100.0));
                }
                b.build().into()
            }
            PhysicsJointKind::Slider {
                axis,
                limits_m,
                motor_target_vel,
                motor_max_force,
            } => {
                let ax = Vector::new(axis[0], axis[1], axis[2]).normalize();
                let mut b = PrismaticJointBuilder::new(ax)
                    .local_anchor1(anchor1)
                    .local_anchor2(anchor2)
                    .contacts_enabled(joint.contacts_enabled);
                if let Some(lim) = limits_m {
                    b = b.limits(*lim);
                }
                if let Some(vel) = motor_target_vel {
                    b = b.motor_velocity(*vel, motor_max_force.unwrap_or(100.0));
                }
                b.build().into()
            }
            PhysicsJointKind::Fixed => FixedJointBuilder::new()
                .local_anchor1(anchor1)
                .local_anchor2(anchor2)
                .contacts_enabled(joint.contacts_enabled)
                .build()
                .into(),
            PhysicsJointKind::Distance { max_distance_m } => {
                RopeJointBuilder::new(*max_distance_m)
                    .local_anchor1(anchor1)
                    .local_anchor2(anchor2)
                    .contacts_enabled(joint.contacts_enabled)
                    .build()
                    .into()
            }
            PhysicsJointKind::Spring {
                rest_length_m,
                stiffness,
                damping,
            } => SpringJointBuilder::new(*rest_length_m, *stiffness, *damping)
                .local_anchor1(anchor1)
                .local_anchor2(anchor2)
                .contacts_enabled(joint.contacts_enabled)
                .build()
                .into(),
        };

        self.impulse_joints.insert(ha, hb, generic, true);
        Ok(())
    }

    pub fn apply_impulse(
        &mut self,
        body_id: &str,
        impulse: [f32; 3],
        torque_impulse: Option<[f32; 3]>,
    ) -> Result<(), String> {
        let handle = *self
            .body_handles
            .get(body_id)
            .ok_or_else(|| format!("[PERIKSA] Unknown body '{}' for impulse", body_id))?;
        let rb = self
            .bodies
            .get_mut(handle)
            .ok_or_else(|| format!("[PERIKSA] Invalid body handle for '{}'", body_id))?;
        rb.apply_impulse(Vector::new(impulse[0], impulse[1], impulse[2]), true);
        if let Some(t) = torque_impulse {
            rb.apply_torque_impulse(Vector::new(t[0], t[1], t[2]), true);
        }
        Ok(())
    }

    pub fn step(&mut self, dt_sec: f32) {
        if let Some(ff) = self.force_field {
            let phase = self.sim_time_sec * ff.wind_gust_hz * std::f32::consts::TAU;
            let gust = phase.sin();
            let wx = ff.wind_accel[0] + ff.wind_gust_amp[0] * gust;
            let wy = ff.wind_accel[1] + ff.wind_gust_amp[1] * gust;
            let wz = ff.wind_accel[2] + ff.wind_gust_amp[2] * gust;
            if wx.abs() > 1e-6 || wy.abs() > 1e-6 || wz.abs() > 1e-6 {
                let wf = Vector::new(wx, wy, wz);
                for &handle in self.body_handles.values() {
                    if let Some(rb) = self.bodies.get_mut(handle) {
                        if rb.is_dynamic() {
                            rb.reset_forces(false);
                            rb.add_force(wf, true);
                        }
                    }
                }
            }
        }
        self.integration_parameters.dt = dt_sec;
        self.pipeline.step(
            self.gravity,
            &self.integration_parameters,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.soft_bodies,
            &mut self.ccd_solver,
            &(),
            &self.event_collector,
        );
        self.step_count += 1;
        self.sim_time_sec = self.step_count as f32 * dt_sec;

        while let Ok(ev) = self.collision_rx.try_recv() {
            let (h1, h2, started, flags) = match ev {
                CollisionEvent::Started(a, b, f) => (a, b, true, f),
                CollisionEvent::Stopped(a, b, f) => (a, b, false, f),
            };
            let id_a = self
                .collider_to_body_id
                .get(&h1)
                .cloned()
                .unwrap_or_else(|| "unknown".to_string());
            let id_b = self
                .collider_to_body_id
                .get(&h2)
                .cloned()
                .unwrap_or_else(|| "unknown".to_string());
            let (body_a, body_b) = if id_a <= id_b { (id_a, id_b) } else { (id_b, id_a) };
            self.contact_events.push(ContactEventRecord {
                step: self.step_count,
                body_a,
                body_b,
                started,
                sensor: flags.contains(rapier3d::geometry::CollisionEventFlags::SENSOR),
            });
        }
    }

    pub fn snapshot(&self, time_sec: f32) -> PhysicsStepFrame {
        let mut bodies = BTreeMap::new();
        for (id, &handle) in &self.body_handles {
            if let Some(rb) = self.bodies.get(handle) {
                let pos = rb.translation();
                let rot = rb.rotation();
                let lv = rb.linvel();
                let av = rb.angvel();
                bodies.insert(
                    id.clone(),
                    BodyPoseSnapshot {
                        position: [pos.x, pos.y, pos.z],
                        rotation_xyzw: [rot.x, rot.y, rot.z, rot.w],
                        linear_velocity: [lv.x, lv.y, lv.z],
                        angular_velocity: [av.x, av.y, av.z],
                    },
                );
            }
        }
        PhysicsStepFrame { time_sec, bodies }
    }

    pub fn body_pose(&self, body_id: &str) -> Option<BodyPoseSnapshot> {
        let handle = self.body_handles.get(body_id)?;
        let rb = self.bodies.get(*handle)?;
        let pos = rb.translation();
        let rot = rb.rotation();
        let lv = rb.linvel();
        let av = rb.angvel();
        Some(BodyPoseSnapshot {
            position: [pos.x, pos.y, pos.z],
            rotation_xyzw: [rot.x, rot.y, rot.z, rot.w],
            linear_velocity: [lv.x, lv.y, lv.z],
            angular_velocity: [av.x, av.y, av.z],
        })
    }
}

/// Runs a complete fixed-timestep deterministic simulation over `duration_sec` and records snapshots at `sample_fps`.
pub fn simulate_physics_scene(
    scene: &PhysicsSceneSpec,
    duration_sec: f32,
    sample_fps: f32,
) -> Result<PhysicsSimResult, String> {
    if !duration_sec.is_finite() || duration_sec <= 0.0 || duration_sec > MAX_SIM_DURATION_SEC {
        return Err(format!(
            "[PERIKSA] duration_sec ({}) must be finite in (0, {}]",
            duration_sec, MAX_SIM_DURATION_SEC
        ));
    }
    if !sample_fps.is_finite() || !(1.0..=240.0).contains(&sample_fps) {
        return Err(format!(
            "[PERIKSA] sample_fps ({}) must be finite in [1, 240]",
            sample_fps
        ));
    }

    let mut world = PhysicsWorld::from_scene(scene)?;
    let dt = scene.fixed_dt;
    let total_steps = ((duration_sec / dt).ceil() as usize).max(1);
    let sample_interval = (1.0 / (sample_fps * dt)).round().max(1.0) as usize;

    let mut sorted_impulses: Vec<(usize, &TimedImpulseSpec)> = scene
        .impulses
        .iter()
        .map(|imp| (((imp.at_sec / dt).round() as usize), imp))
        .collect();
    sorted_impulses.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.body_id.cmp(&b.1.body_id)));
    let mut imp_cursor = 0usize;

    let mut frames = Vec::with_capacity((duration_sec * sample_fps) as usize + 2);
    frames.push(world.snapshot(0.0));

    for step_idx in 0..total_steps {
        while imp_cursor < sorted_impulses.len() && sorted_impulses[imp_cursor].0 == step_idx {
            let imp = sorted_impulses[imp_cursor].1;
            world.apply_impulse(&imp.body_id, imp.impulse, imp.torque_impulse)?;
            imp_cursor += 1;
        }
        world.step(dt);
        let done_steps = step_idx + 1;
        if done_steps % sample_interval == 0 || done_steps == total_steps {
            frames.push(world.snapshot(done_steps as f32 * dt));
        }
    }

    Ok(PhysicsSimResult {
        solver_version: PHYSICS_SOLVER_VERSION,
        fixed_dt: dt,
        sample_fps,
        duration_sec,
        frames,
        contact_events: world.contact_events,
    })
}

fn build_shared_shape(id: &str, shape: &PhysicsShapeSpec) -> Result<SharedShape, String> {
    match shape {
        PhysicsShapeSpec::Sphere { radius_m } => Ok(SharedShape::ball(*radius_m)),
        PhysicsShapeSpec::Box { half_extents_m } => {
            Ok(SharedShape::cuboid(half_extents_m[0], half_extents_m[1], half_extents_m[2]))
        }
        PhysicsShapeSpec::Capsule {
            half_height_m,
            radius_m,
        } => Ok(SharedShape::capsule_y(*half_height_m, *radius_m)),
        PhysicsShapeSpec::Plane { normal } => {
            let n = Vector::new(normal[0], normal[1], normal[2]).normalize();
            Ok(SharedShape::halfspace(n))
        }
        PhysicsShapeSpec::ConvexHull { points } => {
            let pts: Vec<Vector> = points.iter().map(|p| Vector::new(p[0], p[1], p[2])).collect();
            SharedShape::convex_hull(&pts).ok_or_else(|| {
                format!("[PERIKSA] Degenerate convexHull points on body '{}'", id)
            })
        }
        PhysicsShapeSpec::TriMesh { vertices, indices } => {
            let pts: Vec<Vector> = vertices.iter().map(|p| Vector::new(p[0], p[1], p[2])).collect();
            SharedShape::trimesh(pts, indices.clone()).map_err(|e| {
                format!("[PERIKSA] Invalid triMesh on body '{}': {}", id, e)
            })
        }
        PhysicsShapeSpec::MeshRef { source } => {
            Err(format!(
                "[PERIKSA] Unresolved meshRef '{}' on body '{}'; resolve against scene props/assets before simulating",
                source, id
            ))
        }
        PhysicsShapeSpec::Compound { parts } => {
            let mut shapes = Vec::with_capacity(parts.len());
            for part in parts {
                let q = glam::Quat::from_xyzw(
                    part.rotation_xyzw[0],
                    part.rotation_xyzw[1],
                    part.rotation_xyzw[2],
                    part.rotation_xyzw[3],
                );
                let q = if q.length_squared() > 1e-8 {
                    q.normalize()
                } else {
                    glam::Quat::IDENTITY
                };
                let iso = Pose::from_parts(
                    Vector::new(part.position[0], part.position[1], part.position[2]),
                    Rotation::from_xyzw(q.x, q.y, q.z, q.w),
                );
                let sub = build_shared_shape(id, &part.shape)?;
                shapes.push((iso, sub));
            }
            Ok(SharedShape::compound(shapes))
        }
    }
}

/// Converts active rigid bodies and their pose snapshot into shared `SimColliderProxy` entries
/// so cloth and soft-body solvers can collide deterministically against Rapier bodies.
pub fn extract_sim_colliders(
    scene: &PhysicsSceneSpec,
    frame: &PhysicsStepFrame,
) -> Vec<crate::sim_core::SimColliderProxy> {
    let mut out = Vec::new();
    for body in &scene.bodies {
        if body.is_sensor {
            continue;
        }
        let pose = frame.bodies.get(&body.id);
        let pos = pose
            .map(|p| glam::Vec3::from_array(p.position))
            .unwrap_or_else(|| glam::Vec3::from_array(body.position));
        let rot = pose
            .map(|p| {
                glam::Quat::from_xyzw(
                    p.rotation_xyzw[0],
                    p.rotation_xyzw[1],
                    p.rotation_xyzw[2],
                    p.rotation_xyzw[3],
                )
            })
            .unwrap_or_else(|| {
                glam::Quat::from_xyzw(
                    body.rotation_xyzw[0],
                    body.rotation_xyzw[1],
                    body.rotation_xyzw[2],
                    body.rotation_xyzw[3],
                )
            });
        let rot = if rot.length_squared() > 1e-8 {
            rot.normalize()
        } else {
            glam::Quat::IDENTITY
        };
        push_shape_proxies(&body.id, &body.shape, pos, rot, body.friction, body.restitution, &mut out);
    }
    out
}

fn push_shape_proxies(
    id: &str,
    shape: &PhysicsShapeSpec,
    pos: glam::Vec3,
    rot: glam::Quat,
    friction: f32,
    restitution: f32,
    out: &mut Vec<crate::sim_core::SimColliderProxy>,
) {
    use crate::sim_core::{SimColliderKind, SimColliderProxy};
    match shape {
        PhysicsShapeSpec::Sphere { radius_m } => out.push(SimColliderProxy {
            id: id.to_string(),
            kind: SimColliderKind::Sphere {
                center: pos.to_array(),
                radius: *radius_m,
            },
            friction,
            restitution,
        }),
        PhysicsShapeSpec::Box { half_extents_m } => out.push(SimColliderProxy {
            id: id.to_string(),
            kind: SimColliderKind::Box {
                center: pos.to_array(),
                rotation_xyzw: [rot.x, rot.y, rot.z, rot.w],
                half_extents: *half_extents_m,
            },
            friction,
            restitution,
        }),
        PhysicsShapeSpec::Capsule {
            half_height_m,
            radius_m,
        } => {
            let axis = rot * glam::Vec3::Y * *half_height_m;
            out.push(SimColliderProxy {
                id: id.to_string(),
                kind: SimColliderKind::Capsule {
                    a: (pos - axis).to_array(),
                    b: (pos + axis).to_array(),
                    radius: *radius_m,
                },
                friction,
                restitution,
            });
        }
        PhysicsShapeSpec::Plane { normal } => {
            let n = (rot * glam::Vec3::from_array(*normal)).normalize_or_zero();
            out.push(SimColliderProxy {
                id: id.to_string(),
                kind: SimColliderKind::Plane {
                    point: pos.to_array(),
                    normal: n.to_array(),
                },
                friction,
                restitution,
            });
        }
        PhysicsShapeSpec::Compound { parts } => {
            for (idx, part) in parts.iter().enumerate() {
                let pq = glam::Quat::from_xyzw(
                    part.rotation_xyzw[0],
                    part.rotation_xyzw[1],
                    part.rotation_xyzw[2],
                    part.rotation_xyzw[3],
                );
                let pq = if pq.length_squared() > 1e-8 {
                    pq.normalize()
                } else {
                    glam::Quat::IDENTITY
                };
                let world_pos = pos + rot * glam::Vec3::from_array(part.position);
                let world_rot = (rot * pq).normalize();
                push_shape_proxies(
                    &format!("{}:{}", id, idx),
                    &part.shape,
                    world_pos,
                    world_rot,
                    friction,
                    restitution,
                    out,
                );
            }
        }
        PhysicsShapeSpec::ConvexHull { .. }
        | PhysicsShapeSpec::TriMesh { .. }
        | PhysicsShapeSpec::MeshRef { .. } => {}
    }
}

/// Convenience single-body wrapper mirroring `BLENDER-PARITY-ROADMAP.md` §10.2 ergonomics.
pub struct RigidBody {
    spec: PhysicsBodySpec,
    world: Option<PhysicsWorld>,
}

impl RigidBody {
    pub fn new_sphere(mass_kg: f32, radius_m: f32) -> Result<Self, String> {
        let spec = PhysicsBodySpec::sphere("body", mass_kg, radius_m);
        let scene = PhysicsSceneSpec {
            bodies: vec![spec.clone()],
            ..Default::default()
        };
        validate_physics_scene(&scene)?;
        Ok(Self { spec, world: None })
    }

    pub fn set_position(&mut self, position: [f32; 3]) {
        self.spec.position = position;
        self.world = None;
    }

    pub fn set_velocity(&mut self, vel: [f32; 3]) {
        self.spec.linear_velocity = vel;
        self.world = None;
    }

    pub fn set_restitution(&mut self, restitution: f32) {
        self.spec.restitution = restitution;
        self.world = None;
    }

    pub fn step(&mut self, dt_sec: f32) -> Result<(), String> {
        if self.world.is_none() {
            let scene = PhysicsSceneSpec {
                fixed_dt: dt_sec,
                bodies: vec![self.spec.clone()],
                ..Default::default()
            };
            self.world = Some(PhysicsWorld::from_scene(&scene)?);
        }
        if let Some(w) = &mut self.world {
            w.step(dt_sec);
            if let Some(pose) = w.body_pose(&self.spec.id) {
                self.spec.position = pose.position;
                self.spec.rotation_xyzw = pose.rotation_xyzw;
                self.spec.linear_velocity = pose.linear_velocity;
                self.spec.angular_velocity = pose.angular_velocity;
            }
        }
        Ok(())
    }

    pub fn position(&self) -> [f32; 3] {
        self.spec.position
    }
}
