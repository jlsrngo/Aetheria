//! Bendy Bones (kernel parity K-RIG2): segmented cubic-Bezier spline
//! evaluation following Blender `BKE_pchan_bbone_spline_params_get` /
//! `BKE_pchan_bbone_handles_compute` / `BKE_pchan_bbone_spline_compute`
//! (`armature.cc` at the pinned revision), adapted to this crate's pose
//! model (`BoneWorldPose` skin matrices, identity rest frames). Segment
//! matrices live in bone space (origin at the head, +Y along the bone,
//! length `L`) exactly as in Blender; deformation of a rest point blends
//! adjacent segment deform matrices (position/quaternion/scale lerp —
//! Blender blends dual quaternions, documented deviation).
//!
//! Blender's separate non-uniform-scale correction (`scalemats` in
//! `make_bbone_spline_matrix`) is omitted: scale travels consistently
//! through the full pose matrix inverse used for bone-space conversion.

use super::skeleton::{mat3_to_quat, vec_roll_to_mat3, BoneWorldPose, RigBone, RigSkeleton};
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn mat4_lin(m: Mat4) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
        Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
        Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
    )
}

/// Maximum B-Bone segment count (Blender `MAX_BBONE_SUBDIV`).
pub const MAX_BBONE_SUBDIV: usize = 32;

/// How a B-Bone end handle is derived (Blender `BBONE_HANDLE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BBoneHandleType {
    /// Connected parent (prev) / connected child (next).
    #[default]
    Auto,
    /// Absolute pose position of the neighbor bone's head/tail.
    Absolute,
    /// Neighbor delta movement from rest, applied at this bone's head/tail.
    Relative,
    /// Neighbor direction direction-offset so its end meets this bone.
    Tangent,
}

/// Segment mapping mode (Blender `bbone_mapping_mode` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BBoneMappingMode {
    /// Cubic spline through the resolved handles (Blender default).
    #[default]
    Curved,
    /// Straight interpolation; curve offsets and neighbor handles ignored.
    Straight,
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_one_arr() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

/// Bendy Bone shaping settings (Blender `Bone` bbone fields; pose-channel
/// offsets are folded into these fields in this crate's single-struct bone
/// model). Handle-scale flag bits: `BBONE_HANDLE_SCALE_X=1`, `_Y=2`,
/// `_Z=4`, `_EASE=8` (values in `prev_flag`/`next_flag`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BBoneSettings {
    /// Segment count, clamped to `1..=32` at evaluation.
    #[serde(default = "default_one_i64")]
    pub segments: i64,
    #[serde(default)]
    pub mapping_mode: BBoneMappingMode,
    #[serde(default)]
    pub roll1: f32,
    #[serde(default)]
    pub roll2: f32,
    #[serde(default)]
    pub curve_in_x: f32,
    #[serde(default)]
    pub curve_in_z: f32,
    #[serde(default)]
    pub curve_out_x: f32,
    #[serde(default)]
    pub curve_out_z: f32,
    #[serde(default = "default_one_f32")]
    pub ease1: f32,
    #[serde(default = "default_one_f32")]
    pub ease2: f32,
    #[serde(default = "default_one_arr")]
    pub scale_in: [f32; 3],
    #[serde(default = "default_one_arr")]
    pub scale_out: [f32; 3],
    #[serde(default)]
    pub prev_type: BBoneHandleType,
    #[serde(default)]
    pub next_type: BBoneHandleType,
    #[serde(default)]
    pub prev_bone: Option<String>,
    #[serde(default)]
    pub next_bone: Option<String>,
    /// `BBONE_ADD_PARENT_END_ROLL`: add prev bone's end roll to roll1.
    #[serde(default)]
    pub add_parent_end_roll: bool,
    /// `BBONE_SCALE_EASING`: scale ease/curve offsets by end Y scales.
    #[serde(default)]
    pub scale_easing: bool,
    /// Handle scale inheritance bitflags from the prev bone (X=1,Y=2,Z=4,EASE=8).
    #[serde(default)]
    pub prev_flag: u8,
    /// Handle scale inheritance bitflags from the next bone.
    #[serde(default)]
    pub next_flag: u8,
}

fn default_one_i64() -> i64 {
    1
}

