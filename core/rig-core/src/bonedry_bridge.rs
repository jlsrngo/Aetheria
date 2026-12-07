//! BoneDry Internal Library Bridge behind `rig-core` (`bonedry_bridge.rs`).
//!
//! Connects vendored internal pure-Rust libraries `core/bonedry-{core,bind,solve,lint}`
//! (`MIT License`, Copyright (c) 2026 wrong-nebula, commit `2824f3b`) directly behind
//! `rig-core` while preserving `rig-core` + `rig-lang` as Aetheria's sole rigging API & DSL:
//! - Lossless `forma_core::PolyMesh -> bonedry_core::TriMesh` conversion
//! - Blow & Binstock (2004) exact single-pass O(F) polyhedral mass, CoM & 3×3 inertia tensor
//! - Aristidou & Lasenby cone-limited FABRIK chain solver (`solve_cone_limited_fabrik_chain`)
//! - Closed-form analytic 2-bone IK (`solve_two_bone_analytic_ik`)

use bonedry_bind::compute_polyhedral_inertia;
use bonedry_core::{MassProperties, TriMesh, Vec3 as BVec3};
use bonedry_solve::{solve_fabrik_chain, solve_two_bone_ik, FabrikConfig, TwoBoneResult};
use forma_core::PolyMesh;
use glam::Vec3;

#[inline]
fn to_bvec3(v: Vec3) -> BVec3 {
    BVec3::new(v.x as f64, v.y as f64, v.z as f64)
}

#[inline]
fn from_bvec3(v: BVec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

/// Convert a Forma `PolyMesh` into a BoneDry `TriMesh` (preserving exact `f64` coordinates).
pub fn forma_poly_to_bonedry_mesh(mesh: &PolyMesh, name: &str) -> TriMesh {
    let positions: Vec<BVec3> = mesh
        .verts
        .iter()
        .map(|v| BVec3::new(v.x, v.y, v.z))
        .collect();
    let mut indices = Vec::with_capacity(mesh.faces.len() * 2);
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            indices.push([a as u32, b as u32, c as u32]);
        }
    }
    TriMesh::new(name, positions, indices)
}

/// Blow & Binstock (2004) exact single-pass O(F) mass, CoM, 3×3 inertia tensor & principal axes
/// for any watertight `forma_core::PolyMesh`.
pub fn compute_forma_polyhedral_inertia(mesh: &PolyMesh, density: f64) -> MassProperties {
    let tri = forma_poly_to_bonedry_mesh(mesh, "forma_inertia");
    compute_polyhedral_inertia(&tri, density)
}

/// Solve an arbitrary-length IK chain using BoneDry's cone-limited FABRIK solver.
pub fn solve_cone_limited_fabrik_chain(
    positions: &[Vec3],
    target: Vec3,
    max_cone_deg: Option<f64>,
    max_iterations: usize,
) -> (Vec<Vec3>, f64, bool) {
    let bpts: Vec<BVec3> = positions.iter().copied().map(to_bvec3).collect();
    let cone_limits_rad = max_cone_deg.map(|deg| {
        let rad = deg.clamp(1.0, 179.0).to_radians();
        vec![rad; positions.len().saturating_sub(1)]
    });
    let cfg = FabrikConfig {
        max_iterations: max_iterations.clamp(1, 128),
        tolerance_m: 1e-5,
        cone_limits_rad,
    };
    let res = solve_fabrik_chain(&bpts, to_bvec3(target), &cfg);
    (
        res.positions.into_iter().map(from_bvec3).collect(),
        res.final_error_m,
        res.reachable,
    )
}

/// Closed-form Law-of-Cosines analytic 2-bone IK via `bonedry-solve`.
pub fn solve_two_bone_analytic_ik(
    root: Vec3,
    l1: f64,
    l2: f64,
    target: Vec3,
    pole: Vec3,
) -> TwoBoneResult {
    solve_two_bone_ik(to_bvec3(root), l1, l2, to_bvec3(target), to_bvec3(pole))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forma_core::primitives::make_box;

    #[test]
    fn exact_polyhedral_inertia_matches_analytical_box_formula() {
        let (wx, wy, wz) = (2.0f64, 1.0f64, 0.5f64);
        let density = 1000.0f64;
        let bx = make_box(wx, wy, wz, 1);
        let mp = compute_forma_polyhedral_inertia(&bx, density);
        assert!(mp.watertight);
        let expected_mass = density * wx * wy * wz;
        assert!((mp.mass - expected_mass).abs() < 1e-6, "mass={}", mp.mass);
        let expected_ixx = expected_mass * (wy * wy + wz * wz) / 12.0;
        let expected_iyy = expected_mass * (wx * wx + wz * wz) / 12.0;
        let expected_izz = expected_mass * (wx * wx + wy * wy) / 12.0;
        let mut diag = [mp.diag_inertia.x, mp.diag_inertia.y, mp.diag_inertia.z];
        let mut exp = [expected_ixx, expected_iyy, expected_izz];
        diag.sort_by(|a, b| a.total_cmp(b));
        exp.sort_by(|a, b| a.total_cmp(b));
        for k in 0..3 {
            assert!(
                (diag[k] - exp[k]).abs() < 1e-4,
                "I[{k}] got={} exp={}",
                diag[k],
                exp[k]
            );
        }
    }

    #[test]
    fn cone_limited_fabrik_and_two_bone_ik_converge() {
        let chain = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.5, 0.0),
        ];
        let target = Vec3::new(0.6, 1.1, 0.2);
        let (solved, err, reachable) =
            solve_cone_limited_fabrik_chain(&chain, target, Some(75.0), 40);
        assert!(reachable);
        assert!(err < 1e-3, "FABRIK err={err}");
        assert!((solved[3] - target).length() < 1e-3);

        let ik2 = solve_two_bone_analytic_ik(
            Vec3::ZERO,
            0.5,
            0.5,
            Vec3::new(0.6, 0.3, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let end = from_bvec3(ik2.end);
        assert!((end - Vec3::new(0.6, 0.3, 0.0)).length() < 1e-4);
    }
}
