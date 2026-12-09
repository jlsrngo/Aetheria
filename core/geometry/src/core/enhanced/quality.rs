//! Unified deterministic geometry quality & assembly contact evaluation (`enhanced::quality`).
//!
//! Combines `MeshInvariants`, BVH self-intersection checking, degenerate triangle & aspect-ratio
//! analysis, dihedral surface continuity metrics, and inter-part contact verification into one
//! pure-CPU, WASM-safe report used by Aetheria's Universal Construction Engine.

use crate::boolean::{check_self_intersections, OverlapCheck, SELF_INTERSECTION_BUDGET};
use crate::enhanced::mesh_deterministic_hash;
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::spatial::clearance;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Comprehensive geometric & topological quality report for a single `PolyMesh`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryQualityReport {
    pub invariants: MeshInvariants,
    pub degenerate_triangles: usize,
    pub non_finite_vertices: usize,
    pub self_intersection_status: String,
    pub max_dihedral_deg: f64,
    pub mean_dihedral_deg: f64,
    pub sharp_edge_ratio: f64,
    pub max_aspect_ratio: f64,
    pub deterministic_hash: String,
    pub passed: bool,
    pub issues: Vec<String>,
}

/// Spatial contact verification between two named parts in an assembly.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssemblyContactCheck {
    pub part_a: String,
    pub part_b: String,
    pub min_distance: f64,
    pub intersecting: bool,
    pub max_allowed_gap: f64,
    pub passed: bool,
}

/// Evaluate complete topological, surface, and geometric quality metrics for `mesh`.
pub fn evaluate_geometry_quality(mesh: &PolyMesh) -> GeometryQualityReport {
    evaluate_geometry_quality_with_budget(mesh, SELF_INTERSECTION_BUDGET.min(2_000_000))
}

/// Same as [`evaluate_geometry_quality`] with a configurable self-intersection work budget.
pub fn evaluate_geometry_quality_with_budget(
    mesh: &PolyMesh,
    self_intersection_budget: u64,
) -> GeometryQualityReport {
    let invariants = MeshInvariants::compute(mesh);
    let non_finite_vertices = invariants.nan_verts;

    let mut degenerate_triangles = 0usize;
    let mut max_aspect_ratio = 1.0f64;

    // Collect triangle normals and undirected edge -> adjacent face normals for dihedral statistics.
    let mut edge_normals: BTreeMap<(usize, usize), Vec<Vec3>> = BTreeMap::new();

    for fi in 0..mesh.faces.len() {
        let tris = mesh.triangulate_face(fi);
        let mut face_norm = Vec3::ZERO;
        for [ia, ib, ic] in &tris {
            let a = mesh.verts[*ia];
            let b = mesh.verts[*ib];
            let c = mesh.verts[*ic];
            let ab = b - a;
            let ac = c - a;
            let bc = c - b;
            let cross = ab.cross(ac);
            let area2 = cross.len();
            if !area2.is_finite() || area2 < 1e-10 {
                degenerate_triangles += 1;
            } else {
                face_norm += cross;
                let la = ab.len();
                let lb = ac.len();
                let lc = bc.len();
                let max_e = la.max(lb).max(lc);
                let min_h = area2 / max_e.max(1e-12);
                let ar = max_e / min_h.max(1e-12);
                if ar.is_finite() && ar > max_aspect_ratio {
                    max_aspect_ratio = ar;
                }
            }
        }
        let fn_len = face_norm.len();
        if fn_len > 1e-12 {
            let unit_n = face_norm * (1.0 / fn_len);
            let fv = &mesh.faces[fi].verts;
            let m = fv.len();
            for k in 0..m {
                let u = fv[k];
                let v = fv[(k + 1) % m];
                let key = if u < v { (u, v) } else { (v, u) };
                edge_normals.entry(key).or_default().push(unit_n);
            }
        }
    }

    let mut max_dihedral_deg = 0.0f64;
    let mut dihedral_sum = 0.0f64;
    let mut dihedral_count = 0usize;
    let mut sharp_edges = 0usize;
    for normals in edge_normals.values() {
        if normals.len() == 2 {
            let dot = normals[0].dot(normals[1]).clamp(-1.0, 1.0);
            let deg = dot.acos().to_degrees();
            if deg > max_dihedral_deg {
                max_dihedral_deg = deg;
            }
            dihedral_sum += deg;
            dihedral_count += 1;
            if deg > 60.0 {
                sharp_edges += 1;
            }
        }
    }
    let mean_dihedral_deg = if dihedral_count > 0 {
        dihedral_sum / (dihedral_count as f64)
    } else {
        0.0
    };
    let sharp_edge_ratio = if dihedral_count > 0 {
        (sharp_edges as f64) / (dihedral_count as f64)
    } else {
        0.0
    };

    let overlap = if mesh.faces.is_empty() || non_finite_vertices > 0 {
        OverlapCheck::Unverified
    } else {
        check_self_intersections(mesh, self_intersection_budget)
    };
    let self_intersection_status = match overlap {
        OverlapCheck::Clear => "clear",
        OverlapCheck::Overlap => "overlap",
        OverlapCheck::Unverified => "unverified",
    }
    .to_string();

    let mut issues = Vec::new();
    if non_finite_vertices > 0 {
        issues.push(format!("{non_finite_vertices} non-finite vertices"));
    }
    if !invariants.watertight {
        issues.push(format!(
            "mesh not watertight ({} boundary edges)",
            invariants.boundary_edges
        ));
    }
    if invariants.non_manifold_edges > 0 {
        issues.push(format!(
            "{} non-manifold edges",
            invariants.non_manifold_edges
        ));
    }
    if !invariants.consistent_winding {
        issues.push("inconsistent face winding".into());
    }
    if degenerate_triangles > 0 {
        issues.push(format!("{degenerate_triangles} degenerate triangles"));
    }
    if overlap == OverlapCheck::Overlap {
        issues.push("geometric self-intersection detected".into());
    }
    if invariants.volume <= 1e-12 {
        issues.push("zero or negative enclosed volume".into());
    }

    let passed = issues.is_empty();
    let deterministic_hash = format!("{:016x}", mesh_deterministic_hash(mesh));

    GeometryQualityReport {
        invariants,
        degenerate_triangles,
        non_finite_vertices,
        self_intersection_status,
        max_dihedral_deg,
        mean_dihedral_deg,
        sharp_edge_ratio,
        max_aspect_ratio,
        deterministic_hash,
        passed,
        issues,
    }
}