impl Default for BBoneSettings {
    fn default() -> Self {
        Self {
            segments: 1,
            mapping_mode: BBoneMappingMode::Curved,
            roll1: 0.0,
            roll2: 0.0,
            curve_in_x: 0.0,
            curve_in_z: 0.0,
            curve_out_x: 0.0,
            curve_out_z: 0.0,
            ease1: 1.0,
            ease2: 1.0,
            scale_in: [1.0, 1.0, 1.0],
            scale_out: [1.0, 1.0, 1.0],
            prev_type: BBoneHandleType::Auto,
            next_type: BBoneHandleType::Auto,
            prev_bone: None,
            next_bone: None,
            add_parent_end_roll: false,
            scale_easing: false,
            prev_flag: 0,
            next_flag: 0,
        }
    }
}

/// Segment matrices (bone space) for rest and pose: `segments + 1`
/// deform matrices at spline sample points (Blender `for_deform` layout).
#[derive(Debug, Clone)]
pub struct BBoneSegmentSet {
    pub segments: usize,
    pub rest: Vec<Mat4>,
    pub pose: Vec<Mat4>,
}

fn cubic_tangent_factor_circle(tan_l: Vec3, tan_r: Vec3) -> f32 {
    let dot = tan_l.dot(tan_r);
    if dot > 1.0 - 1e-5 {
        return (1.0 / 3.0) * 0.75;
    }
    if dot < -1.0 + 1e-5 {
        return 0.5;
    }
    let angle = dot.clamp(-1.0, 1.0).acos() / 2.0;
    let (s, c) = angle.sin_cos();
    ((1.0 - c) / (s * 2.0)) / s
}

fn eval_cubic_bezier(ctrl: [Vec3; 4], t: f32) -> (Vec3, Vec3) {
    let l1 = [
        ctrl[0].lerp(ctrl[1], t),
        ctrl[1].lerp(ctrl[2], t),
        ctrl[2].lerp(ctrl[3], t),
    ];
    let l2 = [l1[0].lerp(l1[1], t), l1[1].lerp(l1[2], t)];
    let tangent = l2[1] - l2[0];
    (l2[0] + tangent * t, tangent)
}

/// Port of Blender `equalize_cubic_bezier` (temp samples = 32).
fn equalize_cubic_bezier(ctrl: [Vec3; 4], final_segments: usize, scales: &[f32]) -> Vec<f32> {
    const TEMP: usize = 32;
    let mut pdist = vec![0.0f32; TEMP + 1];
    let mut prev = eval_cubic_bezier(ctrl, 0.0).0;
    for i in 1..=TEMP {
        let p = eval_cubic_bezier(ctrl, i as f32 / TEMP as f32).0;
        pdist[i] = pdist[i - 1] + (p - prev).length();
        prev = p;
    }
    let total_scale: f32 = scales.iter().sum();
    let dist_step = if total_scale > 1e-12 {
        pdist[TEMP] / total_scale
    } else {
        0.0
    };
    let mut out = vec![0.0f32; final_segments + 1];
    let mut dist = 0.0f32;
    let mut nr = 1usize;
    for i in 1..=final_segments {
        dist += scales[i - 1] * dist_step;
        while nr < TEMP && dist >= pdist[nr] {
            nr += 1;
        }
        let denom = (pdist[nr] - pdist[nr - 1]).max(1e-12);
        let fac = (pdist[nr] - dist) / denom;
        out[i] = (nr as f32 - fac) / TEMP as f32;
    }
    out[final_segments] = 1.0;
    out
}

fn ease_handle_axis(deriv1: Vec3, deriv2: Vec3) -> Vec3 {
    const GAP: f32 = 0.1;
    let len2 = deriv2.length_squared();
    if len2 == 0.0 {
        return deriv1;
    }
    let len1 = deriv1.length_squared();
    let ratio = len1 / len2;
    if ratio < GAP * GAP {
        deriv1 + deriv2 * (GAP - ratio.sqrt())
    } else {
        deriv1
    }
}

fn make_spline_matrix(pos: Vec3, axis: Vec3, roll: f32, scalex: f32, scalez: f32) -> Mat4 {
    let m = vec_roll_to_mat3(axis, roll);
    let scaled = Mat3::from_cols(m.col(0) * scalex, m.col(1), m.col(2) * scalez);
    Mat4::from_cols(
        scaled.col(0).extend(0.0),
        scaled.col(1).extend(0.0),
        scaled.col(2).extend(0.0),
        pos.extend(1.0),
    )
}

