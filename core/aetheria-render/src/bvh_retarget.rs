//! Modular BVH import-layer retargeting: XSens/100STYLE & CMU joint mapping,
//! full-skeleton BVH FK, leg-proportion scaling, T-pose frame-0 skip, C1 stance
//! contact pinning, reach-safe pelvis grounding, and Catmull-Rom sampling.

use crate::bvh::{map_bvh_joint_to_bone, BvhChannel, BvhClip, BvhJoint};
use crate::motion_path::catmull_rom;
use crate::skeleton::{BoneId, FootIkTarget, RigProportions, SkeletonPose, BONE_COUNT};
use glam::{Quat, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BvhSkeletonKind {
    Standard,
    XSens100Style,
}

#[derive(Debug, Clone)]
pub(crate) struct BvhGroundedFrame {
    pub hips_pos: Vec3,
    pub target_l: Vec3,
    pub target_r: Vec3,
    pub local_rot: [Quat; BONE_COUNT],
}

#[derive(Debug, Clone)]
pub(crate) struct BvhGroundedPlan {
    pub frame_time: f32,
    pub pelvis_height_scaled: f32,
    pub ankle_height_scaled: f32,
    pub frames: Vec<BvhGroundedFrame>,
}

fn norm_joint_name(raw: &str) -> String {
    raw.trim()
        .rsplit(':')
        .next()
        .unwrap_or(raw)
        .to_ascii_lowercase()
        .replace(['-', ' '], "_")
}

/// Detects BVH naming convention across the whole joint list and maps each joint to `BoneId`.
pub fn resolve_bvh_joint_map(raw_names: &[String]) -> (BvhSkeletonKind, Vec<Option<BoneId>>) {
    let norms: Vec<String> = raw_names.iter().map(|s| norm_joint_name(s)).collect();
    let has_collar = norms
        .iter()
        .any(|n| n == "leftcollar" || n == "rightcollar");
    let has_xsens_legs = norms.iter().any(|n| n == "lefthip")
        && norms.iter().any(|n| n == "leftknee")
        && norms.iter().any(|n| n == "leftankle");
    if has_collar || has_xsens_legs {
        let mapped = norms
            .iter()
            .map(|n| match n.as_str() {
                "hips" | "pelvis" | "root" => Some(BoneId::Pelvis),
                "chest" => Some(BoneId::SpineLower),
                "chest2" | "chest3" | "chest4" => Some(BoneId::SpineUpper),
                "neck" => Some(BoneId::Neck),
                "head" => Some(BoneId::Head),
                "leftcollar" => Some(BoneId::ClavicleL),
                "leftshoulder" => Some(BoneId::UpperArmL),
                "leftelbow" => Some(BoneId::ForeArmL),
                "leftwrist" => Some(BoneId::HandL),
                "rightcollar" => Some(BoneId::ClavicleR),
                "rightshoulder" => Some(BoneId::UpperArmR),
                "rightelbow" => Some(BoneId::ForeArmR),
                "rightwrist" => Some(BoneId::HandR),
                "lefthip" => Some(BoneId::ThighL),
                "leftknee" => Some(BoneId::ShinL),
                "leftankle" => Some(BoneId::FootL),
                "lefttoe" => Some(BoneId::ToeL),
                "righthip" => Some(BoneId::ThighR),
                "rightknee" => Some(BoneId::ShinR),
                "rightankle" => Some(BoneId::FootR),
                "righttoe" => Some(BoneId::ToeR),
                _ => None,
            })
            .collect();
        (BvhSkeletonKind::XSens100Style, mapped)
    } else {
        let mapped = raw_names.iter().map(|n| map_bvh_joint_to_bone(n)).collect();
        (BvhSkeletonKind::Standard, mapped)
    }
}

fn eval_joint_channels(row: &[f32], j: &BvhJoint) -> (Option<Vec3>, Quat) {
    let mut pos = Vec3::ZERO;
    let mut has_pos = false;
    let mut q = Quat::IDENTITY;
    for (ci, &ch) in j.channels.iter().enumerate() {
        let val = row.get(j.channel_start + ci).copied().unwrap_or(0.0);
        match ch {
            BvhChannel::Xpos => {
                pos.x = val;
                has_pos = true;
            }
            BvhChannel::Ypos => {
                pos.y = val;
                has_pos = true;
            }
            BvhChannel::Zpos => {
                pos.z = val;
                has_pos = true;
            }
            BvhChannel::Xrot => q *= Quat::from_rotation_x(val.to_radians()),
            BvhChannel::Yrot => q *= Quat::from_rotation_y(val.to_radians()),
            BvhChannel::Zrot => q *= Quat::from_rotation_z(val.to_radians()),
        }
    }
    (if has_pos { Some(pos) } else { None }, q.normalize())
}

fn eval_fk_frame(joints: &[BvhJoint], row: Option<&[f32]>) -> (Vec<Vec3>, Vec<Quat>, Vec<Quat>) {
    let n = joints.len();
    let mut w_pos = vec![Vec3::ZERO; n];
    let mut w_rot = vec![Quat::IDENTITY; n];
    let mut l_rot = vec![Quat::IDENTITY; n];
    for (i, j) in joints.iter().enumerate() {
        let (pos_opt, q) = match row {
            Some(r) => eval_joint_channels(r, j),
            None => (None, Quat::IDENTITY),
        };
        l_rot[i] = q;
        match j.parent {
            None => {
                w_pos[i] = pos_opt.unwrap_or(j.offset);
                w_rot[i] = q;
            }
            Some(p) if p < i => {
                w_pos[i] = w_pos[p] + w_rot[p] * (j.offset + pos_opt.unwrap_or(Vec3::ZERO));
                w_rot[i] = (w_rot[p] * q).normalize();
            }
            _ => {
                w_pos[i] = j.offset + pos_opt.unwrap_or(Vec3::ZERO);
                w_rot[i] = q;
            }
        }
    }
    (w_pos, w_rot, l_rot)
}

fn quat_angle_deg(a: Quat, b: Quat) -> f32 {
    2.0 * a
        .normalize()
        .dot(b.normalize())
        .abs()
        .clamp(0.0, 1.0)
        .acos()
        .to_degrees()
}

/// Detects synthetic Frame-0 T-pose (e.g. CMU cgspeed 2010) by large f0->f1 snap vs smooth f1->f2.
pub fn detect_leading_tpose_frame(clip: &BvhClip) -> usize {
    if clip.frames.len() < 4 {
        return 0;
    }
    let (mut max_01, mut max_12) = (0.0f32, 0.0f32);
    for j in &clip.joints {
        if j.mapped_bone.is_none() {
            continue;
        }
        let (_, q0) = eval_joint_channels(&clip.frames[0], j);
        let (_, q1) = eval_joint_channels(&clip.frames[1], j);
        let (_, q2) = eval_joint_channels(&clip.frames[2], j);
        max_01 = max_01.max(quat_angle_deg(q0, q1));
        max_12 = max_12.max(quat_angle_deg(q1, q2));
    }
    if max_01 > 40.0 && max_12 < 20.0 {
        1
    } else {
        0
    }
}

fn mirror_vec3(v: Vec3, mx: bool) -> Vec3 {
    if mx {
        Vec3::new(-v.x, v.y, v.z)
    } else {
        v
    }
}

fn mirror_quat(q: Quat, mx: bool) -> Quat {
    if mx {
        Quat::from_xyzw(q.x, -q.y, -q.z, q.w).normalize()
    } else {
        q.normalize()
    }
}

fn find_bone_idx(joints: &[BvhJoint], bone: BoneId) -> Option<usize> {
    joints.iter().position(|j| j.mapped_bone == Some(bone))
}

fn percentile_f32(vals: &[f32], p: f32) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let idx = ((s.len() - 1) as f32 * p.clamp(0.0, 1.0)).round() as usize;
    s[idx.min(s.len() - 1)]
}