/// Verify spatial contact / clearance constraints across required component pairs.
pub fn evaluate_assembly_contacts(
    parts: &BTreeMap<String, PolyMesh>,
    required_pairs: &[(&str, &str)],
    max_gap: f64,
) -> Vec<AssemblyContactCheck> {
    let mut out = Vec::with_capacity(required_pairs.len());
    for &(a_name, b_name) in required_pairs {
        match (parts.get(a_name), parts.get(b_name)) {
            (Some(ma), Some(mb)) => {
                let rep = clearance(ma, mb);
                let dist = if rep.intersecting { 0.0 } else { rep.min_distance };
                out.push(AssemblyContactCheck {
                    part_a: a_name.to_string(),
                    part_b: b_name.to_string(),
                    min_distance: dist,
                    intersecting: rep.intersecting,
                    max_allowed_gap: max_gap,
                    passed: dist <= max_gap,
                });
            }
            _ => {
                out.push(AssemblyContactCheck {
                    part_a: a_name.to_string(),
                    part_b: b_name.to_string(),
                    min_distance: f64::INFINITY,
                    intersecting: false,
                    max_allowed_gap: max_gap,
                    passed: false,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{make_box, make_sphere};

    #[test]
    fn clean_box_and_sphere_pass_quality_gate() {
        let bx = make_box(1.0, 2.0, 0.5, 1);
        let q_box = evaluate_geometry_quality(&bx);
        assert!(q_box.passed, "expected box pass: {:?}", q_box.issues);
        assert_eq!(q_box.self_intersection_status, "clear");
        assert!((q_box.max_dihedral_deg - 90.0).abs() < 1e-3);

        let sp = make_sphere(0.5, 16, 12, 2);
        let q_sp = evaluate_geometry_quality(&sp);
        assert!(q_sp.passed, "expected sphere pass: {:?}", q_sp.issues);
        assert!(q_sp.mean_dihedral_deg < 30.0);
        assert_eq!(q_sp.sharp_edge_ratio, 0.0);
    }

    #[test]
    fn assembly_contact_check_detects_touching_vs_floating_parts() {
        let mut a = make_box(1.0, 1.0, 1.0, 1);
        a.translate(Vec3::new(0.0, 0.0, 0.5));
        let mut b_touch = make_box(0.5, 0.5, 0.5, 2);
        b_touch.translate(Vec3::new(0.0, 0.0, 1.25));
        let mut c_float = make_box(0.5, 0.5, 0.5, 3);
        c_float.translate(Vec3::new(0.0, 0.0, 2.5));

        let mut parts = BTreeMap::new();
        parts.insert("base".into(), a);
        parts.insert("top".into(), b_touch);
        parts.insert("floating".into(), c_float);

        let checks = evaluate_assembly_contacts(&parts, &[("base", "top"), ("base", "floating")], 0.01);
        assert!(checks[0].passed, "base-top should touch: {:?}", checks[0]);
        assert!(!checks[1].passed, "base-floating should fail: {:?}", checks[1]);
    }
}
