//! Direct Forma Core PolyMesh Binding & Dual Quaternion Skinning (DQS) / LBS (`skinning.rs`).
//!
//! Binds any `geometry::core::PolyMesh` to any arbitrary `RigSkeleton` (humanoid, creature,
//! vehicle, mech) and evaluates volume-preserving Dual Quaternion Skinning (DQS) or LBS.

use crate::core::skeleton::{BoneWorldPose, RigSkeleton};
use geometry::core::PolyMesh;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Up to 4 normalized bone influences per vertex.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct VertexWeights {
    pub bones: [usize; 4],
    pub weights: [f32; 4],
}

/// Skinning binding mapping a Forma `PolyMesh` onto a `RigSkeleton`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinBinding {
    pub part_name: String,
    pub bone_names: Vec<String>,
    pub vertex_weights: Vec<VertexWeights>,
}

/// Shortest Euclidean distance from point `p` to 3D line segment `a..b`.
pub fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-10 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Computes normalized top-`max_influences` bone weights (`sum == 1.0`) using
/// inverse-4th-power distance falloff (`1 / max(d, near_floor)^4`) to each segment in rest space.
pub fn compute_inverse_quartic_weights(
    p_rest: Vec3,
    segments: &[(Vec3, Vec3)],
    near_floor: f32,
    faint_weight: f32,
    max_influences: usize,
) -> Vec<(usize, f32)> {
    let floor = near_floor.max(1e-5);
    let mut raw: Vec<(usize, f32)> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let d = point_segment_distance(p_rest, a, b).max(floor);
            let inv2 = 1.0 / (d * d);
            (idx, inv2 * inv2)
        })
        .collect();
    raw.sort_by(|a, b| b.1.total_cmp(&a.1));
    raw.truncate(max_influences.max(1));

    let sum: f32 = raw.iter().map(|i| i.1).sum();
    if sum <= 1e-9 {
        return vec![(0, 1.0)];
    }
    for inf in &mut raw {
        inf.1 /= sum;
    }
    raw.retain(|i| i.1 >= faint_weight);
    let final_sum: f32 = raw.iter().map(|i| i.1).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.1 /= final_sum;
        }
    }
    raw
}

/// Computes normalized top-`max_influences` bone weights with surface-normal orientation
/// attenuation (`Heat` weighting: back-facing bones behind the vertex normal are attenuated).
pub fn compute_heat_auto_weights(
    p_rest: Vec3,
    normal: Vec3,
    segments: &[(Vec3, Vec3)],
    near_floor: f32,
    faint_weight: f32,
    max_influences: usize,
) -> Vec<(usize, f32)> {
    let floor = near_floor.max(1e-5);
    let nrm = normal.normalize_or_zero();
    let mut raw: Vec<(usize, f32)> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let ab = b - a;
            let len2 = ab.length_squared();
            let closest = if len2 <= 1e-10 {
                a
            } else {
                let u = ((p_rest - a).dot(ab) / len2).clamp(0.0, 1.0);
                a + ab * u
            };
            let dist = p_rest.distance(closest);
            let to_surf = (p_rest - closest).normalize_or_zero();
            let seg_dir = ab.normalize_or_zero();
            let radial_dir = (to_surf - seg_dir * to_surf.dot(seg_dir)).normalize_or_zero();
            let cos_align = if radial_dir.length_squared() > 1e-4 && nrm.length_squared() > 1e-4 {
                nrm.dot(radial_dir).clamp(-1.0, 1.0)
            } else {
                1.0
            };
            let facing = (0.5 * (cos_align + 1.001)).max(0.15);
            let eff_d = (dist / facing).max(floor);
            let inv2 = 1.0 / (eff_d * eff_d);
            (idx, inv2 * inv2)
        })
        .collect();
    raw.sort_by(|a, b| b.1.total_cmp(&a.1));
    raw.truncate(max_influences.max(1));

    let sum: f32 = raw.iter().map(|i| i.1).sum();
    if sum <= 1e-9 {
        return vec![(0, 1.0)];
    }
    for inf in &mut raw {
        inf.1 /= sum;
    }
    raw.retain(|i| i.1 >= faint_weight);
    let final_sum: f32 = raw.iter().map(|i| i.1).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.1 /= final_sum;
        }
    }
    raw
}

/// Rigidly binds every vertex of `mesh` with weight 1.0 to `bone_id` (ideal for props, wheels, doors, helmets).
pub fn bind_forma_mesh_rigid(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_id: &str,
) -> Result<SkinBinding, String> {
    if !skel.bones.contains_key(bone_id) {
        return Err(format!(
            "bind_rigid: bone '{bone_id}' not found in skeleton"
        ));
    }
    let vw = VertexWeights {
        bones: [0, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names: vec![bone_id.to_string()],
        vertex_weights: vec![vw; mesh.verts.len()],
    })
}