fn horiz_speeds(pts: &[Vec3], dt: f32) -> Vec<f32> {
    let n = pts.len();
    let mut out = vec![0.0f32; n];
    for i in 0..n {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let span = ((i + 1).min(n - 1) - i.saturating_sub(1)).max(1) as f32 * dt;
        out[i] = Vec3::new(b.x - a.x, 0.0, b.z - a.z).length() / span.max(1e-4);
    }
    out
}

fn clean_stance_mask(mask: &mut [bool], dt: f32) {
    let n = mask.len();
    let max_gap = (0.06 / dt).round().max(1.0) as usize;
    let min_run = (0.08 / dt).round().max(2.0) as usize;
    // 1. Drop short internal contact flickers FIRST so gap-fill never bridges onto a 1-frame noise glitch.
    let mut i = 0;
    while i < n {
        if mask[i] {
            let s = i;
            while i < n && mask[i] {
                i += 1;
            }
            if (i - s) < min_run && s > 0 && i < n {
                for m in mask.iter_mut().take(i).skip(s) {
                    *m = false;
                }
            }
        } else {
            i += 1;
        }
    }
    // 2. Close tiny false air gaps inside an ongoing stance.
    i = 0;
    while i < n {
        if !mask[i] {
            let s = i;
            while i < n && !mask[i] {
                i += 1;
            }
            if s > 0 && i < n && (i - s) <= max_gap {
                for m in mask.iter_mut().take(i).skip(s) {
                    *m = true;
                }
            }
        } else {
            i += 1;
        }
    }
}

/// Schmitt-trigger contact hysteresis mask: enters on strict height/speed thresholds
/// and stays planted until exit thresholds are exceeded.
fn hysteresis_stance_mask(
    pts: &[Vec3],
    speeds: &[f32],
    floor_y: f32,
    h_enter: f32,
    h_exit: f32,
    v_enter: f32,
    v_exit: f32,
    dt: f32,
) -> Vec<bool> {
    let n = pts.len().min(speeds.len());
    let mut mask = vec![false; n];
    let mut planted = false;
    for i in 0..n {
        let h = pts[i].y - floor_y;
        let v = speeds[i];
        planted = if planted {
            h <= h_exit && v <= v_exit
        } else {
            h <= h_enter && v <= v_enter
        };
        mask[i] = planted;
    }
    clean_stance_mask(&mut mask, dt);
    mask
}

/// Binary stance-edge blend weights (`1.0` inside mask, smoothstep C2 ramp over boundary).
fn contact_blend_weights(mask: &[bool], dt: f32) -> Vec<f32> {
    let n = mask.len();
    let mut weights: Vec<f32> = mask.iter().map(|&m| if m { 1.0 } else { 0.0 }).collect();
    let ramp = (0.14 / dt).round().clamp(2.0, 20.0) as usize;
    let mut prev_end: Option<usize> = None;
    let mut i = 0;
    while i < n {
        if mask[i] {
            let start = i;
            while i < n && mask[i] {
                i += 1;
            }
            // Fade into contact `[start - ramp .. start)`
            let lo = prev_end.map(|pe| pe).unwrap_or(0);
            let fade_in = ramp.min(start.saturating_sub(lo));
            for k in 0..fade_in {
                let idx = start - 1 - k;
                let u = 1.0 - (k + 1) as f32 / (fade_in + 1) as f32;
                weights[idx] = weights[idx].max(smoothstep_c2(u));
            }
            prev_end = Some(i);
            // Fade out from `[i .. i + ramp)`
            let fade_out = ramp.min(n - i);
            for k in 0..fade_out {
                let idx = i + k;
                if mask[idx] {
                    break;
                }
                let u = 1.0 - (k + 1) as f32 / (fade_out + 1) as f32;
                weights[idx] = weights[idx].max(smoothstep_c2(u));
            }
        } else {
            i += 1;
        }
    }
    weights
}

