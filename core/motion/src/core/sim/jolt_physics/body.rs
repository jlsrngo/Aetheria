//! Body creation settings and live rigid-body state.
use super::shape::JoltShape;
use super::types::{BroadPhaseLayer, JoltBodyId, MotionType};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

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
    /// Optional exact polyhedral inverse inertia diagonal (e.g. Blow & Binstock from Forma mesh).
    #[serde(default)]
    pub local_inv_inertia_override: Option<Vec3>,
    /// K-SIM8 Start Deactivated (sleeping at spawn).
    #[serde(default)]
    pub start_deactivated: bool,
    /// K-SIM8 collision collections bitmask (0 = collide with all; 20 bits used).
    #[serde(default)]
    pub collision_collections: u32,
    /// K-SIM8 sleeping velocity thresholds.
    #[serde(default = "default_sleep_threshold")]
    pub sleep_linear_threshold: f32,
    #[serde(default = "default_sleep_threshold")]
    pub sleep_angular_threshold: f32,
    /// Continuous collision detection for fast-moving dynamic bodies (defaults to true).
    #[serde(default = "default_ccd_enabled")]
    pub ccd_enabled: bool,
}

fn default_sleep_threshold() -> f32 {
    0.05
}

fn default_ccd_enabled() -> bool {
    true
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
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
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
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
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
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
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
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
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
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
        }
    }

    /// K-SIM8 generic dynamic body from any shape (cylinder/cone/hull/compound).
    pub fn dynamic_shape(
        label: impl Into<String>,
        shape: JoltShape,
        position: Vec3,
        mass: f32,
    ) -> Self {
        Self {
            label: label.into(),
            shape,
            position,
            rotation: Quat::IDENTITY,
            motion_type: MotionType::Dynamic,
            layer: BroadPhaseLayer::Moving,
            mass: mass.max(1e-3),
            friction: 0.55,
            restitution: 0.1,
            linear_damping: 0.05,
            angular_damping: 0.08,
            gravity_factor: 1.0,
            local_inv_inertia_override: None,
            start_deactivated: false,
            collision_collections: 0,
            sleep_linear_threshold: default_sleep_threshold(),
            sleep_angular_threshold: default_sleep_threshold(),
            ccd_enabled: true,
        }
    }

    pub fn dynamic_cylinder(label: impl Into<String>, position: Vec3, half_height: f32, radius: f32, mass: f32) -> Self {
        Self::dynamic_shape(label, JoltShape::Cylinder { half_height, radius }, position, mass)
    }

    pub fn dynamic_cone(label: impl Into<String>, position: Vec3, half_height: f32, radius: f32, mass: f32) -> Self {
        Self::dynamic_shape(label, JoltShape::Cone { half_height, radius }, position, mass)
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
    /// K-SIM8 sleeping state (skipped by integration while true).
    #[serde(default)]
    pub sleeping: bool,
    #[serde(default)]
    pub sleep_time: f32,
    /// K-SIM8 collision collections bitmask (0 = collide with all).
    #[serde(default)]
    pub collision_collections: u32,
    #[serde(default = "default_sleep_threshold")]
    pub sleep_linear_threshold: f32,
    #[serde(default = "default_sleep_threshold")]
    pub sleep_angular_threshold: f32,
    #[serde(default = "default_ccd_enabled")]
    pub ccd_enabled: bool,
}

/// K-SIM8 Calculate Mass: mesh signed volume × material density preset.
pub fn mass_from_mesh(mesh: &geometry::core::PolyMesh, density_kg_m3: f32) -> f32 {
    let mut vol = 0.0f64;
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            let pa = mesh.verts[a];
            let pb = mesh.verts[b];
            let pc = mesh.verts[c];
            vol += pa.dot(pb.cross(pc)) / 6.0;
        }
    }
    ((vol.abs() as f32) * density_kg_m3.max(0.0)).max(1e-4)
}
