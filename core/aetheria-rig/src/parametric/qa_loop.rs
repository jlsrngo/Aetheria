//! Quality & Refinement Loop (Part 12/19): quantitative geometry lint
//! (bounds, floor grounding, NaN/Inf, index integrity, building door proportions).

use crate::mesh::MeshData;
use crate::parametric::generator::{
    ParametricFamily, ParametricGeneratorSpec, MAX_GENERATED_TRIS, MAX_GENERATED_VERTICES,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricQaReport {
    pub ok: bool,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub min_bounds: [f32; 3],
    pub max_bounds: [f32; 3],
    pub findings: Vec<String>,
}

pub fn lint_parametric_mesh(
    spec: &ParametricGeneratorSpec,
    mesh: &MeshData,
    floor_y: f32,
    allow_floating: bool,
) -> ParametricQaReport {
    let mut findings = Vec::new();
    let v_count = mesh.vertices.len();
    let t_count = mesh.indices.len() / 3;

    if v_count == 0 || t_count == 0 {
        findings.push(format!("[PERIKSA] generator '{}' produced empty mesh", spec.id));
    }
    if v_count > MAX_GENERATED_VERTICES || t_count > MAX_GENERATED_TRIS {
        findings.push(format!(
            "[PERIKSA] generator '{}' exceeds budget ({}v/{}t)",
            spec.id, v_count, t_count
        ));
    }

    let mut min_b = [f32::INFINITY; 3];
    let mut max_b = [f32::NEG_INFINITY; 3];
    for (vi, v) in mesh.vertices.iter().enumerate() {
        if !v.pos.iter().all(|x| x.is_finite()) || !v.normal.iter().all(|x| x.is_finite()) {
            findings.push(format!(
                "[PERIKSA] generator '{}' vertex {} has non-finite pos/normal",
                spec.id, vi
            ));
            break;
        }
        for k in 0..3 {
            min_b[k] = min_b[k].min(v.pos[k]);
            max_b[k] = max_b[k].max(v.pos[k]);
        }
    }
    for (ti, tri) in mesh.indices.chunks_exact(3).enumerate() {
        if tri[0] as usize >= v_count || tri[1] as usize >= v_count || tri[2] as usize >= v_count {
            findings.push(format!(
                "[PERIKSA] generator '{}' triangle {} out-of-bounds index {:?}",
                spec.id, ti, tri
            ));
            break;
        }
    }

    if min_b[0].is_finite() {
        let vol = (max_b[0] - min_b[0]) * (max_b[1] - min_b[1]) * (max_b[2] - min_b[2]);
        if vol < 1e-6 {
            findings.push(format!(
                "[PERIKSA] generator '{}' degenerate bounding volume {:.7}",
                spec.id, vol
            ));
        }
        if !allow_floating && (min_b[1] - floor_y).abs() > 0.05 {
            findings.push(format!(
                "[PERIKSA] generator '{}' floating/sunk: min_y={:.3}m vs floor_y={:.3}m",
                spec.id, min_b[1], floor_y
            ));
        }
    }

    if spec.family == ParametricFamily::Building {
        let door_h = spec.param("doorHeight", 2.1);
        if !(1.8..=2.6).contains(&door_h) {
            findings.push(format!(
                "[PERIKSA] building '{}' doorHeight {:.2}m outside human range [1.8, 2.6]",
                spec.id, door_h
            ));
        }
    }

    ParametricQaReport {
        ok: findings.is_empty(),
        vertex_count: v_count,
        triangle_count: t_count,
        min_bounds: min_b,
        max_bounds: max_b,
        findings,
    }
}