fn project_ball(p: Vec3, center: Vec3, radius: f32) -> Vec3 {
    let d = p - center;
    let len = d.length();
    if len <= radius || len < 1e-6 {
        p
    } else {
        center + d * (radius / len)
    }
}

/// Computes the minimal 3D hip translation keeping all planted leg targets within reach.
/// Uses closed-form equal shortfall when disjoint and Dykstra 2-ball projection when intersecting.
pub(crate) fn hip_reach_delta_two_balls(constraints: &[(Vec3, f32)]) -> Vec3 {
    let balls: Vec<(Vec3, f32)> = constraints
        .iter()
        .copied()
        .filter(|&(_, r)| r > 1e-5)
        .collect();
    match balls.len() {
        0 => Vec3::ZERO,
        1 => project_ball(Vec3::ZERO, balls[0].0, balls[0].1),
        _ => {
            let (ca, ra) = balls[0];
            let (cb, rb) = balls[1];
            let span = cb - ca;
            let dist = span.length();
            if dist > ra + rb + 1e-5 && dist > 1e-6 {
                let along = ((dist + ra - rb) * 0.5).clamp(0.0, dist);
                return ca + span * (along / dist);
            }
            if dist < (ra - rb).abs() - 1e-5 {
                return if ra <= rb {
                    project_ball(Vec3::ZERO, ca, ra)
                } else {
                    project_ball(Vec3::ZERO, cb, rb)
                };
            }
            let mut pt = Vec3::ZERO;
            let mut slack = [Vec3::ZERO, Vec3::ZERO];
            for _ in 0..24 {
                for (bi, &(c, r)) in balls.iter().take(2).enumerate() {
                    let prev = pt;
                    pt = project_ball(prev + slack[bi], c, r);
                    slack[bi] = prev + slack[bi] - pt;
                }
            }
            pt
        }
    }
}

fn smoothstep_c2(u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0);
    // Quintic smootherstep: zero 1st AND 2nd derivative at both endpoints
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    // C1 quadratic polynomial smooth-min (zero bias when |a - b| >= k)
    let h = (k - (a - b).abs()).max(0.0) / k.max(1e-5);
    a.min(b) - h * h * k * 0.25
}

fn smooth_quat_track(frames: &mut [[Quat; BONE_COUNT]], bone: BoneId, passes: usize) {
    let n = frames.len();
    if n < 3 {
        return;
    }
    let bi = bone.idx();
    for _ in 0..passes {
        let prev: Vec<Quat> = frames.iter().map(|f| f[bi]).collect();
        for i in 1..(n - 1) {
            let avg_nb = prev[i - 1].slerp(prev[i + 1], 0.5).normalize();
            frames[i][bi] = prev[i].slerp(avg_nb, 0.5).normalize();
        }
    }
}

/// Pins each contiguous stance interval to a stationary median XZ anchor at `y = ankle_h`
/// and transitions C2-smoothly into/out of swing using independent per-edge quintic ramps.
fn build_pinned_foot_track(
    raw: &[Vec3],
    stance: &[bool],
    floor_y: f32,
    ankle_h: f32,
    dt: f32,
) -> Vec<Vec3> {
    let n = raw.len();
    if n == 0 {
        return Vec::new();
    }
    let y_shift = ankle_h - floor_y;
    let mut lifted: Vec<Vec3> = raw
        .iter()
        .map(|p| Vec3::new(p.x, (p.y + y_shift).max(ankle_h), p.z))
        .collect();

    // Zero-phase binomial smoothing on the raw swing curve (~0.04s bandwidth)
    let sm_passes = if dt < 0.012 { 10 } else { 4 };
    for _ in 0..sm_passes {
        let prev = lifted.clone();
        for i in 1..(n - 1) {
            let sm = prev[i - 1] * 0.25 + prev[i] * 0.5 + prev[i + 1] * 0.25;
            lifted[i] = Vec3::new(sm.x, sm.y.max(ankle_h), sm.z);
        }
    }

    // Extract contiguous stance intervals (start, end_excl, pin_anchor)
    let mut intervals: Vec<(usize, usize, Vec3)> = Vec::new();
    let mut i = 0;
    while i < n {
        if stance[i] {
            let s = i;
            while i < n && stance[i] {
                i += 1;
            }
            let xs: Vec<f32> = raw[s..i].iter().map(|v| v.x).collect();
            let zs: Vec<f32> = raw[s..i].iter().map(|v| v.z).collect();
            let anchor = Vec3::new(percentile_f32(&xs, 0.5), ankle_h, percentile_f32(&zs, 0.5));
            intervals.push((s, i, anchor));
        } else {
            i += 1;
        }
    }

    let mut targets = lifted.clone();
    let max_ramp = (0.18 / dt).round().clamp(4.0, 28.0) as usize;

    // 1. Lock every stance interval strictly to its stationary anchor
    for &(s, e, anchor) in &intervals {
        for slot in targets.iter_mut().take(e).skip(s) {
            *slot = anchor;
        }
    }
    // 2. Blend each swing gap [prev_end .. next_start) C2-smoothly from prev_anchor & into next_anchor
    for k in 0..=intervals.len() {
        let gap_s = if k == 0 { 0 } else { intervals[k - 1].1 };
        let gap_e = if k == intervals.len() {
            n
        } else {
            intervals[k].0
        };
        if gap_e <= gap_s {
            continue;
        }
        let gap_len = gap_e - gap_s;
        let has_prev = k > 0;
        let has_next = k < intervals.len();
        let half = if has_prev && has_next {
            gap_len / 2
        } else {
            gap_len
        };
        let ramp_out = if has_prev { max_ramp.min(half) } else { 0 };
        let ramp_in = if has_next {
            max_ramp.min(gap_len - ramp_out)
        } else {
            0
        };

        if ramp_out > 0 {
            let pin = intervals[k - 1].2;
            for offset in 0..ramp_out {
                let idx = gap_s + offset;
                let u = (offset + 1) as f32 / (ramp_out + 1) as f32;
                let w = 1.0 - smoothstep_c2(u);
                let p = lifted[idx].lerp(pin, w);
                targets[idx] = Vec3::new(p.x, p.y.max(ankle_h), p.z);
            }
        }
        if ramp_in > 0 {
            let pin = intervals[k].2;
            let start_in = gap_e - ramp_in;
            for offset in 0..ramp_in {
                let idx = start_in + offset;
                let u = (offset + 1) as f32 / (ramp_in + 1) as f32;
                let w = smoothstep_c2(u);
                let p = lifted[idx].lerp(pin, w);
                targets[idx] = Vec3::new(p.x, p.y.max(ankle_h), p.z);
            }
        }
    }
    targets
}