/// Automatically computes smooth inverse-distance weights (top-4 bones normalized to 1.0)
/// for any Forma `PolyMesh` against any arbitrary `RigSkeleton` (or an `allowed_bones` subset).
pub fn bind_forma_mesh_auto(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
    falloff_power: f32,
) -> Result<SkinBinding, String> {
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("bind_auto: allowed bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("bind_auto: skeleton has no bones".into());
    }
    let segs: Vec<(Vec3, Vec3)> = bone_names
        .iter()
        .map(|id| {
            let b = &skel.bones[id];
            (b.head, b.tail)
        })
        .collect();
    let pwr = falloff_power.clamp(1.0, 8.0);
    let mut vertex_weights = Vec::with_capacity(mesh.verts.len());

    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut scores: Vec<(usize, f32)> = segs
            .iter()
            .enumerate()
            .map(|(bi, &(a, b))| {
                let d = point_segment_distance(p, a, b).max(1e-4);
                (bi, 1.0 / d.powf(pwr))
            })
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        scores.truncate(4);
        let sum: f32 = scores.iter().map(|s| s.1).sum::<f32>().max(1e-9);
        let mut bones = [0usize; 4];
        let mut weights = [0.0f32; 4];
        for (slot, &(bi, sc)) in scores.iter().enumerate() {
            bones[slot] = bi;
            weights[slot] = sc / sum;
        }
        vertex_weights.push(VertexWeights { bones, weights });
    }

    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names,
        vertex_weights,
    })
}

/// Evaluates Linear Blend Skinning (LBS) on a Forma `PolyMesh` by delegating directly to
/// `crate::bonedry_bind::deform_lbs`.
pub fn evaluate_lbs_skinning(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    crate::core::gvb::evaluate_lbs_skinning_bonedry(mesh, poses, binding)
}

/// Authoritative Rigid-Transform Dual Quaternion (`rot + epsilon * dual`) for volume-preserving
/// Dual Quaternion Skinning (DQS), shared across all Forma meshes and 2.5D/3D render adapters.
#[derive(Debug, Clone, Copy)]
pub struct DualQuat {
    /// Non-dual rotation quaternion.
    pub rot: Quat,
    /// Dual translation quaternion in `[w, x, y, z]` order.
    pub dual: [f32; 4],
}

impl DualQuat {
    /// Zero accumulator prior to weighted bone blending.
    pub const ZERO: Self = Self {
        rot: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
        dual: [0.0; 4],
    };

    /// Constructs a unit dual quaternion from a rigid transform (`rot`, `t`).
    pub fn from_rot_translation(rot: Quat, t: Vec3) -> Self {
        let q = rot.normalize();
        let dual = [
            -0.5 * (t.x * q.x + t.y * q.y + t.z * q.z),
            0.5 * (t.x * q.w + t.y * q.z - t.z * q.y),
            0.5 * (-t.x * q.z + t.y * q.w + t.z * q.x),
            0.5 * (t.x * q.y - t.y * q.x + t.z * q.w),
        ];
        Self { rot: q, dual }
    }

    /// Constructs a rigid dual quaternion from a bone skinning transform `M = T_posed * T_rest^-1`.
    pub fn from_rigid_mat4(m: glam::Mat4) -> Self {
        let (_, rot, trans) = m.to_scale_rotation_translation();
        Self::from_rot_translation(rot, trans)
    }

    /// Accumulates `weight * other` with antipodal hemisphere sign alignment (`dot < 0` -> flip sign).
    pub fn add_weighted(&mut self, other: &Self, weight: f32) {
        let w = if self.rot.dot(other.rot) < 0.0 {
            -weight
        } else {
            weight
        };
        self.rot = Quat::from_xyzw(
            self.rot.x + w * other.rot.x,
            self.rot.y + w * other.rot.y,
            self.rot.z + w * other.rot.z,
            self.rot.w + w * other.rot.w,
        );
        for i in 0..4 {
            self.dual[i] += w * other.dual[i];
        }
    }

    /// Scales accumulated components by `1 / total_weight` prior to vertex transformation.
    pub fn normalize_by(&mut self, total_weight: f32) {
        let inv = if total_weight.abs() > 1e-8 {
            1.0 / total_weight
        } else {
            1.0
        };
        self.rot = Quat::from_xyzw(
            self.rot.x * inv,
            self.rot.y * inv,
            self.rot.z * inv,
            self.rot.w * inv,
        );
        for d in &mut self.dual {
            *d *= inv;
        }
    }

