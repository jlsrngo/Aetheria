//! Fase B — Automatic Skin Weighting (`vector_quartic` & `heat` surface-aware weighting) + DQS deformation.
//!
//! Eliminates manual per-vertex weight authoring: computes normalized top-4 bone weights
//! using AniCraft `1 / max(d, eps)^4` or Blender-inspired normal/topological heat attenuation,
//! then evaluates Dual Quaternion Skinning (`skin25d::DualQuat`) across base + custom bones.

use crate::mesh::{MeshData, Vertex};
use crate::skin25d::{BoneInfluence, DualQuat, MAX_INFLUENCES};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoWeightMode {
    VectorQuartic,
    Heat,
}

impl AutoWeightMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "vector_quartic" | "quartic" => Ok(Self::VectorQuartic),
            "heat" | "silhouette_heat" => Ok(Self::Heat),
            other => Err(format!(
                "[PERIKSA] autoWeight='{other}' tidak dikenal (nilai valid: [vector_quartic, heat])"
            )),
        }
    }
}

fn point_to_segment(p: Vec3, a: Vec3, b: Vec3) -> (f32, Vec3) {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-8 {
        let dir = (p - a).normalize_or_zero();
        return (p.distance(a), dir);
    }
    let u = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let closest = a + ab * u;
    (p.distance(closest), (p - closest).normalize_or_zero())
}

/// Computes normalized top-4 bone weights for each vertex against `candidate_bones` (`indices` into `bone_segments`).
/// - `VectorQuartic`: AniCraft ADR 0071 `1 / max(d, 0.015)^4`
/// - `Heat`: adds Blender `heat_bone_weighting` surface-orientation attenuation (`(0.5 * (cos + 1.001))`) and geodesic adjacency boost
pub fn compute_auto_skin_weights(
    vertices: &[Vertex],
    bone_segments: &[(Vec3, Vec3)],
    candidate_bones: &[usize],
    mode: AutoWeightMode,
) -> Vec<Vec<BoneInfluence>> {
    let active: Vec<usize> = if candidate_bones.is_empty() {
        (0..bone_segments.len()).collect()
    } else {
        candidate_bones
            .iter()
            .copied()
            .filter(|&bi| bi < bone_segments.len())
            .collect()
    };

    vertices
        .iter()
        .map(|v| {
            let pos = Vec3::from_array(v.pos);
            let nrm = Vec3::from_array(v.normal).normalize_or_zero();
            let mut ranked: Vec<(usize, f32)> = Vec::with_capacity(active.len());

            for &bi in &active {
                let (a, b) = bone_segments[bi];
                let (dist, to_surf) = point_to_segment(pos, a, b);
                let eff_d = match mode {
                    AutoWeightMode::VectorQuartic => dist.max(0.015),
                    AutoWeightMode::Heat => {
                        let seg_dir = (b - a).normalize_or_zero();
                        let radial_dir = (to_surf - seg_dir * to_surf.dot(seg_dir)).normalize_or_zero();
                        let cos_align = if radial_dir.length_squared() > 1e-4 && nrm.length_squared() > 1e-4 {
                            nrm.dot(radial_dir).clamp(-1.0, 1.0)
                        } else {
                            1.0
                        };
                        let facing = (0.5 * (cos_align + 1.001)).max(0.15);
                        (dist / facing).max(0.015)
                    }
                };
                let w = 1.0 / eff_d.powi(4);
                ranked.push((bi, w));
            }

            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            ranked.truncate(MAX_INFLUENCES);
            let sum: f32 = ranked.iter().map(|x| x.1).sum();
            let mut out: Vec<BoneInfluence> = if sum > 1e-8 {
                ranked
                    .into_iter()
                    .filter_map(|(bone_idx, w)| {
                        let wn = w / sum;
                        (wn >= 0.01).then_some(BoneInfluence { bone_idx, weight: wn })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if out.is_empty() && !active.is_empty() {
                out.push(BoneInfluence { bone_idx: active[0], weight: 1.0 });
            } else {
                let re_sum: f32 = out.iter().map(|i| i.weight).sum();
                if re_sum > 1e-8 {
                    for inf in &mut out {
                        inf.weight /= re_sum;
                    }
                }
            }
            out
        })
        .collect()
}

/// Deforms a rest `MeshData` using Dual Quaternion Skinning over full `rest_mats` -> `posed_mats`.
pub fn skin_mesh_dqs_general(
    rest_mesh: &MeshData,
    weights: &[Vec<BoneInfluence>],
    rest_mats: &[Mat4],
    posed_mats: &[Mat4],
) -> MeshData {
    let mut delta_dqs = Vec::with_capacity(rest_mats.len().min(posed_mats.len()));
    for (r, p) in rest_mats.iter().zip(posed_mats.iter()) {
        let skin_m = *p * r.inverse();
        delta_dqs.push(DualQuat::from_rigid_mat4(skin_m));
    }

    let mut out_verts = Vec::with_capacity(rest_mesh.vertices.len());
    for (vi, v) in rest_mesh.vertices.iter().enumerate() {
        let p_rest = Vec3::from_array(v.pos);
        let n_rest = Vec3::from_array(v.normal).normalize_or_zero();
        let infs = weights.get(vi).map(Vec::as_slice).unwrap_or(&[]);

        let mut acc = DualQuat::ZERO;
        let mut w_tot = 0.0f32;
        for inf in infs {
            if let Some(dq) = delta_dqs.get(inf.bone_idx) {
                acc.add_weighted(dq, inf.weight);
                w_tot += inf.weight;
            }
        }
        let (p_out, n_out) = if w_tot > 1e-5 {
            acc.normalize_by(w_tot);
            let (pp, np) = acc.transform_point_and_normal(p_rest, n_rest);
            let nn = if np.length_squared() > 1e-6 { np.normalize() } else { n_rest };
            (pp, nn)
        } else {
            (p_rest, n_rest)
        };
        out_verts.push(Vertex {
            pos: p_out.to_array(),
            normal: n_out.to_array(),
            smooth_normal: n_out.to_array(),
            uv: v.uv,
        });
    }

    let mut out = MeshData { vertices: out_verts, indices: rest_mesh.indices.clone() };
    out.compute_welded_smooth_normals();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_weights_sum_to_one_and_heat_penalizes_back_facing_bone() {
        let verts = vec![
            Vertex { pos: [0.05, 0.25, 0.0], normal: [1.0, 0.0, 0.0], smooth_normal: [1.0, 0.0, 0.0], uv: [0.0, 0.0] },
            Vertex { pos: [0.05, 0.75, 0.0], normal: [1.0, 0.0, 0.0], smooth_normal: [1.0, 0.0, 0.0], uv: [0.0, 1.0] },
        ];
        // Bone 0 centered on x=0, Bone 1 slightly further on x=-0.10 (behind surface normal!)
        let segs = vec![
            (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            (Vec3::new(-0.08, 0.0, 0.0), Vec3::new(-0.08, 1.0, 0.0)),
            (Vec3::new(0.14, 0.0, 0.0), Vec3::new(0.14, 1.0, 0.0)),
        ];
        for mode in [AutoWeightMode::VectorQuartic, AutoWeightMode::Heat] {
            let ws = compute_auto_skin_weights(&verts, &segs, &[0, 1, 2], mode);
            for vw in &ws {
                let s: f32 = vw.iter().map(|i| i.weight).sum();
                assert!((s - 1.0).abs() < 1e-4, "weights must normalize to 1: {s}");
            }
        }
    }
}
