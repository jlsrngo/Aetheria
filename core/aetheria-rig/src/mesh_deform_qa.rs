//! Generic skeletal mesh deformation safety QA (Prompt 24 M3, gate T8):
//! measures max edge stretch ratio vs rest pose, NaN/Inf vertices, inverted triangles,
//! and attached-prop bone distance stability (`±1 mm`). Zero character identity literals.

use crate::character_blueprint::CompiledBlueprint;
use crate::mesh::MeshData;
use crate::skeleton::WorldSkeleton;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Class-B default deformation thresholds registered in Prompt 24 §3 (T8).
pub const DEFAULT_MAX_EDGE_STRETCH: f32 = 2.0;
pub const DEFAULT_MAX_INVERTED_TRI_RATIO: f32 = 0.005;
pub const DEFAULT_MAX_PROP_DRIFT_M: f32 = 0.001;
const MIN_REST_EDGE_LEN: f32 = 1e-5;
const NORMAL_AGREE_MIN_DOT: f32 = 0.15;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeformQaThresholds {
    pub max_edge_stretch: f32,
    pub max_inverted_tri_ratio: f32,
    pub max_prop_drift_m: f32,
}

impl Default for DeformQaThresholds {
    fn default() -> Self {
        Self {
            max_edge_stretch: DEFAULT_MAX_EDGE_STRETCH,
            max_inverted_tri_ratio: DEFAULT_MAX_INVERTED_TRI_RATIO,
            max_prop_drift_m: DEFAULT_MAX_PROP_DRIFT_M,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartDeformMetrics {
    pub part_id: String,
    pub max_edge_stretch: f32,
    pub nan_vertex_count: usize,
    pub inverted_tri_count: usize,
    pub total_tri_count: usize,
    pub inverted_tri_ratio: f32,
    pub pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintDeformReport {
    pub parts: Vec<PartDeformMetrics>,
    pub max_edge_stretch: f32,
    pub total_nan_vertices: usize,
    pub total_inverted_tris: usize,
    pub total_tris: usize,
    pub inverted_tri_ratio: f32,
    pub pass: bool,
}

fn r4(v: f32) -> f32 {
    if v.is_finite() {
        (v * 10000.0).round() / 10000.0
    } else {
        v
    }
}

/// Evaluates edge stretch, NaN/Inf count, and triangle fold-over inversion between a rest and posed mesh.
pub fn evaluate_mesh_deformation(
    part_id: &str,
    rest: &MeshData,
    posed: &MeshData,
    thresholds: &DeformQaThresholds,
) -> PartDeformMetrics {
    let mut nan_vertex_count = 0usize;
    for v in &posed.vertices {
        if !v.pos.iter().all(|x| x.is_finite()) || !v.normal.iter().all(|x| x.is_finite()) {
            nan_vertex_count += 1;
        }
    }

    let mut max_edge_stretch = 1.0f32;
    let mut inverted_tri_count = 0usize;
    let mut total_tri_count = 0usize;

    let n_verts = rest.vertices.len().min(posed.vertices.len());
    for tri in rest.indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
            continue;
        }
        total_tri_count += 1;

        let r0 = Vec3::from_array(rest.vertices[i0].pos);
        let r1 = Vec3::from_array(rest.vertices[i1].pos);
        let r2 = Vec3::from_array(rest.vertices[i2].pos);
        let p0 = Vec3::from_array(posed.vertices[i0].pos);
        let p1 = Vec3::from_array(posed.vertices[i1].pos);
        let p2 = Vec3::from_array(posed.vertices[i2].pos);

        if !(p0.is_finite() && p1.is_finite() && p2.is_finite()) {
            inverted_tri_count += 1;
            continue;
        }

        for (ra, rb, pa, pb) in [(r0, r1, p0, p1), (r1, r2, p1, p2), (r2, r0, p2, p0)] {
            let r_len = ra.distance(rb);
            if r_len > MIN_REST_EDGE_LEN {
                let ratio = pa.distance(pb) / r_len;
                if ratio > max_edge_stretch {
                    max_edge_stretch = ratio;
                }
            }
        }

        // Rotation-invariant triangle flip check: compare geometric normal against skinned vertex normals
        let rest_geom = (r1 - r0).cross(r2 - r0);
        let rest_vn = Vec3::from_array(rest.vertices[i0].normal)
            + Vec3::from_array(rest.vertices[i1].normal)
            + Vec3::from_array(rest.vertices[i2].normal);
        let posed_geom = (p1 - p0).cross(p2 - p0);
        let posed_vn = Vec3::from_array(posed.vertices[i0].normal)
            + Vec3::from_array(posed.vertices[i1].normal)
            + Vec3::from_array(posed.vertices[i2].normal);

        if rest_geom.length_squared() > 1e-10
            && rest_vn.length_squared() > 1e-10
            && posed_geom.length_squared() > 1e-10
            && posed_vn.length_squared() > 1e-10
        {
            let rest_dot = rest_geom.normalize().dot(rest_vn.normalize());
            let posed_dot = posed_geom.normalize().dot(posed_vn.normalize());
            if rest_dot > NORMAL_AGREE_MIN_DOT && posed_dot < -NORMAL_AGREE_MIN_DOT {
                inverted_tri_count += 1;
            }
        }
    }

    let inverted_tri_ratio = if total_tri_count == 0 {
        0.0
    } else {
        inverted_tri_count as f32 / total_tri_count as f32
    };
    let pass = nan_vertex_count == 0
        && max_edge_stretch <= thresholds.max_edge_stretch
        && inverted_tri_ratio <= thresholds.max_inverted_tri_ratio;

    PartDeformMetrics {
        part_id: part_id.to_string(),
        max_edge_stretch: r4(max_edge_stretch),
        nan_vertex_count,
        inverted_tri_count,
        total_tri_count,
        inverted_tri_ratio: r4(inverted_tri_ratio),
        pass,
    }
}

/// Evaluates deformation safety across all compiled parts of a blueprint at one posed skeleton instant.
pub fn evaluate_blueprint_deformation(
    compiled: &CompiledBlueprint,
    skel: &WorldSkeleton,
    t_sec: f32,
    thresholds: &DeformQaThresholds,
) -> BlueprintDeformReport {
    let evaluated = compiled.evaluate_deformed_parts(skel, t_sec);
    let mut parts = Vec::with_capacity(evaluated.len());
    let mut max_edge_stretch = 1.0f32;
    let mut total_nan_vertices = 0usize;
    let mut total_inverted_tris = 0usize;
    let mut total_tris = 0usize;

    for (part_id, rest_mesh, posed_mesh, _) in &evaluated {
        let m = evaluate_mesh_deformation(part_id, rest_mesh, posed_mesh, thresholds);
        max_edge_stretch = max_edge_stretch.max(m.max_edge_stretch);
        total_nan_vertices += m.nan_vertex_count;
        total_inverted_tris += m.inverted_tri_count;
        total_tris += m.total_tri_count;
        parts.push(m);
    }

    let inverted_tri_ratio = if total_tris == 0 {
        0.0
    } else {
        total_inverted_tris as f32 / total_tris as f32
    };
    let pass = total_nan_vertices == 0
        && max_edge_stretch <= thresholds.max_edge_stretch
        && inverted_tri_ratio <= thresholds.max_inverted_tri_ratio;

    BlueprintDeformReport {
        parts,
        max_edge_stretch: r4(max_edge_stretch),
        total_nan_vertices,
        total_inverted_tris,
        total_tris,
        inverted_tri_ratio: r4(inverted_tri_ratio),
        pass,
    }
}

/// Checks whether an attached prop maintains a constant Euclidean distance to its parent bone (`<= ±1 mm`).
pub fn check_prop_attachment_drift(
    bone_world_pos: Vec3,
    prop_world_pos: Vec3,
    rest_distance_m: f32,
    max_drift_m: f32,
) -> (f32, bool) {
    let drift = (bone_world_pos.distance(prop_world_pos) - rest_distance_m).abs();
    (r4(drift), drift.is_finite() && drift <= max_drift_m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex;

    fn sample_quad_mesh() -> MeshData {
        let mk = |p: [f32; 3]| Vertex {
            pos: p,
            normal: [0.0, 0.0, 1.0],
            smooth_normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
        };
        MeshData {
            vertices: vec![
                mk([0.0, 0.0, 0.0]),
                mk([1.0, 0.0, 0.0]),
                mk([1.0, 1.0, 0.0]),
                mk([0.0, 1.0, 0.0]),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    #[test]
    fn deform_qa_passes_clean_and_flags_stretch_nan_inversion_and_prop_drift() {
        let t = DeformQaThresholds::default();
        let rest = sample_quad_mesh();
        let clean = evaluate_mesh_deformation("part_a", &rest, &rest, &t);
        assert!(clean.pass);
        assert_eq!(clean.nan_vertex_count, 0);
        assert_eq!(clean.inverted_tri_count, 0);
        assert!((clean.max_edge_stretch - 1.0).abs() < 1e-4);

        let mut stretched = rest.clone();
        stretched.vertices[1].pos[0] = 2.5;
        let sm = evaluate_mesh_deformation("part_a", &rest, &stretched, &t);
        assert!(!sm.pass && sm.max_edge_stretch >= 2.49);

        let mut nan_mesh = rest.clone();
        nan_mesh.vertices[0].pos[1] = f32::NAN;
        let nm = evaluate_mesh_deformation("part_a", &rest, &nan_mesh, &t);
        assert!(!nm.pass && nm.nan_vertex_count == 1);

        let mut flipped = rest.clone();
        flipped.vertices[2].pos = [0.0, -1.0, 0.0];
        let fm = evaluate_mesh_deformation("part_a", &rest, &flipped, &t);
        assert!(!fm.pass && fm.inverted_tri_count >= 1);

        let (d_ok, ok) = check_prop_attachment_drift(Vec3::new(1.0, 0.8, 0.0), Vec3::new(1.2, 0.8, 0.0), 0.2, 0.001);
        assert!(ok && d_ok <= 0.001);
        let (d_bad, bad) = check_prop_attachment_drift(Vec3::new(1.0, 0.8, 0.0), Vec3::new(1.25, 0.8, 0.0), 0.2, 0.001);
        assert!(!bad && d_bad >= 0.049);
    }
}
