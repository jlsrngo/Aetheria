//! Shared Physics Contact Contract & XPBD Cloth Grid (`physics.rs`).
//!
//! All rigid-body, collision, joint-constraint, character-controller, and ragdoll solving is
//! strictly owned by `crate::core::jolt_physics::JoltPhysicsSystem` (single authoritative physics
//! backend — Target Architecture Rule 5). This module holds the contact event contract and
//! the XPBD-backed [`ClothSim`] grid wrapper.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Recorded collision contact event exported into [`crate::core::world::WorldSnapshot`].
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
    pub xpbd: crate::core::xpbd_softbody::XpbdSoftBody,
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
                row.push(geometry::core::math::Vec3::new(
                    p.x as f64, p.y as f64, p.z as f64,
                ));
            }
            grid.push(row);
        }
        let poly = geometry::core::surfaces::make_open_sheet(&grid, false, 1)
            .expect("ClothSim::new_grid open_sheet");
        // Pin top-left and top-right corners by default
        pinned[0] = true;
        pinned[nx - 1] = true;
        let pin_indices = vec![0, nx - 1];
        let xpbd = crate::core::xpbd_softbody::XpbdSoftBody::from_forma_mesh(
            &poly,
            &pin_indices,
            crate::core::xpbd_softbody::XpbdSoftBodyConfig::default(),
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