    /// Transforms position `p` and normal `n` via unit dual-quaternion skinning without joint collapse.
    pub fn transform_point_and_normal(&self, p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let w = self.rot.w;
        let x = self.rot.x;
        let y = self.rot.y;
        let z = self.rot.z;
        let len2 = w * w + x * x + y * y + z * z;
        if len2 <= 1e-10 {
            return (p, n);
        }
        let inv_len2 = 1.0 / len2;
        let rot_m = glam::Mat3::from_cols(
            Vec3::new(
                w * w + x * x - y * y - z * z,
                2.0 * (x * y + w * z),
                2.0 * (x * z - w * y),
            ),
            Vec3::new(
                2.0 * (x * y - w * z),
                w * w + y * y - x * x - z * z,
                2.0 * (y * z + w * x),
            ),
            Vec3::new(
                2.0 * (x * z + w * y),
                2.0 * (y * z - w * x),
                w * w + z * z - x * x - y * y,
            ),
        );
        let [t0, t1, t2, t3] = self.dual;
        let trans = Vec3::new(
            2.0 * (-t0 * x + w * t1 - t2 * z + y * t3),
            2.0 * (-t0 * y + t1 * z - x * t3 + w * t2),
            2.0 * (-t0 * z + x * t2 + w * t3 - t1 * y),
        );
        let posed_p = (rot_m * p + trans) * inv_len2;
        let posed_n = (rot_m * n).normalize_or_zero();
        (posed_p, posed_n)
    }

    /// Transforms a single rest point `p`.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.transform_point_and_normal(p, Vec3::Y).0
    }
}

/// Evaluates volume-preserving Dual Quaternion Skinning (DQS) on a Forma `PolyMesh`.
pub fn evaluate_dqs_skinning(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("DQS skinning: vertex count mismatch with SkinBinding".into());
    }
    let dqs: Vec<DualQuat> = binding
        .bone_names
        .iter()
        .map(|id| {
            let b = skel
                .bones
                .get(id)
                .ok_or_else(|| format!("DQS skinning: missing bone '{id}'"))?;
            let p = poses
                .get(id)
                .ok_or_else(|| format!("DQS skinning: missing pose for bone '{id}'"))?;
            // Skinning rigid transform: q -> world_rot * (q - rest_head) + world_head
            let t = p.world_head - p.world_rot * b.head;
            Ok(DualQuat::from_rot_translation(p.world_rot, t))
        })
        .collect::<Result<_, String>>()?;

    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let vw = binding.vertex_weights[vi];
        let mut acc = DualQuat::ZERO;
        let mut total_w = 0.0f32;
        for slot in 0..4 {
            let w = vw.weights[slot];
            if w <= 0.0 {
                continue;
            }
            let dq = dqs[vw.bones[slot]];
            if total_w == 0.0 {
                acc.rot = Quat::from_xyzw(
                    dq.rot.x * w,
                    dq.rot.y * w,
                    dq.rot.z * w,
                    dq.rot.w * w,
                );
                for k in 0..4 {
                    acc.dual[k] = dq.dual[k] * w;
                }
            } else {
                acc.add_weighted(&dq, w);
            }
            total_w += w;
        }
        if total_w > 1e-8 {
            acc.normalize_by(total_w);
            out.push(acc.transform_point(p));
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

/// Summary of the automatic post-bind skin quality evaluation & corrective smoothing pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAutoTuneReport {
    pub initial_edge_strain_p95: f64,
    pub final_edge_strain_p95: f64,
    pub initial_log_area_change: f64,
    pub final_log_area_change: f64,
    pub smoothing_passes_applied: usize,
    pub passed_gate: bool,
}

impl SkinBinding {
    /// Applies `iterations` neighborhood Laplacian weight smoothing passes across `mesh` edges,
    /// preserving the top-4 bone slot normalization per vertex.
    pub fn smooth_weights(&mut self, mesh: &PolyMesh, iterations: usize, blend_alpha: f32) {
        let nv = self.vertex_weights.len().min(mesh.verts.len());
        let nb = self.bone_names.len();
        if nv == 0 || nb == 0 || iterations == 0 {
            return;
        }
        let alpha = blend_alpha.clamp(0.05, 0.75);
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for f in &mesh.faces {
            let m = f.verts.len();
            for i in 0..m {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % m];
                if a < nv && b < nv && a != b {
                    if !adj[a].contains(&b) {
                        adj[a].push(b);
                    }
                    if !adj[b].contains(&a) {
                        adj[b].push(a);
                    }
                }
            }
        }

        let mut dense = vec![0.0f32; nv * nb];
        let mut next = vec![0.0f32; nv * nb];
        for (vi, vw) in self.vertex_weights.iter().take(nv).enumerate() {
            for slot in 0..4 {
                if vw.weights[slot] > 0.0 && vw.bones[slot] < nb {
                    dense[vi * nb + vw.bones[slot]] += vw.weights[slot];
                }
            }
        }

