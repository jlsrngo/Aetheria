//! 2.5D Mesh Linear Blend Skinning (LBS) for flexible PNG artwork attached to Mannequin bones
//! (adapted from AniCraft ADR 0071 `skin.rs` + `weights.rs`).
//!
//! Instead of rigid flat cards that crack open at elbows, knees, or waists, an LLM-generated PNG
//! specifying `skin_bones: ["UpperArmR", "ForeArmR"]` (or `["Pelvis", "SpineLower", "SpineUpper"]`)
//! is tessellated into a smooth 2.5D grid, automatically bound via inverse-4th-power segment distance
//! (up to 4 bone influences normalized to 1), and deformed seamlessly in world space.

use crate::mesh::{MeshData, Vertex};
use crate::skeleton::{BoneId, SkeletonPose, WorldSkeleton};
use glam::{Mat4, Vec3};

pub const MAX_INFLUENCES: usize = 4;
const NEAR_FLOOR: f32 = 0.015;
const FAINT_WEIGHT: f32 = 0.01;

#[derive(Debug, Clone, Copy)]
pub struct BoneInfluence {
    pub bone_idx: usize,
    pub weight: f32,
}

/// Shortest Euclidean distance from point `p` to 3D line segment `a..b`.
pub fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Computes normalized auto-binding LBS weights (`sum == 1.0`, `<= MAX_INFLUENCES`) using
/// AniCraft's inverse-4th-power distance law to each bone segment in rest space.
pub fn compute_auto_weights(p_rest: Vec3, segments: &[(Vec3, Vec3)]) -> Vec<BoneInfluence> {
    let mut raw: Vec<BoneInfluence> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let d = point_segment_distance(p_rest, a, b).max(NEAR_FLOOR);
            let inv2 = 1.0 / (d * d);
            BoneInfluence {
                bone_idx: idx,
                weight: inv2 * inv2,
            }
        })
        .collect();

    raw.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    raw.truncate(MAX_INFLUENCES);

    let sum: f32 = raw.iter().map(|i| i.weight).sum();
    if sum <= 1e-9 {
        return vec![BoneInfluence {
            bone_idx: 0,
            weight: 1.0,
        }];
    }
    for inf in &mut raw {
        inf.weight /= sum;
    }
    raw.retain(|i| i.weight >= FAINT_WEIGHT);
    let final_sum: f32 = raw.iter().map(|i| i.weight).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.weight /= final_sum;
        }
    }
    raw
}

fn bone_rest_segment(rest: &WorldSkeleton, bone: BoneId) -> (Vec3, Vec3) {
    let start = rest.bone_pos(bone);
    let child = match bone {
        BoneId::Pelvis => Some(BoneId::SpineLower),
        BoneId::SpineLower => Some(BoneId::SpineUpper),
        BoneId::SpineUpper => Some(BoneId::Neck),
        BoneId::Neck => Some(BoneId::Head),
        BoneId::ClavicleL => Some(BoneId::UpperArmL),
        BoneId::UpperArmL => Some(BoneId::ForeArmL),
        BoneId::ForeArmL => Some(BoneId::HandL),
        BoneId::ClavicleR => Some(BoneId::UpperArmR),
        BoneId::UpperArmR => Some(BoneId::ForeArmR),
        BoneId::ForeArmR => Some(BoneId::HandR),
        BoneId::ThighL => Some(BoneId::ShinL),
        BoneId::ShinL => Some(BoneId::FootL),
        BoneId::FootL => Some(BoneId::ToeL),
        BoneId::ThighR => Some(BoneId::ShinR),
        BoneId::ShinR => Some(BoneId::FootR),
        BoneId::FootR => Some(BoneId::ToeR),
        _ => None,
    };
    let end = match child {
        Some(c) => rest.bone_pos(c),
        None => start + Vec3::new(0.0, 0.14 * rest.scale, 0.0),
    };
    (start, end)
}

