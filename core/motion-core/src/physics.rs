//! Shared Physics Data Contracts & XPBD Cloth Grid (`physics.rs`).
//!
//! All rigid-body, collision, joint-constraint, character-controller, and ragdoll solving is
//! strictly owned by `crate::jolt_physics::JoltPhysicsSystem` (single authoritative physics
//! backend — Target Architecture Rule 5). This module holds portable collider/contact data
//! types and the XPBD-backed [`ClothSim`] grid wrapper.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Collision geometry primitives constructed from analytical shapes or Forma `PolyMesh`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ColliderShape {
    Sphere {
        radius: f32,
    },
    Box {
        half_extents: Vec3,
    },
    Plane {
        normal: Vec3,
        offset: f32,
    },
    TriangleMesh {
        tris: Vec<[Vec3; 3]>,
        aabb_min: Vec3,
        aabb_max: Vec3,
    },
}

/// Portable rigid-body physical descriptor (e.g. produced by `forma_bridge::rigid_body_from_forma_mesh`
/// and registered directly into `JoltPhysicsSystem::add_rigid_body_state`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigidBodyState {
    pub id: String,
    pub pos: Vec3,
    pub rot: Quat,
    pub linear_vel: Vec3,
    pub angular_vel: Vec3,
    pub force: Vec3,
    pub torque: Vec3,
    pub mass: f32,
    pub inv_mass: f32,
    pub inv_inertia: Vec3,
    pub restitution: f32,
    pub friction: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub is_static: bool,
    pub collider: ColliderShape,
}

impl RigidBodyState {
    pub fn dynamic_sphere(id: impl Into<String>, pos: Vec3, radius: f32, mass: f32) -> Self {
        let m = mass.max(1e-4);
        let r = radius.max(1e-4);
        let inertia = 0.4 * m * r * r;
        Self {
            id: id.into(),
            pos,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: m,
            inv_mass: 1.0 / m,
            inv_inertia: Vec3::splat(1.0 / inertia.max(1e-6)),
            restitution: 0.45,
            friction: 0.45,
            linear_damping: 0.01,
            angular_damping: 0.02,
            is_static: false,
            collider: ColliderShape::Sphere { radius: r },
        }
    }

    pub fn dynamic_box(id: impl Into<String>, pos: Vec3, half_extents: Vec3, mass: f32) -> Self {
        let m = mass.max(1e-4);
        let he = half_extents.max(Vec3::splat(1e-4));
        let sx = he.x * 2.0;
        let sy = he.y * 2.0;
        let sz = he.z * 2.0;
        let ix = (m / 12.0) * (sy * sy + sz * sz);
        let iy = (m / 12.0) * (sx * sx + sz * sz);
        let iz = (m / 12.0) * (sx * sx + sy * sy);
        Self {
            id: id.into(),
            pos,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: m,
            inv_mass: 1.0 / m,
            inv_inertia: Vec3::new(1.0 / ix.max(1e-6), 1.0 / iy.max(1e-6), 1.0 / iz.max(1e-6)),
            restitution: 0.35,
            friction: 0.5,
            linear_damping: 0.01,
            angular_damping: 0.03,
            is_static: false,
            collider: ColliderShape::Box { half_extents: he },
        }
    }

    pub fn static_plane(id: impl Into<String>, normal: Vec3, offset: f32) -> Self {
        Self {
            id: id.into(),
            pos: normal.normalize_or_zero() * offset,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: 0.0,
            inv_mass: 0.0,
            inv_inertia: Vec3::ZERO,
            restitution: 0.35,
            friction: 0.6,
            linear_damping: 0.0,
            angular_damping: 0.0,
            is_static: true,
            collider: ColliderShape::Plane {
                normal: normal.normalize_or_zero(),
                offset,
            },
        }
    }
}

/// Recorded collision contact event exported into [`crate::world::WorldSnapshot`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactEvent {
    pub body_a: String,
    pub body_b: String,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
}

// ============================================================================
// XPBD-BACKED CLOTH / SOFT-BODY GRID
// ============================================================================

/// XPBD-backed Cloth simulation (wrapping `xpbd_softbody::XpbdSoftBody` with compliance edges,
/// Bridson dihedral bend, Kim LRA tethers, and ground friction while preserving the grid API).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClothSim {
    pub nx: usize,
    pub ny: usize,
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub pinned: Vec<bool>,
    pub ground_y: f32,
    pub xpbd: crate::xpbd_softbody::XpbdSoftBody,
}

impl ClothSim {
    pub fn new_grid(origin: Vec3, nx: usize, ny: usize, spacing: f32) -> Self {
        let nx = nx.max(2);
        let ny = ny.max(2);
        let mut positions = Vec::with_capacity(nx * ny);
        let mut pinned = vec![false; nx * ny];
        let mut grid = Vec::with_capacity(ny);
        for iy in 0..ny {
            let mut row = Vec::with_capacity(nx);
            for ix in 0..nx {
                let p = origin + Vec3::new(ix as f32 * spacing, 0.0, iy as f32 * spacing);
                positions.push(p);
                row.push(forma_core::math::Vec3::new(
                    p.x as f64, p.y as f64, p.z as f64,
                ));
            }
            grid.push(row);
        }
        let poly = forma_core::enhanced::surfaces::make_open_sheet(&grid, false, 1)
            .expect("ClothSim::new_grid open_sheet");
        // Pin top-left and top-right corners by default
        pinned[0] = true;
        pinned[nx - 1] = true;
        let pin_indices = vec![0, nx - 1];
        let xpbd = crate::xpbd_softbody::XpbdSoftBody::from_forma_mesh(
            &poly,
            &pin_indices,
            crate::xpbd_softbody::XpbdSoftBodyConfig::default(),
        );

        Self {
            nx,
            ny,
            prev_positions: positions.clone(),
            positions,
            pinned,
            ground_y: 0.0,
            xpbd,
        }
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, iterations: u32) {
        self.xpbd.config.gravity = gravity.to_array();
        self.xpbd.config.ground_y = self.ground_y;
        self.xpbd.config.substeps = (iterations as usize).clamp(1, 16);
        for (i, &p) in self.pinned.iter().enumerate() {
            if i < self.xpbd.inv_mass.len() {
                self.xpbd.inv_mass[i] = if p { 0.0 } else { 1.0 };
                if p && i < self.positions.len() {
                    let pos = self.positions[i].to_array();
                    self.xpbd.positions[i] = pos;
                    self.xpbd.prev_positions[i] = pos;
                }
            }
        }
        self.xpbd.step(dt, &[]);
        for (i, pos) in self.xpbd.positions.iter().enumerate() {
            if i < self.positions.len() {
                self.prev_positions[i] = self.positions[i];
                self.positions[i] = Vec3::from_array(*pos);
            }
        }
    }
}