fn quat_twist_about(q: Quat, axis: Vec3) -> f32 {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    let (x, y, z, w) = if w < 0.0 { (-x, -y, -z, -w) } else { (x, y, z, w) };
    2.0 * (x * axis.x + y * axis.y + z * axis.z).atan2(w)
}

/// Roll of `mat` relative to direction `dir` (Blender `mat3_vec_to_roll`).
fn mat_vec_to_roll(mat: Mat3, dir: Vec3) -> f32 {
    let vecmat = vec_roll_to_mat3(dir, 0.0);
    let rollmat = vecmat.inverse() * mat;
    let q = mat3_to_quat(rollmat);
    quat_twist_about(q, dir)
}

struct SplineParams {
    length: f32,
    use_prev: bool,
    use_next: bool,
    prev_h: Vec3,
    next_h: Vec3,
    prev_mat: Mat3,
    next_mat: Mat3,
    prev_bbone: bool,
    next_bbone: bool,
    ease1: f32,
    ease2: f32,
    roll1: f32,
    roll2: f32,
    curve_in_x: f32,
    curve_in_z: f32,
    curve_out_x: f32,
    curve_out_z: f32,
    scale_in: [f32; 3],
    scale_out: [f32; 3],
}

fn rest_bone_mat(bone: &RigBone) -> Mat4 {
    Mat4::from_translation(bone.head) * Mat4::from_quat(bone.rest_orientation())
}

fn pose_bone_mat(bone: &RigBone, pose: &BoneWorldPose) -> Mat4 {
    pose.skin_mat * Mat4::from_translation(bone.head)
}

fn resolve_prev_bone(skel: &RigSkeleton, bone: &RigBone, s: &BBoneSettings) -> Option<String> {
    match s.prev_type {
        BBoneHandleType::Auto => {
            if bone.connected {
                bone.parent.clone()
            } else {
                None
            }
        }
        _ => s
            .prev_bone
            .clone()
            .filter(|id| skel.bones.contains_key(id)),
    }
}

fn resolve_next_bone(skel: &RigSkeleton, bone: &RigBone, s: &BBoneSettings) -> Option<String> {
    match s.next_type {
        BBoneHandleType::Auto => skel
            .bones
            .values()
            .filter(|b| b.parent.as_deref() == Some(bone.id.as_str()) && b.connected)
            .map(|b| b.id.clone())
            .min(),
        _ => s
            .next_bone
            .clone()
            .filter(|id| skel.bones.contains_key(id)),
    }
}