/// Builds a smoothly LBS-deformed 2.5D grid mesh in world space for an attachment bound to
/// `skin_bones` (e.g. `["UpperArmR", "ForeArmR"]` or `["Pelvis", "SpineLower", "SpineUpper"]`).
pub fn build_skinned_attachment_mesh(
    skel: &WorldSkeleton,
    skin_bones: &[BoneId],
    size: [f32; 2],
    offset: Vec3,
    cols: u32,
    rows: u32,
) -> MeshData {
    let cols = cols.clamp(2, 16);
    let rows = rows.clamp(2, 24);
    let rest_pose = SkeletonPose::default();
    let rest = WorldSkeleton::solve(&rest_pose, skel.props, skel.scale);

    // Collect rest segments and per-bone world skinning matrices: M_skin = T_posed * T_rest^-1
    let mut segments = Vec::with_capacity(skin_bones.len());
    let mut skin_mats = Vec::with_capacity(skin_bones.len());
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);

    for &b in skin_bones {
        let (a, c) = bone_rest_segment(&rest, b);
        segments.push((a, c));
        min_p = min_p.min(a).min(c);
        max_p = max_p.max(a).max(c);

        let t_rest = Mat4::from_rotation_translation(rest.bone_rot(b), rest.bone_pos(b));
        let t_posed = Mat4::from_rotation_translation(skel.bone_rot(b), skel.bone_pos(b));
        skin_mats.push(t_posed * t_rest.inverse());
    }

    let center_rest = (min_p + max_p) * 0.5 + offset * skel.scale;
    let half_w = (size[0].clamp(0.05, 4.0) * skel.scale) * 0.5;
    let half_h = (size[1].clamp(0.05, 4.0) * skel.scale) * 0.5;

    let mut vertices = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    let mut indices = Vec::with_capacity((cols * rows * 6) as usize);

    for iy in 0..=rows {
        let v = iy as f32 / rows as f32; // 0 = top (+half_h), 1 = bottom (-half_h)
        let ly = (0.5 - v) * (half_h * 2.0);
        for ix in 0..=cols {
            let u = ix as f32 / cols as f32;
            let lx = (u - 0.5) * (half_w * 2.0);
            let p_rest = center_rest + Vec3::new(lx, ly, 0.0);

            let weights = compute_auto_weights(p_rest, &segments);
            let mut p_posed = Vec3::ZERO;
            let mut n_posed = Vec3::ZERO;
            for inf in weights {
                let m = skin_mats[inf.bone_idx];
                p_posed += m.transform_point3(p_rest) * inf.weight;
                n_posed += m.transform_vector3(Vec3::Z) * inf.weight;
            }
            let n = n_posed.normalize_or_zero();
            let n_arr = if n.length_squared() > 1e-6 {
                n.to_array()
            } else {
                [0.0, 0.0, 1.0]
            };
            vertices.push(Vertex {
                pos: p_posed.to_array(),
                normal: n_arr,
                smooth_normal: n_arr,
                uv: [u, v],
            });
        }
    }

    let stride = cols + 1;
    for iy in 0..rows {
        for ix in 0..cols {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    MeshData { vertices, indices }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::RigProportions;

    #[test]
    fn auto_weights_normalize_to_one_and_stay_within_max_influences() {
        let segs = [
            (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.5, 0.0)),
            (Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.0, 0.0)),
            (Vec3::new(0.5, 1.0, 0.0), Vec3::new(0.5, 0.5, 0.0)),
            (Vec3::new(-0.5, 1.0, 0.0), Vec3::new(-0.5, 0.5, 0.0)),
            (Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        ];
        for y in [0.05, 0.3, 0.5, 0.75, 0.98] {
            let w = compute_auto_weights(Vec3::new(0.04, y, 0.0), &segs);
            assert!(!w.is_empty() && w.len() <= MAX_INFLUENCES);
            let sum: f32 = w.iter().map(|i| i.weight).sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights must sum to 1, got {}", sum);
        }
    }

    #[test]
    fn skinned_25d_arm_bends_smoothly_along_90_degree_elbow() {
        let props = RigProportions::default();
        let rest_skel = WorldSkeleton::solve(&SkeletonPose::default(), props, 1.0);
        let mut bent_pose = SkeletonPose::default();
        bent_pose.set_euler(BoneId::ForeArmR, -1.45, 0.0, 0.0); // ~83° forward elbow bend
        let bent_skel = WorldSkeleton::solve(&bent_pose, props, 1.0);

        let bones = [BoneId::UpperArmR, BoneId::ForeArmR];
        let rest_mesh = build_skinned_attachment_mesh(&rest_skel, &bones, [0.16, 0.44], Vec3::ZERO, 4, 8);
        let bent_mesh = build_skinned_attachment_mesh(&bent_skel, &bones, [0.16, 0.44], Vec3::ZERO, 4, 8);

        assert_eq!(rest_mesh.vertices.len(), 45);
        // Top row (shoulder) stays essentially fixed; bottom row (wrist) swings forward (+Z)!
        let top_rest = Vec3::from_array(rest_mesh.vertices[2].pos);
        let top_bent = Vec3::from_array(bent_mesh.vertices[2].pos);
        let bot_rest = Vec3::from_array(rest_mesh.vertices[42].pos);
        let bot_bent = Vec3::from_array(bent_mesh.vertices[42].pos);

        assert!(top_rest.distance(top_bent) < 0.02, "shoulder vertices should stay anchored");
        assert!(
            bot_bent.z > bot_rest.z + 0.12,
            "wrist vertices should swing forward (+Z) with forearm: rest={:?} bent={:?}",
            bot_rest,
            bot_bent
        );
    }
}