impl BvhGroundedPlan {
    /// Builds a proportion-scaled, stance-pinned grounded trajectory plan for `clip`.
    /// Returns `None` if the BVH skeleton lacks mapped leg joints (fallback to simple FK).
    pub(crate) fn build(clip: &BvhClip, props: RigProportions, scale: f32) -> Option<Self> {
        let scale = scale.max(0.2);
        let pelvis_i = find_bone_idx(&clip.joints, BoneId::Pelvis)?;
        let thigh_l = find_bone_idx(&clip.joints, BoneId::ThighL)?;
        let shin_l = find_bone_idx(&clip.joints, BoneId::ShinL)?;
        let foot_l = find_bone_idx(&clip.joints, BoneId::FootL)?;
        let thigh_r = find_bone_idx(&clip.joints, BoneId::ThighR)?;
        let shin_r = find_bone_idx(&clip.joints, BoneId::ShinR)?;
        let foot_r = find_bone_idx(&clip.joints, BoneId::FootR)?;

        let (bind_pos, _, _) = eval_fk_frame(&clip.joints, None);
        let bvh_leg_l = (bind_pos[shin_l] - bind_pos[thigh_l]).length()
            + (bind_pos[foot_l] - bind_pos[shin_l]).length();
        let bvh_leg_r = (bind_pos[shin_r] - bind_pos[thigh_r]).length()
            + (bind_pos[foot_r] - bind_pos[shin_r]).length();
        let bvh_leg_len = 0.5 * (bvh_leg_l + bvh_leg_r);
        if bvh_leg_len <= 1e-3 {
            return None;
        }
        let rig_leg_len = (props.thigh_len + props.shin_len) * scale;
        let leg_scale = rig_leg_len / bvh_leg_len;
        let mirror_x = bind_pos[thigh_l].x > bind_pos[thigh_r].x;
        let start_frame = detect_leading_tpose_frame(clip);
        let n = clip.frames.len().saturating_sub(start_frame);
        if n < 2 {
            return None;
        }

        let arm_align = |upper: BoneId, fore: BoneId| -> Quat {
            if let (Some(ui), Some(fi)) = (
                find_bone_idx(&clip.joints, upper),
                find_bone_idx(&clip.joints, fore),
            ) {
                let d = mirror_vec3(bind_pos[fi] - bind_pos[ui], mirror_x).normalize_or_zero();
                if d.length_squared() > 0.5 {
                    return Quat::from_rotation_arc(Vec3::NEG_Y, d);
                }
            }
            Quat::IDENTITY
        };
        let arm_rest_l = arm_align(BoneId::UpperArmL, BoneId::ForeArmL);
        let arm_rest_r = arm_align(BoneId::UpperArmR, BoneId::ForeArmR);

        let mut raw_hips = Vec::with_capacity(n);
        let mut raw_al = Vec::with_capacity(n);
        let mut raw_ar = Vec::with_capacity(n);
        let toe_l_idx = find_bone_idx(&clip.joints, BoneId::ToeL);
        let toe_r_idx = find_bone_idx(&clip.joints, BoneId::ToeR);
        let mut raw_tl = if toe_l_idx.is_some() {
            Vec::with_capacity(n)
        } else {
            Vec::new()
        };
        let mut raw_tr = if toe_r_idx.is_some() {
            Vec::with_capacity(n)
        } else {
            Vec::new()
        };
        let mut rots_per_frame = Vec::with_capacity(n);

        for fi in start_frame..clip.frames.len() {
            let (wp, _, lr) = eval_fk_frame(&clip.joints, Some(&clip.frames[fi]));
            raw_hips.push(mirror_vec3(wp[pelvis_i], mirror_x) * leg_scale);
            raw_al.push(mirror_vec3(wp[foot_l], mirror_x) * leg_scale);
            raw_ar.push(mirror_vec3(wp[foot_r], mirror_x) * leg_scale);
            if let Some(tli) = toe_l_idx {
                raw_tl.push(mirror_vec3(wp[tli], mirror_x) * leg_scale);
            }
            if let Some(tri) = toe_r_idx {
                raw_tr.push(mirror_vec3(wp[tri], mirror_x) * leg_scale);
            }

            let mut local_rot = [Quat::IDENTITY; BONE_COUNT];
            for (ji, j) in clip.joints.iter().enumerate() {
                if let Some(bone) = j.mapped_bone {
                    let qm = mirror_quat(lr[ji], mirror_x);
                    let idx = bone.idx();
                    local_rot[idx] = (local_rot[idx] * qm).normalize();
                }
            }
            local_rot[BoneId::UpperArmL.idx()] =
                (local_rot[BoneId::UpperArmL.idx()] * arm_rest_l).normalize();
            local_rot[BoneId::UpperArmR.idx()] =
                (local_rot[BoneId::UpperArmR.idx()] * arm_rest_r).normalize();
            if let Some(prev) = rots_per_frame.last() {
                let prev: &[Quat; BONE_COUNT] = prev;
                for bi in 0..BONE_COUNT {
                    if local_rot[bi].dot(prev[bi]) < 0.0 {
                        local_rot[bi] = -local_rot[bi];
                    }
                }
            }
            rots_per_frame.push(local_rot);
        }

        let origin_xz = Vec3::new(raw_hips[0].x, 0.0, raw_hips[0].z);
        for i in 0..n {
            raw_hips[i] -= origin_xz;
            raw_al[i] -= origin_xz;
            raw_ar[i] -= origin_xz;
            if !raw_tl.is_empty() {
                raw_tl[i] -= origin_xz;
            }
            if !raw_tr.is_empty() {
                raw_tr[i] -= origin_xz;
            }
        }

        // Normalize net walking travel direction onto +Z (rigid Y isometry) so `yaw = 0`
        // always walks straight forward along +Z regardless of raw mocap capture heading.
        let net_end = raw_hips[n - 1];
        let net_xz = (net_end.x * net_end.x + net_end.z * net_end.z).sqrt();
        if net_xz > 0.15 {
            let align_q = Quat::from_rotation_y(-net_end.x.atan2(net_end.z));
            for i in 0..n {
                raw_hips[i] = align_q * raw_hips[i];
                raw_al[i] = align_q * raw_al[i];
                raw_ar[i] = align_q * raw_ar[i];
                if !raw_tl.is_empty() {
                    raw_tl[i] = align_q * raw_tl[i];
                }
                if !raw_tr.is_empty() {
                    raw_tr[i] = align_q * raw_tr[i];
                }
                rots_per_frame[i][BoneId::Pelvis.idx()] =
                    (align_q * rots_per_frame[i][BoneId::Pelvis.idx()]).normalize();
            }
        }

        let ankle_h = props.ankle_height * scale;
        let min_ys: Vec<f32> = (0..n).map(|i| raw_al[i].y.min(raw_ar[i].y)).collect();
        let floor_y = percentile_f32(&min_ys, 0.05);
        let y_shift = ankle_h - floor_y;

        let dt = clip.frame_time.max(1e-4);
        let mut body_path = 0.0f32;
        for i in 1..n {
            body_path += Vec3::new(
                raw_hips[i].x - raw_hips[i - 1].x,
                0.0,
                raw_hips[i].z - raw_hips[i - 1].z,
            )
            .length();
        }
        let v_body = body_path / ((n - 1) as f32 * dt).max(1e-4);

        let vl = horiz_speeds(&raw_al, dt);
        let vr = horiz_speeds(&raw_ar, dt);
        let h_enter = 0.032 * scale;
        let h_exit = 0.048 * scale;
        let v_enter = if v_body < 0.08 {
            0.12
        } else {
            (0.34 * v_body).clamp(0.14, 0.42)
        };
        let v_exit = (v_enter * 1.45).clamp(0.18, 0.58);
        let mut stance_l =
            hysteresis_stance_mask(&raw_al, &vl, floor_y, h_enter, h_exit, v_enter, v_exit, dt);
        let mut stance_r =
            hysteresis_stance_mask(&raw_ar, &vr, floor_y, h_enter, h_exit, v_enter, v_exit, dt);

        // Dual-channel ball (toe) stance detection when ToeL/ToeR joints exist,
        // allowing natural heel-raise pivots on the ball of the foot without heel-lock snap.
        let ball_l_opt = if !raw_tl.is_empty() {
            let vtl = horiz_speeds(&raw_tl, dt);
            let ball_floor_l =
                percentile_f32(&raw_tl.iter().map(|p| p.y).collect::<Vec<_>>(), 0.05);
            Some((
                ball_floor_l,
                hysteresis_stance_mask(
                    &raw_tl,
                    &vtl,
                    ball_floor_l,
                    h_enter,
                    h_exit,
                    v_enter,
                    v_exit,
                    dt,
                ),
            ))
        } else {
            None
        };
        let ball_r_opt = if !raw_tr.is_empty() {
            let vtr = horiz_speeds(&raw_tr, dt);
            let ball_floor_r =
                percentile_f32(&raw_tr.iter().map(|p| p.y).collect::<Vec<_>>(), 0.05);
            Some((
                ball_floor_r,
                hysteresis_stance_mask(
                    &raw_tr,
                    &vtr,
                    ball_floor_r,
                    h_enter,
                    h_exit,
                    v_enter,
                    v_exit,
                    dt,
                ),
            ))
        } else {
            None
        };

        // For grounded locomotion (non-airborne clips), ensure at least one foot maintains
        // support contact across heel-strike / toe-off crossovers.
        let p95_min_h = percentile_f32(&min_ys, 0.95) - floor_y;
        if p95_min_h < 0.095 * scale {
            for i in 0..n {
                let any_ball = ball_l_opt.as_ref().is_some_and(|(_, m)| m[i])
                    || ball_r_opt.as_ref().is_some_and(|(_, m)| m[i]);
                if !stance_l[i] && !stance_r[i] && !any_ball {
                    let score_l = (raw_al[i].y - floor_y) + 0.05 * vl[i];
                    let score_r = (raw_ar[i].y - floor_y) + 0.05 * vr[i];
                    if score_l <= score_r {
                        stance_l[i] = true;
                    } else {
                        stance_r[i] = true;
                    }
                }
            }
        }
        clean_stance_mask(&mut stance_l, dt);
        clean_stance_mask(&mut stance_r, dt);
        if p95_min_h < 0.095 * scale {
            for i in 0..n {
                let any_ball = ball_l_opt.as_ref().is_some_and(|(_, m)| m[i])
                    || ball_r_opt.as_ref().is_some_and(|(_, m)| m[i]);
                if !stance_l[i] && !stance_r[i] && !any_ball {
                    if raw_al[i].y <= raw_ar[i].y {
                        stance_l[i] = true;
                    } else {
                        stance_r[i] = true;
                    }
                }
            }
        }

        let mut target_l = build_pinned_foot_track(&raw_al, &stance_l, floor_y, ankle_h, dt);
        let mut target_r = build_pinned_foot_track(&raw_ar, &stance_r, floor_y, ankle_h, dt);
        if let Some((ball_floor_l, ref ball_mask_l)) = ball_l_opt {
            let ball_pins =
                build_pinned_foot_track(&raw_tl, ball_mask_l, ball_floor_l, ankle_h * 0.25, dt);
            let ball_w = contact_blend_weights(ball_mask_l, dt);
            for i in 0..n {
                if ball_w[i] > 0.0 {
                    let ankle_from_ball = ball_pins[i] + (raw_al[i] - raw_tl[i]);
                    let safe_ankle = Vec3::new(
                        ankle_from_ball.x,
                        ankle_from_ball.y.max(ankle_h),
                        ankle_from_ball.z,
                    );
                    target_l[i] = target_l[i].lerp(safe_ankle, ball_w[i]);
                }
            }
        }
        if let Some((ball_floor_r, ref ball_mask_r)) = ball_r_opt {
            let ball_pins =
                build_pinned_foot_track(&raw_tr, ball_mask_r, ball_floor_r, ankle_h * 0.25, dt);
            let ball_w = contact_blend_weights(ball_mask_r, dt);
            for i in 0..n {
                if ball_w[i] > 0.0 {
                    let ankle_from_ball = ball_pins[i] + (raw_ar[i] - raw_tr[i]);
                    let safe_ankle = Vec3::new(
                        ankle_from_ball.x,
                        ankle_from_ball.y.max(ankle_h),
                        ankle_from_ball.z,
                    );
                    target_r[i] = target_r[i].lerp(safe_ankle, ball_w[i]);
                }
            }
        }

        let rot_sm_passes = if dt < 0.012 { 8 } else { 4 };
        smooth_quat_track(&mut rots_per_frame, BoneId::Pelvis, rot_sm_passes);

        let max_reach = 0.990 * rig_leg_len;
        let mut hips: Vec<Vec3> = raw_hips
            .iter()
            .map(|h| Vec3::new(h.x, h.y + y_shift, h.z))
            .collect();
        let hip_off_l = props.local_bind_offset(BoneId::ThighL) * scale;
        let hip_off_r = props.local_bind_offset(BoneId::ThighR) * scale;

        let clamp_hips_reach = |hips_arr: &mut [Vec3], reach_lim: f32, soft_k: f32| {
            for i in 0..n {
                let pr = rots_per_frame[i][BoneId::Pelvis.idx()];
                let mut constraints = Vec::with_capacity(2);
                let mut allowed_min = f32::INFINITY;
                for (is_planted, hoff, tgt) in [
                    (
                        stance_l[i] || ball_l_opt.as_ref().is_some_and(|(_, m)| m[i]),
                        hip_off_l,
                        target_l[i],
                    ),
                    (
                        stance_r[i] || ball_r_opt.as_ref().is_some_and(|(_, m)| m[i]),
                        hip_off_r,
                        target_r[i],
                    ),
                ] {
                    let off_w = pr * hoff;
                    if is_planted {
                        constraints.push((tgt - (hips_arr[i] + off_w), reach_lim));
                    }
                    let dx = (hips_arr[i].x + off_w.x) - tgt.x;
                    let dz = (hips_arr[i].z + off_w.z) - tgt.z;
                    let max_dy = (reach_lim * reach_lim - (dx * dx + dz * dz))
                        .max(0.01)
                        .sqrt();
                    allowed_min = allowed_min.min(tgt.y + max_dy - off_w.y);
                }
                let reach_shift = hip_reach_delta_two_balls(&constraints);
                if reach_shift.length_squared() > 1e-8 {
                    hips_arr[i] += reach_shift;
                } else {
                    hips_arr[i].y = soft_min(hips_arr[i].y, allowed_min, soft_k);
                }
            }
        };

        clamp_hips_reach(&mut hips, max_reach, 0.016 * scale);
        let sm_passes = if dt < 0.012 { 10 } else { 5 };
        for _ in 0..sm_passes {
            let prev = hips.clone();
            for i in 1..(n - 1) {
                hips[i] = prev[i - 1] * 0.25 + prev[i] * 0.5 + prev[i + 1] * 0.25;
            }
        }
        clamp_hips_reach(&mut hips, 0.994 * rig_leg_len, 0.008 * scale);

        let frames = (0..n)
            .map(|i| BvhGroundedFrame {
                hips_pos: hips[i],
                target_l: target_l[i],
                target_r: target_r[i],
                local_rot: rots_per_frame[i],
            })
            .collect();

        Some(Self {
            frame_time: dt,
            pelvis_height_scaled: props.pelvis_height * scale,
            ankle_height_scaled: ankle_h,
            frames,
        })
    }