fn spline_params(
    skel: &RigSkeleton,
    bone: &RigBone,
    settings: &BBoneSettings,
    poses: &BTreeMap<String, BoneWorldPose>,
    rest: bool,
) -> SplineParams {
    let length = bone.length();
    let pose_of = |id: &str| poses.get(id);
    let bone_mat = if rest {
        rest_bone_mat(bone)
    } else {
        match pose_of(&bone.id) {
            Some(p) => pose_bone_mat(bone, p),
            None => rest_bone_mat(bone),
        }
    };
    let imat = bone_mat.inverse();
    let to_bone_space = |p: Vec3| imat.transform_point3(p);

    let mut params = SplineParams {
        length,
        use_prev: false,
        use_next: false,
        prev_h: Vec3::ZERO,
        next_h: Vec3::new(0.0, length, 0.0),
        prev_mat: Mat3::IDENTITY,
        next_mat: Mat3::IDENTITY,
        prev_bbone: false,
        next_bbone: false,
        ease1: settings.ease1,
        ease2: settings.ease2,
        roll1: settings.roll1,
        roll2: settings.roll2,
        curve_in_x: settings.curve_in_x,
        curve_in_z: settings.curve_in_z,
        curve_out_x: settings.curve_out_x,
        curve_out_z: settings.curve_out_z,
        scale_in: settings.scale_in,
        scale_out: settings.scale_out,
    };

    let straight = settings.mapping_mode == BBoneMappingMode::Straight;
    let prev_id = resolve_prev_bone(skel, bone, settings);
    let next_id = resolve_next_bone(skel, bone, settings);

    if let Some(prev_id) = &prev_id {
        if let Some(prev_bone) = skel.bones.get(prev_id) {
            params.use_prev = true;
            let prev_pose = pose_of(prev_id);
            let head_at = |rest_pose: bool| -> Vec3 {
                if rest_pose {
                    prev_bone.head
                } else {
                    prev_pose.map(|p| p.world_head).unwrap_or(prev_bone.head)
                }
            };
            params.prev_bbone = prev_bone
                .bbone
                .as_ref()
                .is_some_and(|b| b.segments > 1);
            let h1w = match settings.prev_type {
                BBoneHandleType::Relative => {
                    if rest {
                        params.prev_h = Vec3::ZERO;
                        None
                    } else {
                        let delta = head_at(false) - prev_bone.head;
                        let cur_head = pose_of(&bone.id)
                            .map(|p| p.world_head)
                            .unwrap_or(bone.head);
                        Some(cur_head - delta)
                    }
                }
                BBoneHandleType::Tangent => {
                    let delta = if rest {
                        prev_bone.tail - prev_bone.head
                    } else {
                        let pp = prev_pose;
                        let (ph, pt) = match pp {
                            Some(p) => (p.world_head, p.world_tail),
                            None => (prev_bone.head, prev_bone.tail),
                        };
                        pt - ph
                    };
                    let cur_head = if rest {
                        bone.head
                    } else {
                        pose_of(&bone.id).map(|p| p.world_head).unwrap_or(bone.head)
                    };
                    Some(cur_head - delta)
                }
                _ => Some(head_at(rest)),
            };
            if let Some(h) = h1w {
                params.prev_h = to_bone_space(h);
            }
            if !params.prev_bbone {
                let pm = if rest {
                    rest_bone_mat(prev_bone)
                } else {
                    match prev_pose {
                        Some(p) => pose_bone_mat(prev_bone, p),
                        None => rest_bone_mat(prev_bone),
                    }
                };
                params.prev_mat = mat4_lin(imat) * mat4_lin(pm);
            }
        }
    }

    if let Some(next_id) = &next_id {
        if let Some(next_bone) = skel.bones.get(next_id) {
            params.use_next = true;
            let next_pose = pose_of(next_id);
            params.next_bbone = next_bone
                .bbone
                .as_ref()
                .is_some_and(|b| b.segments > 1);
            let tail_pose = if rest {
                next_bone.tail
            } else {
                next_pose.map(|p| p.world_tail).unwrap_or(next_bone.tail)
            };
            params.next_mat = {
                let nm = if rest {
                    rest_bone_mat(next_bone)
                } else {
                    match next_pose {
                        Some(p) => pose_bone_mat(next_bone, p),
                        None => rest_bone_mat(next_bone),
                    }
                };
                mat4_lin(imat) * mat4_lin(nm)
            };
            let h2w = match settings.next_type {
                BBoneHandleType::Relative => {
                    if rest {
                        params.next_h = Vec3::new(0.0, length, 0.0);
                        None
                    } else {
                        let delta = head_at_of(next_bone, next_pose, false) - next_bone.head;
                        let cur_tail = pose_of(&bone.id)
                            .map(|p| p.world_tail)
                            .unwrap_or(bone.tail);
                        Some(cur_tail + delta)
                    }
                }
                BBoneHandleType::Tangent => {
                    let delta = if rest {
                        next_bone.tail - next_bone.head
                    } else {
                        let (ph, pt) = match next_pose {
                            Some(p) => (p.world_head, p.world_tail),
                            None => (next_bone.head, next_bone.tail),
                        };
                        pt - ph
                    };
                    let cur_tail = if rest {
                        bone.tail
                    } else {
                        pose_of(&bone.id).map(|p| p.world_tail).unwrap_or(bone.tail)
                    };
                    Some(cur_tail + delta)
                }
                _ => Some(tail_pose),
            };
            if let Some(h) = h2w {
                params.next_h = to_bone_space(h);
            }
        }
    }

    if settings.add_parent_end_roll {
        if let Some(prev_id) = &prev_id {
            if let Some(pb) = skel.bones.get(prev_id) {
                if let Some(ps) = &pb.bbone {
                    params.roll1 += ps.roll2;
                }
            }
        }
    }

    // Handle-scale inheritance from neighbor bone local scales (Blender
    // applies pose-relative sizes; the bone-local scale is the available
    // counterpart in this crate's model — documented approximation).
    let scale_of = |id: &Option<String>| -> Vec3 {
        id.as_ref()
            .and_then(|i| skel.bones.get(i))
            .map(|b| b.scale)
            .unwrap_or(Vec3::ONE)
    };
    if !rest {
        let ps = scale_of(&prev_id);
        let ns = scale_of(&next_id);
        if settings.prev_flag & 1 != 0 {
            params.scale_in[0] *= ps.x;
        }
        if settings.prev_flag & 2 != 0 {
            params.scale_in[1] *= ps.y;
        }
        if settings.prev_flag & 4 != 0 {
            params.scale_in[2] *= ps.z;
        }
        if settings.prev_flag & 8 != 0 {
            params.ease1 *= ps.y;
            params.curve_in_x *= ps.y;
            params.curve_in_z *= ps.y;
        }
        if settings.next_flag & 1 != 0 {
            params.scale_out[0] *= ns.x;
        }
        if settings.next_flag & 2 != 0 {
            params.scale_out[1] *= ns.y;
        }
        if settings.next_flag & 4 != 0 {
            params.scale_out[2] *= ns.z;
        }
        if settings.next_flag & 8 != 0 {
            params.ease2 *= ns.y;
            params.curve_out_x *= ns.y;
            params.curve_out_z *= ns.y;
        }
    }

    if settings.scale_easing {
        params.ease1 *= params.scale_in[1];
        params.curve_in_x *= params.scale_in[1];
        params.curve_in_z *= params.scale_in[1];
        params.ease2 *= params.scale_out[1];
        params.curve_out_x *= params.scale_out[1];
        params.curve_out_z *= params.scale_out[1];
    }

    if straight {
        params.use_prev = false;
        params.use_next = false;
        params.ease1 = 0.0;
        params.ease2 = 0.0;
        params.curve_in_x = 0.0;
        params.curve_in_z = 0.0;
        params.curve_out_x = 0.0;
        params.curve_out_z = 0.0;
    }
    params
}

