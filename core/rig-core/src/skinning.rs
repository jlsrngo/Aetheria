//! Direct Forma Core PolyMesh Binding & Dual Quaternion Skinning (DQS) / LBS (`skinning.rs`).
//!
//! Binds any `forma_core::PolyMesh` to any arbitrary `RigSkeleton` (humanoid, creature,
//! vehicle, mech) and evaluates volume-preserving Dual Quaternion Skinning (DQS) or LBS.

use crate::skeleton::{BoneWorldPose, RigSkeleton};
use forma_core::PolyMesh;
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

fn point_segment_dist(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-10 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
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
                let d = point_segment_dist(p, a, b).max(1e-4);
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

/// Evaluates Linear Blend Skinning (LBS) on a Forma `PolyMesh`.
pub fn evaluate_lbs_skinning(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("LBS skinning: vertex count mismatch with SkinBinding".into());
    }
    let mats: Vec<glam::Mat4> = binding
        .bone_names
        .iter()
        .map(|id| {
            poses
                .get(id)
                .map(|p| p.skin_mat)
                .ok_or_else(|| format!("LBS skinning: missing pose for bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;

    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let vw = binding.vertex_weights[vi];
        let mut acc = Vec3::ZERO;
        for slot in 0..4 {
            let w = vw.weights[slot];
            if w > 0.0 {
                acc += mats[vw.bones[slot]].transform_point3(p) * w;
            }
        }
        out.push(acc);
    }
    Ok(out)
}

/// Unit Dual Quaternion for volume-preserving Dual Quaternion Skinning (DQS).
#[derive(Debug, Clone, Copy)]
struct DualQuat {
    real: Quat,
    dual: Quat,
}

impl DualQuat {
    fn from_rot_translation(r: Quat, t: Vec3) -> Self {
        let real = r.normalize();
        let tq = Quat::from_xyzw(t.x, t.y, t.z, 0.0);
        let d = tq * real;
        let dual = Quat::from_xyzw(d.x * 0.5, d.y * 0.5, d.z * 0.5, d.w * 0.5);
        Self { real, dual }
    }

    fn transform_point(self, p: Vec3) -> Vec3 {
        let norm = self.real.length().max(1e-8);
        let r = Quat::from_xyzw(
            self.real.x / norm,
            self.real.y / norm,
            self.real.z / norm,
            self.real.w / norm,
        );
        let d = Quat::from_xyzw(
            self.dual.x / norm,
            self.dual.y / norm,
            self.dual.z / norm,
            self.dual.w / norm,
        );
        let tq = d * r.conjugate();
        let t = Vec3::new(tq.x * 2.0, tq.y * 2.0, tq.z * 2.0);
        r * p + t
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
        let pivot_r = dqs[vw.bones[0]].real;
        let mut r_sum = [0.0f32; 4];
        let mut d_sum = [0.0f32; 4];
        for slot in 0..4 {
            let mut w = vw.weights[slot];
            if w <= 0.0 {
                continue;
            }
            let dq = dqs[vw.bones[slot]];
            if pivot_r.dot(dq.real) < 0.0 {
                w = -w;
            }
            r_sum[0] += dq.real.x * w;
            r_sum[1] += dq.real.y * w;
            r_sum[2] += dq.real.z * w;
            r_sum[3] += dq.real.w * w;
            d_sum[0] += dq.dual.x * w;
            d_sum[1] += dq.dual.y * w;
            d_sum[2] += dq.dual.z * w;
            d_sum[3] += dq.dual.w * w;
        }
        let blended = DualQuat {
            real: Quat::from_xyzw(r_sum[0], r_sum[1], r_sum[2], r_sum[3]),
            dual: Quat::from_xyzw(d_sum[0], d_sum[1], d_sum[2], d_sum[3]),
        };
        out.push(blended.transform_point(p));
    }
    Ok(out)
}