    pub(crate) fn duration_sec(&self) -> f32 {
        (self.frames.len().saturating_sub(1) as f32) * self.frame_time
    }

    /// Samples a C1-smooth grounded `SkeletonPose` at `local_t` (preserving root motion).
    pub(crate) fn sample_pose(
        &self,
        local_t: f32,
        anchor_pos: Vec3,
        yaw_rad: f32,
        scale: f32,
    ) -> SkeletonPose {
        let n = self.frames.len();
        if n == 0 {
            return SkeletonPose::default();
        }
        let dur = self.duration_sec().max(self.frame_time);
        // Clamp tiny end-of-clip overshoot (e.g. 5.967s on a 5.958s clip) instead of wrapping to Frame 0 on the final frame!
        let wrapped_t = if local_t >= 0.0 && local_t <= dur + 0.25 {
            local_t.min(dur)
        } else {
            local_t.rem_euclid(dur)
        };
        let f_pos = wrapped_t / self.frame_time;
        let i1 = (f_pos.floor() as usize).min(n - 1);
        let i2 = (i1 + 1).min(n - 1);
        let i0 = i1.saturating_sub(1);
        let i3 = (i2 + 1).min(n - 1);
        let u = (f_pos - i1 as f32).clamp(0.0, 1.0);

        let f0 = &self.frames[i0];
        let f1 = &self.frames[i1];
        let f2 = &self.frames[i2];
        let f3 = &self.frames[i3];

        let hips = catmull_rom(f0.hips_pos, f1.hips_pos, f2.hips_pos, f3.hips_pos, u);
        let mut tgt_l = catmull_rom(f0.target_l, f1.target_l, f2.target_l, f3.target_l, u);
        let mut tgt_r = catmull_rom(f0.target_r, f1.target_r, f2.target_r, f3.target_r, u);
        tgt_l.y = tgt_l.y.max(self.ankle_height_scaled);
        tgt_r.y = tgt_r.y.max(self.ankle_height_scaled);

        let mut local_rot = [Quat::IDENTITY; BONE_COUNT];
        for bi in 0..BONE_COUNT {
            local_rot[bi] = f1.local_rot[bi].slerp(f2.local_rot[bi], u).normalize();
        }

        let rot_y = Quat::from_rotation_y(yaw_rad);
        let inv_scale = 1.0 / scale.max(0.2);
        let pelvis_off_y = ((hips.y - self.pelvis_height_scaled) * inv_scale).clamp(-0.45, 0.35);

        // `ground_locked: false` avoids hard binary Y-snaps inside `apply_ground_lock`;
        // stance targets are already pinned cleanly to `ankle_height_scaled` above.
        SkeletonPose {
            root_pos: anchor_pos + rot_y * Vec3::new(hips.x, 0.0, hips.z),
            root_yaw_rad: yaw_rad,
            pelvis_offset: Vec3::new(0.0, pelvis_off_y, 0.0),
            squash_stretch: Vec3::ONE,
            local_rot,
            foot_ik_l: Some(FootIkTarget {
                world_pos: anchor_pos + rot_y * tgt_l,
                ground_locked: false,
                foot_yaw_rad: yaw_rad,
                foot_pitch_rad: 0.0,
            }),
            foot_ik_r: Some(FootIkTarget {
                world_pos: anchor_pos + rot_y * tgt_r,
                ground_locked: false,
                foot_yaw_rad: yaw_rad,
                foot_pitch_rad: 0.0,
            }),
            hand_ik_l: None,
            hand_ik_r: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_xsens_100style_joints_without_clavicle_collision() {
        let names: Vec<String> = [
            "Hips",
            "Chest",
            "Chest2",
            "Chest3",
            "Chest4",
            "Neck",
            "Head",
            "RightCollar",
            "RightShoulder",
            "RightElbow",
            "RightWrist",
            "LeftCollar",
            "LeftShoulder",
            "LeftElbow",
            "LeftWrist",
            "RightHip",
            "RightKnee",
            "RightAnkle",
            "RightToe",
            "LeftHip",
            "LeftKnee",
            "LeftAnkle",
            "LeftToe",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (kind, map) = resolve_bvh_joint_map(&names);
        assert_eq!(kind, BvhSkeletonKind::XSens100Style);
        assert!(
            map.iter().all(|m| m.is_some()),
            "all 23 XSens 100STYLE joints must map"
        );
        assert_eq!(map[7], Some(BoneId::ClavicleR));
        assert_eq!(map[8], Some(BoneId::UpperArmR));
        assert_eq!(map[11], Some(BoneId::ClavicleL));
        assert_eq!(map[12], Some(BoneId::UpperArmL));
        assert_eq!(map[15], Some(BoneId::ThighR));
        assert_eq!(map[16], Some(BoneId::ShinR));
        assert_eq!(map[17], Some(BoneId::FootR));
        assert_eq!(map[19], Some(BoneId::ThighL));
    }

    #[test]
    fn preserves_mixamo_and_cmu_standard_mapping() {
        let names: Vec<String> = [
            "Hips",
            "LeftShoulder",
            "LeftArm",
            "LeftUpLeg",
            "LeftLeg",
            "LeftFoot",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (kind, map) = resolve_bvh_joint_map(&names);
        assert_eq!(kind, BvhSkeletonKind::Standard);
        assert_eq!(map[1], Some(BoneId::ClavicleL));
        assert_eq!(map[2], Some(BoneId::UpperArmL));
        assert_eq!(map[3], Some(BoneId::ThighL));
    }

    #[test]
    fn grounded_plan_scales_xsens_legs_pins_floor_and_skips_leading_tpose() {
        let bvh = r#"HIERARCHY
ROOT Hips
{
  OFFSET 0.0 0.0 0.0
  CHANNELS 6 Xposition Yposition Zposition Yrotation Xrotation Zrotation
  JOINT RightHip
  {
    OFFSET -10.0 0.0 0.0
    CHANNELS 3 Yrotation Xrotation Zrotation
    JOINT RightKnee
    {
      OFFSET 0.0 -43.0 0.0
      CHANNELS 3 Yrotation Xrotation Zrotation
      JOINT RightAnkle
      {
        OFFSET 0.0 -43.0 0.0
        CHANNELS 3 Yrotation Xrotation Zrotation
        End Site { OFFSET 0.0 -8.0 15.0 }
      }
    }
  }
  JOINT LeftHip
  {
    OFFSET 10.0 0.0 0.0
    CHANNELS 3 Yrotation Xrotation Zrotation
    JOINT LeftKnee
    {
      OFFSET 0.0 -43.0 0.0
      CHANNELS 3 Yrotation Xrotation Zrotation
      JOINT LeftAnkle
      {
        OFFSET 0.0 -43.0 0.0
        CHANNELS 3 Yrotation Xrotation Zrotation
        End Site { OFFSET 0.0 -8.0 15.0 }
      }
    }
  }
}
MOTION
Frames: 5
Frame Time: 0.0166667
0 95 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0
0 94 2  0 0 0  0 60 0  0 10 0  0 0 0  0 -15 0  0 25 0  0 0 0
0 94 4  0 0 0  0 58 0  0 12 0  0 0 0  0 -13 0  0 24 0  0 0 0
0 94 6  0 0 0  0 56 0  0 14 0  0 0 0  0 -11 0  0 22 0  0 0 0
0 94 8  0 0 0  0 54 0  0 15 0  0 0 0  0 -9 0  0 20 0  0 0 0
"#;
        let clip = BvhClip::parse(bvh).expect("parse synthetic xsens");
        assert_eq!(clip.skeleton_kind, BvhSkeletonKind::XSens100Style);
        assert_eq!(detect_leading_tpose_frame(&clip), 1);
        let props = RigProportions::default();
        let pose = clip.sample_pose_grounded(0.02, Vec3::ZERO, 0.0, props, 1.0);
        let skel = crate::skeleton::WorldSkeleton::solve(&pose, props, 1.0);
        let min_fy = skel
            .bone_pos(BoneId::FootL)
            .y
            .min(skel.bone_pos(BoneId::FootR).y);
        assert!(
            (min_fy - props.ankle_height).abs() < 0.005,
            "expected grounded ankle near {}, got {}",
            props.ankle_height,
            min_fy
        );
        assert!(
            pose.root_pos.z > 0.0,
            "root forward motion must be preserved"
        );
    }

    #[test]
    fn two_ball_hip_reach_delta_keeps_wide_stance_legs_within_reach() {
        // Two planted feet 1.4m apart horizontally with 0.85m leg reach each:
        // origin (hips at 0,0,0) exceeds both reach balls unless shifted horizontally/downward.
        let reach = 0.85f32;
        let t_l = Vec3::new(0.70, -0.60, 0.0);
        let t_r = Vec3::new(-0.70, -0.60, 0.0);
        let shift = hip_reach_delta_two_balls(&[(t_l, reach), (t_r, reach)]);
        assert!(
            (shift - t_l).length() <= reach + 1e-4,
            "left hip distance after shift: {}",
            (shift - t_l).length()
        );
        assert!(
            (shift - t_r).length() <= reach + 1e-4,
            "right hip distance after shift: {}",
            (shift - t_r).length()
        );
        assert!(
            shift.y < 0.0,
            "minimal shift pulls hips down toward stance midpoint, got {:?}",
            shift
        );
    }

    #[test]
    fn dual_channel_heel_ball_hysteresis_rejects_single_frame_glitch() {
        let dt = 1.0 / 30.0;
        let mut pts = vec![Vec3::new(0.0, 0.20, 0.0); 12];
        let speeds = vec![0.05; 12];
        // Frames 2..=6 planted on floor (5 frames >= min_run=2), frame 9 is a 1-frame spike flicker
        for p in pts.iter_mut().take(7).skip(2) {
            p.y = 0.01;
        }
        pts[9].y = 0.01;
        let mask = hysteresis_stance_mask(&pts, &speeds, 0.0, 0.03, 0.05, 0.12, 0.20, dt);
        assert!(mask[2] && mask[6], "valid 5-frame stance must stay active");
        assert!(
            !mask[9],
            "1-frame flicker should be dropped by clean_stance_mask"
        );
    }
}