fn head_at_of(bone: &RigBone, pose: Option<&BoneWorldPose>, rest: bool) -> Vec3 {
    if rest {
        bone.head
    } else {
        pose.map(|p| p.world_head).unwrap_or(bone.head)
    }
}

fn handles_compute(params: &SplineParams) -> ([Vec3; 4], f32, f32) {
    let length = params.length;
    let epsilon = 1e-5 * length;
    let (mut h1, mut roll1) = (Vec3::new(0.0, 1.0, 0.0), 0.0f32);
    if params.use_prev {
        h1 = params.prev_h;
        if params.prev_bbone {
            h1.y -= length;
        }
        if h1.length() < epsilon {
            h1 = Vec3::new(0.0, -1.0, 0.0);
        } else {
            h1 = h1.normalize();
        }
        h1 = -h1;
        if !params.prev_bbone {
            roll1 = mat_vec_to_roll(params.prev_mat, h1);
        }
    }
    let (mut h2, mut roll2) = (Vec3::new(0.0, 1.0, 0.0), 0.0f32);
    if params.use_next {
        h2 = params.next_h;
        if !params.next_bbone {
            h2.y -= length;
        }
        if h2.length() < epsilon {
            h2 = Vec3::new(0.0, 1.0, 0.0);
        } else {
            h2 = h2.normalize();
        }
        roll2 = mat_vec_to_roll(params.next_mat, h2);
    }
    let circle_factor = length * (cubic_tangent_factor_circle(h1, h2) / 0.75);
    h1 *= params.ease1 * circle_factor;
    h2 *= -params.ease2 * circle_factor;
    roll1 += params.roll1;
    roll2 += params.roll2;
    h1.x += params.curve_in_x;
    h1.z += params.curve_in_z;
    h2.x += params.curve_out_x;
    h2.z += params.curve_out_z;
    (
        [
            Vec3::ZERO,
            h1,
            Vec3::new(0.0, length, 0.0) + h2,
            Vec3::new(0.0, length, 0.0),
        ],
        roll1,
        roll2,
    )
}

