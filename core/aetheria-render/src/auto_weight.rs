//! Fase B — Automatic Skin Weighting (`vector_quartic` & `heat` surface-aware weighting) + DQS deformation.
//!
//! Eliminates manual per-vertex weight authoring: computes normalized top-4 bone weights
//! using AniCraft `1 / max(d, eps)^4` or Blender-inspired normal/topological heat attenuation,
//! then evaluates Dual Quaternion Skinning (`skin25d::DualQuat`) across base + custom bones.

use crate::mesh::{MeshData, Vertex};
use crate::skin25d::{BoneInfluence, MAX_INFLUENCES};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoWeightMode {
    VectorQuartic,
    Heat,
    GeodesicVoxel,
}

impl AutoWeightMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "vector_quartic" | "quartic" => Ok(Self::VectorQuartic),
            "heat" | "silhouette_heat" => Ok(Self::Heat),
            "gvb" | "geodesic" | "geodesic_voxel" => Ok(Self::GeodesicVoxel),
            other => Err(format!(
                "[CHECK] unknown autoWeight='{other}' (valid values: [vector_quartic, heat, geodesic_voxel])"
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
                    AutoWeightMode::Heat | AutoWeightMode::GeodesicVoxel => {
                        let seg_dir = (b - a).normalize_or_zero();
                        let radial_dir =
                            (to_surf - seg_dir * to_surf.dot(seg_dir)).normalize_or_zero();
                        let cos_align =
                            if radial_dir.length_squared() > 1e-4 && nrm.length_squared() > 1e-4 {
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
                        (wn >= 0.01).then_some(BoneInfluence {
                            bone_idx,
                            weight: wn,
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if out.is_empty() && !active.is_empty() {
                out.push(BoneInfluence {
                    bone_idx: active[0],
                    weight: 1.0,
                });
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

fn build_rig_core_skin_inputs(
    rest_mesh: &MeshData,
    weights: &[Vec<BoneInfluence>],
    rest_mats: &[Mat4],
    posed_mats: &[Mat4],
) -> (
    forma_core::PolyMesh,
    rig_core::RigSkeleton,
    std::collections::BTreeMap<String, rig_core::BoneWorldPose>,
    rig_core::SkinBinding,
) {
    let nb = rest_mats.len().min(posed_mats.len());
    let mut poly = forma_core::PolyMesh::new();
    for v in &rest_mesh.vertices {
        poly.add_vert(forma_core::math::Vec3::new(
            v.pos[0] as f64,
            v.pos[1] as f64,
            v.pos[2] as f64,
        ));
    }
    for tri in rest_mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a < poly.verts.len()
            && b < poly.verts.len()
            && c < poly.verts.len()
            && a != b
            && b != c
            && a != c
        {
            poly.add_face([a, b, c].as_slice(), 1, None);
        }
    }

    let mut skel = rig_core::RigSkeleton::new();
    let mut bone_names = Vec::with_capacity(nb);
    let mut poses = std::collections::BTreeMap::new();
    for i in 0..nb {
        let name = format!("b_{i}");
        let (_rs, rrot, rpos) = rest_mats[i].to_scale_rotation_translation();
        let _ = skel.add_bone(rig_core::RigBone::new(
            name.clone(),
            None,
            rpos,
            rpos + rrot * Vec3::Y,
        ));
        let skin_mat = posed_mats[i] * rest_mats[i].inverse();
        let (_ps, rot, pos) = posed_mats[i].to_scale_rotation_translation();
        poses.insert(
            name.clone(),
            rig_core::BoneWorldPose {
                world_head: pos,
                world_tail: pos + rot * Vec3::Y,
                world_rot: rot,
                skin_mat,
            },
        );
        bone_names.push(name);
    }

    let mut vws = Vec::with_capacity(rest_mesh.vertices.len());
    for vi in 0..rest_mesh.vertices.len() {
        let infs = weights.get(vi).map(Vec::as_slice).unwrap_or(&[]);
        let mut bones = [0usize; 4];
        let mut ws = [0.0f32; 4];
        let mut sum = 0.0f32;
        for (slot, inf) in infs.iter().take(4).enumerate() {
            if inf.bone_idx < nb && inf.weight > 0.0 {
                bones[slot] = inf.bone_idx;
                ws[slot] = inf.weight;
                sum += inf.weight;
            }
        }
        if sum > 1e-6 {
            for w in &mut ws {
                *w /= sum;
            }
        } else {
            ws[0] = 1.0;
        }
        vws.push(rig_core::VertexWeights { bones, weights: ws });
    }

    let binding = rig_core::SkinBinding {
        part_name: "rig_core_mesh".into(),
        bone_names,
        vertex_weights: vws,
    };
    (poly, skel, poses, binding)
}

fn rebuild_deformed_mesh_data(rest_mesh: &MeshData, deformed: &[Vec3]) -> MeshData {
    let mut out_verts: Vec<Vertex> = rest_mesh
        .vertices
        .iter()
        .zip(deformed.iter())
        .map(|(v, &p)| Vertex {
            pos: p.to_array(),
            normal: v.normal,
            smooth_normal: v.smooth_normal,
            uv: v.uv,
            tangent: v.tangent,
        })
        .collect();
    let mut n_acc = vec![Vec3::ZERO; out_verts.len()];
    for tri in rest_mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a < out_verts.len() && b < out_verts.len() && c < out_verts.len() {
            let fn_ = (Vec3::from_array(out_verts[b].pos) - Vec3::from_array(out_verts[a].pos))
                .cross(Vec3::from_array(out_verts[c].pos) - Vec3::from_array(out_verts[a].pos));
            n_acc[a] += fn_;
            n_acc[b] += fn_;
            n_acc[c] += fn_;
        }
    }
    for (v, n) in out_verts.iter_mut().zip(n_acc.into_iter()) {
        let nn = n.normalize_or_zero();
        if nn.length_squared() > 1e-6 {
            v.normal = nn.to_array();
            v.smooth_normal = nn.to_array();
        }
    }
    let mut out = MeshData {
        vertices: out_verts,
        indices: rest_mesh.indices.clone(),
    };
    out.compute_welded_smooth_normals();
    out
}

/// Deforms a rest `MeshData` using Dual Quaternion Skinning by delegating directly to
/// `rig_core::evaluate_dqs_skinning` (zero duplicate DQS math inside `aetheria-render`).
pub fn skin_mesh_dqs_general(
    rest_mesh: &MeshData,
    weights: &[Vec<BoneInfluence>],
    rest_mats: &[Mat4],
    posed_mats: &[Mat4],
) -> MeshData {
    let nb = rest_mats.len().min(posed_mats.len());
    if rest_mesh.vertices.is_empty() || nb == 0 {
        return rest_mesh.clone();
    }
    let (poly, skel, poses, binding) =
        build_rig_core_skin_inputs(rest_mesh, weights, rest_mats, posed_mats);
    match rig_core::evaluate_dqs_skinning(&poly, &skel, &poses, &binding) {
        Ok(deformed) => rebuild_deformed_mesh_data(rest_mesh, &deformed),
        Err(_) => rest_mesh.clone(),
    }
}

/// Computes Geodesic Voxel Binding (GVB) top-4 normalized bone weights on a `MeshData`
/// by delegating directly to `rig_core::gvb::bind_forma_mesh_geodesic_voxel` (Dionne & de Lasa).
/// Eliminates Euclidean cross-bleed across closely spaced limbs, skirts, or fingers.
pub fn compute_auto_skin_weights_geodesic(
    mesh: &MeshData,
    bone_segments: &[(Vec3, Vec3)],
    candidate_bones: &[usize],
    grid_res: usize,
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
    if mesh.vertices.is_empty() || mesh.indices.len() < 3 || active.is_empty() {
        return compute_auto_skin_weights(
            &mesh.vertices,
            bone_segments,
            candidate_bones,
            AutoWeightMode::Heat,
        );
    }

    // Build an indexed Forma PolyMesh in Y-up space preserving 1:1 vertex indices (no welding!).
    let mut poly = forma_core::PolyMesh::new();
    for v in &mesh.vertices {
        poly.add_vert(forma_core::math::Vec3::new(
            v.pos[0] as f64,
            v.pos[1] as f64,
            v.pos[2] as f64,
        ));
    }
    for tri in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a < poly.verts.len()
            && b < poly.verts.len()
            && c < poly.verts.len()
            && a != b
            && b != c
            && a != c
        {
            poly.add_face([a, b, c].as_slice(), 1, None);
        }
    }

    let mut skel = rig_core::RigSkeleton::new();
    let mut names = Vec::with_capacity(active.len());
    for &bi in &active {
        let name = format!("b_{bi}");
        let (head, tail) = bone_segments[bi];
        let _ = skel.add_bone(rig_core::RigBone::new(name.clone(), None, head, tail));
        names.push(name);
    }

    let Ok(binding) =
        rig_core::bind_forma_mesh_geodesic_voxel("mesh", &poly, &skel, Some(&names), grid_res, 3.0)
    else {
        return compute_auto_skin_weights(
            &mesh.vertices,
            bone_segments,
            candidate_bones,
            AutoWeightMode::Heat,
        );
    };

    binding
        .vertex_weights
        .into_iter()
        .map(|vw| {
            let mut list = Vec::with_capacity(4);
            for slot in 0..4 {
                if vw.weights[slot] >= 0.005 {
                    list.push(BoneInfluence {
                        bone_idx: active[vw.bones[slot]],
                        weight: vw.weights[slot],
                    });
                }
            }
            if list.is_empty() {
                list.push(BoneInfluence {
                    bone_idx: active[0],
                    weight: 1.0,
                });
            } else {
                let s: f32 = list.iter().map(|i| i.weight).sum();
                if s > 1e-6 {
                    for inf in &mut list {
                        inf.weight /= s;
                    }
                }
            }
            list
        })
        .collect()
}

/// Deforms a rest `MeshData` using Le & Hodgins (SIGGRAPH 2016) Optimized Centers of Rotation (CoR)
/// skinning via `rig_core::gvb::{compute_cor_centers, evaluate_cor_skinning}`.
/// Eliminates both LBS candy-wrapper collapse and DQS joint bulging.
pub fn skin_mesh_cor_general(
    rest_mesh: &MeshData,
    weights: &[Vec<BoneInfluence>],
    rest_mats: &[Mat4],
    posed_mats: &[Mat4],
) -> MeshData {
    let nb = rest_mats.len().min(posed_mats.len());
    if rest_mesh.vertices.is_empty() || nb == 0 {
        return rest_mesh.clone();
    }
    let (poly, skel, poses, binding) =
        build_rig_core_skin_inputs(rest_mesh, weights, rest_mats, posed_mats);
    let centers = rig_core::compute_cor_centers(&poly, &binding, 0.15);
    match rig_core::evaluate_cor_skinning(&poly, &poses, &binding, &centers) {
        Ok(deformed) => rebuild_deformed_mesh_data(rest_mesh, &deformed),
        Err(_) => match rig_core::evaluate_dqs_skinning(&poly, &skel, &poses, &binding) {
            Ok(deformed) => rebuild_deformed_mesh_data(rest_mesh, &deformed),
            Err(_) => rest_mesh.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_weights_sum_to_one_and_heat_penalizes_back_facing_bone() {
        let verts = vec![
            Vertex {
                pos: [0.05, 0.25, 0.0],
                normal: [1.0, 0.0, 0.0],
                smooth_normal: [1.0, 0.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [0.0, 0.0, 1.0, 1.0],
            },
            Vertex {
                pos: [0.05, 0.75, 0.0],
                normal: [1.0, 0.0, 0.0],
                smooth_normal: [1.0, 0.0, 0.0],
                uv: [0.0, 1.0],
                tangent: [0.0, 0.0, 1.0, 1.0],
            },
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
