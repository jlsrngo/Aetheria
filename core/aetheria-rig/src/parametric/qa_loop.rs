//! Quality & Refinement Loop (Part 12/19): quantitative geometry lint
//! (bounds, floor grounding, NaN/Inf, index integrity, building door proportions).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::forma_check_invariants;
use crate::parametric::generator::{
    ParametricFamily, ParametricGeneratorSpec, MAX_GENERATED_TRIS, MAX_GENERATED_VERTICES,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaDiagnostic {
    pub severity: QaSeverity,
    pub code: String,
    pub component_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub description: String,
    pub remediation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricQaReport {
    pub ok: bool,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub min_bounds: [f32; 3],
    pub max_bounds: [f32; 3],
    pub findings: Vec<String>,
    #[serde(default)]
    pub diagnostics: Vec<QaDiagnostic>,
}

fn push_diag(
    findings: &mut Vec<String>,
    diagnostics: &mut Vec<QaDiagnostic>,
    severity: QaSeverity,
    code: &str,
    component_id: &str,
    location: Option<String>,
    description: String,
    remediation: &str,
) {
    if severity == QaSeverity::Error {
        findings.push(format!("[PERIKSA] {}: {}", code, description));
    }
    diagnostics.push(QaDiagnostic {
        severity,
        code: code.to_string(),
        component_id: component_id.to_string(),
        location,
        description,
        remediation: remediation.to_string(),
    });
}

pub fn lint_parametric_mesh(
    spec: &ParametricGeneratorSpec,
    mesh: &MeshData,
    floor_y: f32,
    allow_floating: bool,
) -> ParametricQaReport {
    let mut findings = Vec::new();
    let mut diagnostics = Vec::new();
    let v_count = mesh.vertices.len();
    let t_count = mesh.indices.len() / 3;

    if v_count == 0 || t_count == 0 {
        push_diag(
            &mut findings,
            &mut diagnostics,
            QaSeverity::Error,
            "EMPTY_GEOMETRY",
            &spec.id,
            None,
            format!("generator '{}' produced empty mesh ({}v/{}t)", spec.id, v_count, t_count),
            "Ensure generator dimensions and profile/path parameters produce non-empty geometry.",
        );
    }
    if v_count > MAX_GENERATED_VERTICES || t_count > MAX_GENERATED_TRIS {
        push_diag(
            &mut findings,
            &mut diagnostics,
            QaSeverity::Error,
            "BUDGET_EXCEEDED",
            &spec.id,
            None,
            format!("generator '{}' exceeds budget ({}v/{}t)", spec.id, v_count, t_count),
            "Reduce segment counts, repeat_grid counts, or subdivision levels.",
        );
    }

    let mut min_b = [f32::INFINITY; 3];
    let mut max_b = [f32::NEG_INFINITY; 3];
    let mut non_unit_normals = 0usize;
    for (vi, v) in mesh.vertices.iter().enumerate() {
        if !v.pos.iter().all(|x| x.is_finite()) || !v.normal.iter().all(|x| x.is_finite()) {
            push_diag(
                &mut findings,
                &mut diagnostics,
                QaSeverity::Error,
                "NON_FINITE_VERTEX",
                &spec.id,
                Some(format!("vertex:{}", vi)),
                format!("generator '{}' vertex {} has non-finite pos/normal", spec.id, vi),
                "Check for division by zero or NaN/Inf in transform or profile parameters.",
            );
            break;
        }
        let n_len = Vec3::from_array(v.normal).length();
        if n_len < 1e-4 || (n_len - 1.0).abs() > 0.25 {
            non_unit_normals += 1;
        }
        for k in 0..3 {
            min_b[k] = min_b[k].min(v.pos[k]);
            max_b[k] = max_b[k].max(v.pos[k]);
        }
    }
    if v_count > 0 && non_unit_normals > 0 {
        push_diag(
            &mut findings,
            &mut diagnostics,
            QaSeverity::Warning,
            "INVALID_NORMAL",
            &spec.id,
            None,
            format!("generator '{}' has {} vertices with non-unit/zero normals", spec.id, non_unit_normals),
            "Recompute vertex normals after mesh transforms or degenerate caps.",
        );
    }

    let mut oob_reported = false;
    let mut dup_idx_count = 0usize;
    let mut zero_area_count = 0usize;
    for (ti, tri) in mesh.indices.chunks_exact(3).enumerate() {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= v_count || i1 >= v_count || i2 >= v_count {
            if !oob_reported {
                push_diag(
                    &mut findings,
                    &mut diagnostics,
                    QaSeverity::Error,
                    "INDEX_OUT_OF_BOUNDS",
                    &spec.id,
                    Some(format!("tri:{}", ti)),
                    format!("generator '{}' triangle {} out-of-bounds index {:?}", spec.id, ti, tri),
                    "Ensure index buffer only references valid vertex indices < vertex_count.",
                );
                oob_reported = true;
            }
            continue;
        }
        if i0 == i1 || i1 == i2 || i0 == i2 {
            dup_idx_count += 1;
            continue;
        }
        let p0 = Vec3::from_array(mesh.vertices[i0].pos);
        let p1 = Vec3::from_array(mesh.vertices[i1].pos);
        let p2 = Vec3::from_array(mesh.vertices[i2].pos);
        if p0.is_finite() && p1.is_finite() && p2.is_finite() {
            let area2 = (p1 - p0).cross(p2 - p0).length();
            if area2 < 1e-8 {
                zero_area_count += 1;
            }
        }
    }
    if dup_idx_count > 0 {
        push_diag(
            &mut findings,
            &mut diagnostics,
            QaSeverity::Error,
            "DEGENERATE_TRIANGLE_INDICES",
            &spec.id,
            None,
            format!("generator '{}' has {} triangles with duplicate vertex indices", spec.id, dup_idx_count),
            "Remove collapsed triangles with repeated indices.",
        );
    }
    if zero_area_count > 0 {
        push_diag(
            &mut findings,
            &mut diagnostics,
            QaSeverity::Warning,
            "ZERO_AREA_TRIANGLE",
            &spec.id,
            None,
            format!("generator '{}' has {} zero-area degenerate triangles", spec.id, zero_area_count),
            "Ensure profile points are distinct and non-collinear.",
        );
    }

    if min_b[0].is_finite() {
        let vol = (max_b[0] - min_b[0]) * (max_b[1] - min_b[1]) * (max_b[2] - min_b[2]);
        if vol < 1e-6 {
            push_diag(
                &mut findings,
                &mut diagnostics,
                QaSeverity::Error,
                "DEGENERATE_BOUNDS",
                &spec.id,
                None,
                format!("generator '{}' degenerate bounding volume {:.7}", spec.id, vol),
                "Increase non-zero extent along X, Y, and Z axes.",
            );
        }
        if !allow_floating && (min_b[1] - floor_y).abs() > 0.05 {
            push_diag(
                &mut findings,
                &mut diagnostics,
                QaSeverity::Error,
                "FLOOR_GROUNDING_MISMATCH",
                &spec.id,
                None,
                format!(
                    "generator '{}' floating/sunk: min_y={:.3}m vs floor_y={:.3}m",
                    spec.id, min_b[1], floor_y
                ),
                "Apply `snap_to_floor` or adjust Y offset so min_y aligns with floor_y.",
            );
        }
    }

    if spec.family == ParametricFamily::Building {
        let door_h = spec.param("doorHeight", 2.1);
        if !(1.8..=2.6).contains(&door_h) {
            push_diag(
                &mut findings,
                &mut diagnostics,
                QaSeverity::Error,
                "BUILDING_DOOR_PROPORTION",
                &spec.id,
                None,
                format!(
                    "building '{}' doorHeight {:.2}m outside human range [1.8, 2.6]",
                    spec.id, door_h
                ),
                "Set `doorHeight` between 1.8m and 2.6m.",
            );
        }
    }

    let ok = !diagnostics.iter().any(|d| d.severity == QaSeverity::Error);
    ParametricQaReport {
        ok,
        vertex_count: v_count,
        triangle_count: t_count,
        min_bounds: min_b,
        max_bounds: max_b,
        findings,
        diagnostics,
    }
}

/// Extended QA lint that also runs Forma's exact polyhedral `MeshInvariants::compute`
/// to verify manifoldness (`non_manifold_edges`) and watertightness (`boundary_edges`).
pub fn lint_parametric_mesh_with_forma(
    spec: &ParametricGeneratorSpec,
    mesh: &MeshData,
    floor_y: f32,
    allow_floating: bool,
    require_watertight: bool,
) -> ParametricQaReport {
    let mut rep = lint_parametric_mesh(spec, mesh, floor_y, allow_floating);
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return rep;
    }
    let inv = forma_check_invariants(mesh);
    if inv.non_manifold_edges > 0 {
        push_diag(
            &mut rep.findings,
            &mut rep.diagnostics,
            QaSeverity::Error,
            "NON_MANIFOLD_EDGES",
            &spec.id,
            None,
            format!(
                "generator '{}' has {} non-manifold edges (Forma MeshInvariants)",
                spec.id, inv.non_manifold_edges
            ),
            "Ensure faces share edges cleanly without T-junctions or >2 faces per edge.",
        );
    }
    if require_watertight && !inv.watertight {
        push_diag(
            &mut rep.findings,
            &mut rep.diagnostics,
            QaSeverity::Error,
            "NOT_WATERTIGHT",
            &spec.id,
            None,
            format!(
                "generator '{}' is not watertight ({} boundary edges)",
                spec.id, inv.boundary_edges
            ),
            "Cap open ends or use solid/closed Forma operations.",
        );
    }
    rep.ok = !rep.diagnostics.iter().any(|d| d.severity == QaSeverity::Error);
    rep
}