fn spline_segment_matrices(params: &SplineParams, segments: usize) -> Vec<Mat4> {
    let (ctrl, roll1, roll2) = handles_compute(params);
    let segs = segments;
    let mut scales = vec![1.0f32; segs];
    if segs > 1 {
        let ls_in = params.scale_in[1].max(0.0001).ln();
        let ls_out = params.scale_out[1].max(0.0001).ln();
        for (i, s) in scales.iter_mut().enumerate() {
            let fac = i as f32 / (segs - 1) as f32;
            *s = (ls_in + (ls_out - ls_in) * fac).exp();
        }
    }
    let points = equalize_cubic_bezier(ctrl, segs, &scales);
    let deriv1: Vec<Vec3> = (0..3).map(|i| ctrl[i + 1] - ctrl[i]).collect();
    let deriv2: Vec<Vec3> = (0..2).map(|i| deriv1[i + 1] - deriv1[i]).collect();
    let mut out = Vec::with_capacity(segs + 1);
    out.push(make_spline_matrix(
        ctrl[0],
        ease_handle_axis(deriv1[0], deriv2[0]),
        roll1,
        params.scale_in[0],
        params.scale_in[2],
    ));
    for a in 1..segs {
        let (pos, tangent) = eval_cubic_bezier(ctrl, points[a]);
        let fac = a as f32 / segs as f32;
        let roll = roll1 + (roll2 - roll1) * fac;
        let sx = params.scale_in[0] + (params.scale_out[0] - params.scale_in[0]) * fac;
        let sz = params.scale_in[2] + (params.scale_out[2] - params.scale_in[2]) * fac;
        out.push(make_spline_matrix(pos, tangent, roll, sx, sz));
    }
    out.push(make_spline_matrix(
        ctrl[3],
        ease_handle_axis(deriv1[2], -deriv2[1]),
        roll2,
        params.scale_out[0],
        params.scale_out[2],
    ));
    out
}

/// Computes rest and pose B-Bone segment matrices (bone space) for a bone
/// with `BBoneSettings` (segments >= 2). `poses` comes from
/// `RigSkeleton::evaluate_world_poses`.
pub fn compute_bbone_segments(
    skeleton: &RigSkeleton,
    bone_id: &str,
    poses: &BTreeMap<String, BoneWorldPose>,
) -> Result<BBoneSegmentSet, String> {
    let bone = skeleton
        .bones
        .get(bone_id)
        .ok_or_else(|| format!("[CHECK] bbone: bone '{bone_id}' does not exist"))?;
    let Some(settings) = &bone.bbone else {
        return Err(format!(
            "[CHECK] bbone: bone '{bone_id}' has no BBoneSettings"
        ));
    };
    let segments = (settings.segments as usize).clamp(1, MAX_BBONE_SUBDIV);
    if segments < 2 {
        return Err(format!(
            "[CHECK] bbone: bone '{bone_id}' segments={segments} is not bendy (needs >= 2)"
        ));
    }
    let rest_params = spline_params(skeleton, bone, settings, poses, true);
    let pose_params = spline_params(skeleton, bone, settings, poses, false);
    Ok(BBoneSegmentSet {
        segments,
        rest: spline_segment_matrices(&rest_params, segments),
        pose: spline_segment_matrices(&pose_params, segments),
    })
}

