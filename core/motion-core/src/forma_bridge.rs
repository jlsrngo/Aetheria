//! Clean Forma Core <-> Aetheria Motion Integration Bridge (`forma_bridge.rs`).
//!
//! Preserves strict separation of responsibilities:
//! - Forma Core constructs & validates 3D geometry (`PolyMesh`).
//! - Aetheria Motion converts a Forma `PolyMesh` into physical colliders (`TriangleMesh` / `Box`)
//!   and mass-calibrated `RigidBodyState` entities inside `SimulationWorld`.

use crate::physics::{ColliderShape, RigidBodyState};
use forma_core::PolyMesh;
use glam::{Quat, Vec3};

/// Builds a `ColliderShape::TriangleMesh` + tight AABB directly from a Forma `PolyMesh`.
pub fn collider_from_forma_mesh(mesh: &PolyMesh) -> Result<ColliderShape, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("collider_from_forma_mesh: empty Forma PolyMesh".into());
    }
    let mut tris = Vec::with_capacity(mesh.faces.len() * 2);
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for fi in 0..mesh.faces.len() {
        for [i0, i1, i2] in mesh.triangulate_face(fi) {
            let p0 = mesh.verts[i0];
            let p1 = mesh.verts[i1];
            let p2 = mesh.verts[i2];
            let v0 = Vec3::new(p0.x as f32, p0.y as f32, p0.z as f32);
            let v1 = Vec3::new(p1.x as f32, p1.y as f32, p1.z as f32);
            let v2 = Vec3::new(p2.x as f32, p2.y as f32, p2.z as f32);
            mn = mn.min(v0).min(v1).min(v2);
            mx = mx.max(v0).max(v1).max(v2);
            tris.push([v0, v1, v2]);
        }
    }
    Ok(ColliderShape::TriangleMesh {
        tris,
        aabb_min: mn,
        aabb_max: mx,
    })
}

/// Converts a Forma `PolyMesh` into a live `RigidBodyState` (static collider or dynamic rigid body),
/// deriving physical mass from `density * mesh_volume` and inertia from its bounding dimensions.
pub fn rigid_body_from_forma_mesh(
    id: impl Into<String>,
    mesh: &PolyMesh,
    density: f32,
    initial_pos: Vec3,
    is_static: bool,
) -> Result<RigidBodyState, String> {
    let collider = collider_from_forma_mesh(mesh)?;
    let inv = forma_core::MeshInvariants::compute(mesh);
    let vol = (inv.volume as f32).max(1e-5);
    let mass = if is_static { 0.0 } else { (density.max(1e-3) * vol).max(0.05) };
    let bb = mesh.aabb();
    let sz = bb.size();
    let sx = (sz.x as f32).max(0.02);
    let sy = (sz.y as f32).max(0.02);
    let sz_f = (sz.z as f32).max(0.02);
    let inv_inertia = if is_static {
        Vec3::ZERO
    } else {
        let ix = (mass / 12.0) * (sy * sy + sz_f * sz_f);
        let iy = (mass / 12.0) * (sx * sx + sz_f * sz_f);
        let iz = (mass / 12.0) * (sx * sx + sy * sy);
        Vec3::new(1.0 / ix.max(1e-6), 1.0 / iy.max(1e-6), 1.0 / iz.max(1e-6))
    };
    Ok(RigidBodyState {
        id: id.into(),
        pos: initial_pos,
        rot: Quat::IDENTITY,
        linear_vel: Vec3::ZERO,
        angular_vel: Vec3::ZERO,
        force: Vec3::ZERO,
        torque: Vec3::ZERO,
        mass,
        inv_mass: if is_static { 0.0 } else { 1.0 / mass },
        inv_inertia,
        restitution: 0.35,
        friction: 0.55,
        linear_damping: 0.01,
        angular_damping: 0.03,
        is_static,
        collider,
    })
}
