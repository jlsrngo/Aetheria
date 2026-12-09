//! BoneDry Internal Library Bridge behind `rig-core` (`bonedry_bridge.rs`).
//!
//! Connects vendored internal pure-Rust libraries `core/bonedry-{core,bind,solve,lint}`
//! (`MIT License`, Copyright (c) 2026 wrong-nebula, commit `a2cc208`) directly behind
//! `rig-core` while preserving `rig-core` + `rig-lang` as Aetheria's sole rigging API & DSL:
//! - Lossless `geometry::core::PolyMesh -> crate::bonedry_core::TriMesh` conversion
//! - Blow & Binstock (2004) exact single-pass O(F) polyhedral mass, CoM & 3×3 inertia tensor
//! - Aristidou & Lasenby cone-limited FABRIK chain solver (`solve_cone_limited_fabrik_chain`)
//! - Closed-form analytic 2-bone IK (`solve_two_bone_analytic_ik`)

use crate::bonedry_bind::compute_polyhedral_inertia;
use crate::bonedry_core::{Clip, LinkTrack, MassProperties, Quat as BQuat, TriMesh, Vec3 as BVec3};
use crate::bonedry_lint::hygiene::check_track_hygiene;
use crate::bonedry_solve::{solve_fabrik_chain, solve_two_bone_ik, FabrikConfig, TwoBoneResult};
use crate::core::rig_scene::RigSystem;
use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Deterministic hygiene report produced by `bonedry-lint` over a `RigSystem` + optional sampled bone poses.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigHygieneReport {
    pub passed: bool,
    pub bone_count: usize,
    pub binding_count: usize,
    pub non_unit_weight_vertices: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub issues: Vec<String>,
}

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
/// for any watertight `geometry::core::PolyMesh`.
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

/// Audits a [`RigSystem`] (hierarchy finiteness, evaluated bone poses, normalized skin weights,
/// and track hygiene via `crate::bonedry_lint::hygiene::check_track_hygiene`).
pub fn lint_rig_with_bonedry(rig: &RigSystem) -> RigHygieneReport {
    let mut issues = Vec::new();
    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let bone_count = rig.skeleton.bones.len();
    let binding_count = rig.bindings.len();

    let poses = match rig.evaluate() {
        Ok(p) => p,
        Err(e) => {
            return RigHygieneReport {
                passed: false,
                bone_count,
                binding_count,
                non_unit_weight_vertices: 0,
                error_count: 1,
                warning_count: 0,
                issues: vec![format!("RIG_EVAL_ERROR: {e}")],
            };
        }
    };

    // Build a 2-keyframe synthetic rest->current Clip and run bonedry-lint track hygiene checks.
    let mut link_tracks = Vec::with_capacity(rig.skeleton.bones.len());
    for (idx, (name, bone)) in rig.skeleton.bones.iter().enumerate() {
        let wp = poses.get(name);
        let p0 = to_bvec3(bone.head);
        let p1 = wp.map(|w| to_bvec3(w.world_head)).unwrap_or(p0);
        let q0 = BQuat::IDENTITY;
        let rq = wp.map(|w| w.world_rot).unwrap_or(bone.local_rot);
        let q1 = BQuat::from_xyzw(rq.x as f64, rq.y as f64, rq.z as f64, rq.w as f64);
        let s = BVec3::new(1.0, 1.0, 1.0);
        link_tracks.push(LinkTrack {
            link_id: crate::bonedry_core::LinkId(idx),
            link_name: name.clone(),
            positions: vec![p0, p1],
            rotations: vec![q0, q1],
            scales: vec![s, s],
        });
    }
    let mut clip = Clip::new("rig_hygiene_probe", 1.0 / 30.0, 30.0, false);
    clip.times = vec![0.0, 1.0 / 30.0];
    clip.link_tracks = link_tracks;
    let lint_rep = check_track_hygiene(&clip);
    for iss in &lint_rep.issues {
        match iss.severity {
            crate::bonedry_core::LintSeverity::Error => error_count += 1,
            crate::bonedry_core::LintSeverity::Warning => warning_count += 1,
        }
        issues.push(format!("{}: {}", iss.code, iss.message));
    }

    // Verify normalized skin binding weights across all bound parts
    let mut non_unit_weight_vertices = 0usize;
    for (part, binding) in &rig.bindings {
        let mut reported_part = false;
        for (vi, vw) in binding.vertex_weights.iter().enumerate() {
            let sum: f32 = vw.weights.iter().copied().sum();
            if !sum.is_finite() || (sum - 1.0).abs() > 1e-2 {
                non_unit_weight_vertices += 1;
                if !reported_part {
                    error_count += 1;
                    issues.push(format!(
                        "UNNORMALIZED_SKIN_WEIGHT: part '{part}' vert {vi} weight sum={sum:.4}"
                    ));
                    reported_part = true;
                }
            }
        }
    }

    RigHygieneReport {
        passed: error_count == 0,
        bone_count,
        binding_count,
        non_unit_weight_vertices,
        error_count,
        warning_count,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_box;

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