/// Deforms a rest-space point by blended B-Bone segment deform matrices
/// (adjacent segment matrices blended by bone-space Y fraction; Blender
/// blends dual quaternions — here rotation/translation/scale are
/// lerped/slerped, documented deviation).
pub fn deform_point_bbone(
    bone: &RigBone,
    set: &BBoneSegmentSet,
    pose: &BoneWorldPose,
    rest_point: Vec3,
) -> Vec3 {
    let rest_bone_mat = rest_bone_mat(bone);
    let inv_rest = rest_bone_mat.inverse();
    let local = inv_rest.transform_point3(rest_point);
    let length = bone.length().max(1e-9);
    let f = (local.y / length).clamp(0.0, 1.0) * set.segments as f32;
    let i0 = (f.floor() as usize).min(set.segments - 1);
    let frac = (f - i0 as f32).clamp(0.0, 1.0);
    let deform_at = |i: usize| set.pose[i] * set.rest[i].inverse();
    let bent = if frac <= 1e-6 || set.segments < 2 {
        deform_at(i0.min(set.segments)).transform_point3(local)
    } else {
        let (m0, m1) = (deform_at(i0), deform_at(i0 + 1));
        m0.transform_point3(local).lerp(m1.transform_point3(local), frac)
    };
    // Bone-space posed point -> world through the bone's pose matrix.
    pose_bone_mat(bone, pose).transform_point3(bent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::InheritScaleMode;
    use std::collections::BTreeMap;

    fn chain() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        let mut parent = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        parent.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let mut child = RigBone::new(
            "c",
            Some("p".into()),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        );
        child.connected = true;
        child.bbone = Some(BBoneSettings {
            segments: 4,
            ..Default::default()
        });
        skel.add_bone(parent).unwrap();
        skel.add_bone(child).unwrap();
        skel
    }

    #[test]
    fn straight_bbone_rest_and_pose_identity() {
        let mut skel = chain();
        skel.bones.get_mut("p").unwrap().local_rot = Quat::IDENTITY;
        let poses = skel.evaluate_world_poses().unwrap();
        let bone = skel.bones["c"].clone();
        let set = compute_bbone_segments(&skel, "c", &poses).unwrap();
        assert_eq!(set.rest.len(), 5);
        assert_eq!(set.pose.len(), 5);
        for (i, m) in set.rest.iter().enumerate() {
            assert!((m.transform_point3(Vec3::ZERO) - Vec3::new(0.0, i as f32 * 0.25, 0.0)).length() < 1e-5);
        }
        // Unposed chain: deform is identity on the bone axis.
        let p = deform_point_bbone(&bone, &set, &poses["c"], Vec3::new(0.0, 1.5, 0.0));
        assert!((p - Vec3::new(0.0, 1.5, 0.0)).length() < 1e-4, "identity deform {p:?}");
        let _ = InheritScaleMode::Full;
    }

    #[test]
    fn bent_bbone_follows_parent_rotation() {
        // Parent rotates +90° about Z; child counter-rotates -90° locally,
        // so the joint bends relative in bone space (a rigid whole-chain
        // rotation alone correctly produces no spline bend).
        let mut skel = chain();
        skel.bones.get_mut("c").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, -std::f32::consts::FRAC_PI_2);
        let poses = skel.evaluate_world_poses().unwrap();
        let bone = skel.bones["c"].clone();
        let set = compute_bbone_segments(&skel, "c", &poses).unwrap();
        // Pose spline bends in bone space toward the previous bone's head.
        let mid = set.pose[2].transform_point3(Vec3::ZERO);
        assert!(mid.x < -0.05, "pose spline should bend in bone space, mid={mid:?}");
        // World midpoint: head at (-1,0,0), bone pointing +Y again.
        let p = deform_point_bbone(&bone, &set, &poses["c"], Vec3::new(0.0, 1.5, 0.0));
        assert!(p.x < -0.7 && (p.y - 0.5).abs() < 0.35, "bent midpoint {p:?}");
    }

    #[test]
    fn bbone_curve_offset_ease_scale_and_roll() {
        let mut skel = chain();
        {
            let b = skel.bones.get_mut("c").unwrap();
            b.local_pos = Vec3::ZERO;
            let s = b.bbone.as_mut().unwrap();
            s.curve_in_x = 0.5;
            s.scale_in = [2.0, 1.0, 2.0];
            s.scale_out = [1.0, 1.0, 1.0];
            s.roll1 = 0.0;
            s.roll2 = std::f32::consts::FRAC_PI_2;
        }
        skel.bones.get_mut("p").unwrap().local_rot = Quat::IDENTITY;
        let poses = skel.evaluate_world_poses().unwrap();
        let set = compute_bbone_segments(&skel, "c", &poses).unwrap();
        // Rest spline bulges +X from the curve offset (in bone space).
        let mid_rest = set.rest[2].transform_point3(Vec3::ZERO);
        assert!(mid_rest.x > 0.05, "rest curve offset bulge {mid_rest:?}");
        // Scale taper: first segment X column length ~2, last ~1.
        assert!((set.rest[0].col(0).truncate().length() - 2.0).abs() < 1e-4);
        assert!((set.rest[4].col(0).truncate().length() - 1.0).abs() < 1e-4);
        // Roll interpolation: last segment twists X toward -Z (RotY 90°).
        let last_x = set.rest[4].col(0).normalize();
        assert!(last_x.z < -0.99, "roll2=90deg maps X to -Z, got {last_x:?}");
    }

    #[test]
    fn bbone_validation_errors() {
        let skel = chain();
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(compute_bbone_segments(&skel, "nope", &poses).is_err());
        let mut skel2 = chain();
        skel2.bones.get_mut("c").unwrap().bbone = None;
        let poses2 = skel2.evaluate_world_poses().unwrap();
        let err = compute_bbone_segments(&skel2, "c", &poses2).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }
}