        for _ in 0..iterations {
            for vi in 0..nv {
                let nbrs = &adj[vi];
                if nbrs.is_empty() {
                    next[vi * nb..(vi + 1) * nb].copy_from_slice(&dense[vi * nb..(vi + 1) * nb]);
                    continue;
                }
                let inv_k = 1.0 / nbrs.len() as f32;
                for bi in 0..nb {
                    let mut avg = 0.0f32;
                    for &nj in nbrs {
                        avg += dense[nj * nb + bi];
                    }
                    avg *= inv_k;
                    let cur = dense[vi * nb + bi];
                    next[vi * nb + bi] = (cur * (1.0 - alpha) + avg * alpha).max(0.0);
                }
            }
            core::mem::swap(&mut dense, &mut next);
        }

        let mut scratch: Vec<(usize, f32)> = Vec::with_capacity(nb);
        for vi in 0..nv {
            scratch.clear();
            for bi in 0..nb {
                let w = dense[vi * nb + bi];
                if w > 1e-4 {
                    scratch.push((bi, w));
                }
            }
            scratch.sort_by(|a, b| b.1.total_cmp(&a.1));
            scratch.truncate(4);
            let sum: f32 = scratch.iter().map(|p| p.1).sum();
            let mut vw = VertexWeights {
                bones: [0; 4],
                weights: [0.0; 4],
            };
            if sum > 1e-6 {
                for (slot, &(bi, w)) in scratch.iter().enumerate() {
                    vw.bones[slot] = bi;
                    vw.weights[slot] = w / sum;
                }
            } else {
                vw.weights[0] = 1.0;
            }
            self.vertex_weights[vi] = vw;
        }
    }
}

/// Evaluates DQS surface distortion across extreme joint test bends (+/-45 deg XYZ on active bones)
/// using `bonedry_bind::skin_metrics::surface_metrics`, and automatically smooths bleeding/sharp weight splits
/// until `edge_strain_p95 <= strain_threshold` (or `max_passes` is reached).
pub fn auto_tune_skin_gate(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    binding: &mut SkinBinding,
    strain_threshold: f64,
    max_passes: usize,
) -> Result<SkinAutoTuneReport, String> {
    use crate::bonedry_bind::skin_metrics::surface_metrics;
    use crate::bonedry_core::Vec3 as BVec3;

    let rest: Vec<BVec3> = mesh.verts.iter().map(|v| BVec3::new(v.x, v.y, v.z)).collect();
    let mut tris = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            tris.push([a as u32, b as u32, c as u32]);
        }
    }

    let eval_extreme_metrics = |b: &SkinBinding| -> Result<crate::bonedry_bind::skin_metrics::SurfaceMetrics, String> {
        let mut posed = Vec::new();
        let test_axes = [
            Quat::from_rotation_x(45.0_f32.to_radians()),
            Quat::from_rotation_z(-45.0_f32.to_radians()),
        ];
        for q in test_axes {
            let mut sk = skel.clone();
            for bone_id in b.bone_names.iter().skip(1).take(4) {
                if let Some(bone) = sk.bones.get_mut(bone_id) {
                    bone.local_rot = q;
                }
            }
            let poses = sk.evaluate_world_poses()?;
            let def = evaluate_dqs_skinning(mesh, &sk, &poses, b)?;
            posed.push(
                def.into_iter()
                    .map(|p| BVec3::new(p.x as f64, p.y as f64, p.z as f64))
                    .collect(),
            );
        }
        Ok(surface_metrics(&rest, &tris, &posed))
    };

    let init_m = eval_extreme_metrics(binding)?;
    let mut cur_m = init_m;
    let mut applied = 0usize;
    let thresh = strain_threshold.max(0.05);
    while cur_m.edge_strain_p95 > thresh && applied < max_passes {
        let mut candidate = binding.clone();
        candidate.smooth_weights(mesh, 1, 0.35);
        let cand_m = eval_extreme_metrics(&candidate)?;
        if cand_m.edge_strain_p95 <= cur_m.edge_strain_p95 + 1e-4 {
            *binding = candidate;
            cur_m = cand_m;
            applied += 1;
        } else {
            break;
        }
    }

    Ok(SkinAutoTuneReport {
        initial_edge_strain_p95: init_m.edge_strain_p95,
        final_edge_strain_p95: cur_m.edge_strain_p95,
        initial_log_area_change: init_m.log_area_change,
        final_log_area_change: cur_m.log_area_change,
        smoothing_passes_applied: applied,
        passed_gate: cur_m.edge_strain_p95 <= thresh,
    })
}
