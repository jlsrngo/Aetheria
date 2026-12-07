//! Universal Motion JSON Extensions (`PropTransformKey`, `PropAttachmentSpec`,
//! `layerMode: "overlay"` mixer, semantic `focusTarget` / `reachProp`, and full `RigFilmSpec` validation).

use crate::channel_motion::CompiledChannelMotion;
use crate::control_channels::ControlChannels;
use crate::control_rig::{
    evaluate_control_rig_pose, sample_control_rig_meta, solve_control_rig_pose, ControlRigKeyframe,
    CHANNEL_ACCESSOR_IDS,
};
use crate::fcurve::{eval_fcurve_ease, is_valid_fcurve_ease_name};
use crate::motion::{evaluate_actor_timeline, ActorTimelineState};
use crate::motion_path::sample_arc_length_path;
use crate::schema::{ActorSpec, ManualPoseKeyframe, PropSpec, RigFilmSpec, TimelineBeat};
use crate::skeleton::{BoneId, HandIkTarget, RigProportions, SkeletonPose, WorldSkeleton};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropTransformKey {
    pub t: f32,
    #[serde(default)]
    pub pos: Option<[f32; 3]>,
    #[serde(default, alias = "pathPoints")]
    pub path_points: Option<Vec<[f32; 3]>>,
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default)]
    pub scale: Option<f32>,
    #[serde(default)]
    pub ease: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropAttachmentSpec {
    pub actor: String,
    #[serde(default = "default_attach_bone")]
    pub bone: String,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default, alias = "fromT")]
    pub from_t: Option<f32>,
    #[serde(default, alias = "toT")]
    pub to_t: Option<f32>,
}

fn default_attach_bone() -> String {
    "HandR".to_string()
}

fn opt_vec3_finite(v: Option<[f32; 3]>) -> bool {
    v.is_none_or(|a| a.iter().all(|x| x.is_finite()))
}

fn validate_manual_pose(ai: usize, mi: usize, m: &ManualPoseKeyframe) -> Result<(), String> {
    if !m.t.is_finite()
        || !opt_vec3_finite(m.pelvis)
        || !opt_vec3_finite(m.head_euler_deg)
        || !opt_vec3_finite(m.hand_l)
        || !opt_vec3_finite(m.hand_r)
        || !opt_vec3_finite(m.foot_l)
        || !opt_vec3_finite(m.foot_r)
        || !opt_vec3_finite(m.spine_euler_deg)
        || m.bezier.is_some_and(|b| b.iter().any(|x| !x.is_finite()))
    {
        return Err(format!(
            "[PERIKSA] actors[{ai}].manualPoses[{mi}] mengandung koordinat/waktu NaN/Inf"
        ));
    }
    Ok(())
}

/// Validates cross-references, eases, manual poses, and prop animation fields across `RigFilmSpec`.
pub fn validate_universal_spec(spec: &RigFilmSpec) -> Result<(), String> {
    let mut actor_ids = HashSet::with_capacity(spec.actors.len());
    for (ai, a) in spec.actors.iter().enumerate() {
        let aid = a.id.trim();
        if aid.is_empty() || !actor_ids.insert(aid) {
            return Err(format!(
                "[PERIKSA] actors[{ai}].id '{}' kosong atau ganda",
                a.id
            ));
        }
        if let Some(ref mode) = a.control_rig_layer_mode {
            let low = mode.trim().to_ascii_lowercase();
            if !low.is_empty() && !matches!(low.as_str(), "replace" | "overlay") {
                return Err(format!(
                    "[PERIKSA] actors[{ai}].controlRigLayerMode='{mode}' tidak valid (nilai valid: [replace, overlay])"
                ));
            }
        }
        for (mi, mp) in a.manual_poses.iter().enumerate() {
            validate_manual_pose(ai, mi, mp)?;
        }
        for (ki, ck) in a.control_rig_keys.iter().enumerate() {
            if !ck.t.is_finite() {
                return Err(format!(
                    "[PERIKSA] actors[{ai}].controlRigKeys[{ki}].t non-finite"
                ));
            }
            for s in 0..33 {
                if let Some(v) = ck.pose.get(s) {
                    if !v.is_finite() {
                        return Err(format!(
                            "[PERIKSA] actors[{ai}].controlRigKeys[{ki}].{} mengandung NaN/Inf",
                            CHANNEL_ACCESSOR_IDS[s]
                        ));
                    }
                }
            }
        }
    }

    let mut prop_ids = HashSet::with_capacity(spec.stage.props.len());
    for (pi, p) in spec.stage.props.iter().enumerate() {
        let pid = p.id.trim();
        if pid.is_empty() || !prop_ids.insert(pid) {
            return Err(format!(
                "[PERIKSA] stage.props[{pi}].id '{}' kosong atau ganda",
                p.id
            ));
        }
        if !p.pos.iter().all(|v| v.is_finite()) || !p.yaw.is_finite() || !p.scale.is_finite() {
            return Err(format!(
                "[PERIKSA] stage.props[{pi}] ('{pid}') mengandung angka non-finite"
            ));
        }
        let mut prev_t = -1.0f32;
        for (ki, k) in p.keys.iter().enumerate() {
            if !k.t.is_finite()
                || k.t < 0.0
                || !opt_vec3_finite(k.pos)
                || k.yaw.is_some_and(|y| !y.is_finite())
                || k.scale.is_some_and(|s| !s.is_finite())
            {
                return Err(format!(
                    "[PERIKSA] stage.props[{pi}].keys[{ki}] tidak finite/negatif"
                ));
            }
            if k.t <= prev_t {
                return Err(format!(
                    "[PERIKSA] stage.props[{pi}].keys[{ki}].t harus naik monoton"
                ));
            }
            prev_t = k.t;
            if let Some(ref ez) = k.ease {
                if !ez.trim().is_empty() && !is_valid_fcurve_ease_name(ez) {
                    return Err(format!(
                        "[PERIKSA] stage.props[{pi}].keys[{ki}].ease='{ez}' tidak dikenal"
                    ));
                }
            }
        }
        if let Some(ref att) = p.attach_to {
            if !actor_ids.contains(att.actor.trim()) {
                return Err(format!(
                    "[PERIKSA] stage.props[{pi}].attachTo.actor='{}' tidak ditemukan di actors",
                    att.actor
                ));
            }
            if BoneId::from_name(&att.bone).is_none() {
                return Err(format!(
                    "[PERIKSA] stage.props[{pi}].attachTo.bone='{}' bukan nama BoneId valid",
                    att.bone
                ));
            }
        }
    }

    for (bi, b) in spec.timeline.iter().enumerate() {
        if !actor_ids.contains(b.actor.trim()) {
            return Err(format!(
                "[PERIKSA] timeline[{bi}].actor='{}' tidak ditemukan",
                b.actor
            ));
        }
        if let Some(ref tp) = b.target_prop {
            let trimmed = tp.trim();
            if !trimmed.is_empty() && !prop_ids.contains(trimmed) {
                return Err(format!(
                    "[PERIKSA] timeline[{bi}].targetProp='{trimmed}' tidak ditemukan"
                ));
            }
        }
        if let Some(ref ft) = b.focus_target {
            let trimmed = ft.trim();
            if !trimmed.is_empty() && !actor_ids.contains(trimmed) && !prop_ids.contains(trimmed) {
                return Err(format!("[PERIKSA] timeline[{bi}].focusTarget='{trimmed}' tidak ditemukan di actors/props"));
            }
        }
        if let Some(ref rp) = b.reach_prop {
            let trimmed = rp.trim();
            if !trimmed.is_empty() && !prop_ids.contains(trimmed) {
                return Err(format!(
                    "[PERIKSA] timeline[{bi}].reachProp='{trimmed}' tidak ditemukan di props"
                ));
            }
        }
        if let Some(ref rh) = b.reach_hand {
            let low = rh.trim().to_ascii_lowercase();
            if !matches!(low.as_str(), "left" | "right" | "both") {
                return Err(format!(
                    "[PERIKSA] timeline[{bi}].reachHand='{rh}' harus left|right|both"
                ));
            }
        }
    }

    for (ci, c) in spec.camera.iter().enumerate() {
        if !c.t[0].is_finite() || !c.t[1].is_finite() || c.t[1] < c.t[0] {
            return Err(format!("[PERIKSA] camera[{ci}].t rentang tidak valid"));
        }
        if let Some(ref tid) = c.target {
            let trimmed = tid.trim();
            if !trimmed.is_empty() && !actor_ids.contains(trimmed) && !prop_ids.contains(trimmed) {
                return Err(format!(
                    "[PERIKSA] camera[{ci}].target='{trimmed}' tidak ditemukan di actors/props"
                ));
            }
        }
        if let Some(ref ez) = c.ease {
            if !ez.trim().is_empty() && !is_valid_fcurve_ease_name(ez) {
                return Err(format!("[PERIKSA] camera[{ci}].ease='{ez}' tidak dikenal"));
            }
        }
    }
    Ok(())
}

/// Evaluates a timed `PropSpec` position, yaw (deg), and scale at time `t` (reuses `motion_path` & `fcurve`).
pub fn evaluate_prop_transform(prop: &PropSpec, t: f32) -> (Vec3, f32, f32) {
    let base_pos = Vec3::from_array(prop.pos);
    if prop.keys.is_empty() {
        return (base_pos, prop.yaw, prop.scale);
    }
    let key_vals = |k: &PropTransformKey| {
        (
            k.pos.map(Vec3::from_array).unwrap_or(base_pos),
            k.yaw.unwrap_or(prop.yaw),
            k.scale.unwrap_or(prop.scale),
        )
    };
    if t <= prop.keys[0].t {
        return key_vals(&prop.keys[0]);
    }
    let last = prop.keys.len() - 1;
    if t >= prop.keys[last].t {
        return key_vals(&prop.keys[last]);
    }
    let idx = (0..last)
        .find(|&i| t >= prop.keys[i].t && t <= prop.keys[i + 1].t)
        .unwrap_or(0);
    let (k0, k1) = (&prop.keys[idx], &prop.keys[idx + 1]);
    let (p0, y0, s0) = key_vals(k0);
    let (p1, y1, s1) = key_vals(k1);
    let span = (k1.t - k0.t).max(1e-4);
    let u = ((t - k0.t) / span).clamp(0.0, 1.0);
    let w = eval_fcurve_ease(k1.ease.as_deref().or(k0.ease.as_deref()), None, u);
    let pos = if let Some(ref wps) = k1.path_points {
        if !wps.is_empty() {
            sample_arc_length_path(p0, wps, p1, w).pos
        } else {
            p0.lerp(p1, w)
        }
    } else {
        p0.lerp(p1, w)
    };
    (pos, y0 + (y1 - y0) * w, s0 + (s1 - s0) * w)
}

/// Resolves world `(pos, rot, scale)` for every stage prop including optional active `attachTo` carry constraints
/// and release pose persistence after `attachTo.toT`.
pub fn resolve_scene_props_at(
    props: &[PropSpec],
    actor_skels: &HashMap<String, WorldSkeleton>,
    t: f32,
) -> HashMap<String, (Vec3, Quat, f32)> {
    resolve_scene_props_with_history(
        props,
        actor_skels,
        None::<&fn(&str, f32) -> Option<WorldSkeleton>>,
        t,
    )
}

/// Unified single-source-of-truth resolver for all stage props (used identically by Stage renderer,
/// Camera3D tracker, `union_fit`, `ProjectedJoints`, `focusTarget`, and `reachProp`).
pub fn resolve_scene_props_with_history<F>(
    props: &[PropSpec],
    actor_skels: &HashMap<String, WorldSkeleton>,
    sample_actor_skel: Option<&F>,
    t: f32,
) -> HashMap<String, (Vec3, Quat, f32)>
where
    F: Fn(&str, f32) -> Option<WorldSkeleton>,
{
    let mut out = HashMap::with_capacity(props.len());
    for prop in props {
        let (mut pos, yaw, scale) = evaluate_prop_transform(prop, t);
        let mut rot = Quat::from_rotation_y(yaw.to_radians());
        if let Some(ref att) = prop.attach_to {
            let after_start = att.from_t.is_none_or(|f| t >= f);
            let before_end = att.to_t.is_none_or(|e| t <= e);
            if after_start && before_end {
                if let (Some(skel), Some(bone)) = (
                    actor_skels.get(att.actor.trim()),
                    BoneId::from_name(&att.bone),
                ) {
                    let b_rot = skel.bone_rot(bone);
                    pos = skel.bone_pos(bone)
                        + b_rot * (Vec3::from_array(att.offset) * skel.scale.max(0.2));
                    rot = b_rot;
                }
            } else if after_start && !before_end {
                // Persist released carried pose after `to_t` unless an explicit keyframe animates the prop after `to_t`
                if let Some(end_t) = att.to_t {
                    let has_post_key = prop.keys.iter().any(|k| k.t > end_t + 1e-4);
                    if !has_post_key {
                        if let Some(sampler) = sample_actor_skel {
                            if let (Some(end_skel), Some(bone)) = (
                                sampler(att.actor.trim(), end_t),
                                BoneId::from_name(&att.bone),
                            ) {
                                let b_rot = end_skel.bone_rot(bone);
                                pos = end_skel.bone_pos(bone)
                                    + b_rot
                                        * (Vec3::from_array(att.offset) * end_skel.scale.max(0.2));
                                rot = b_rot;
                            }
                        }
                    }
                }
            }
        }
        out.insert(prop.id.clone(), (pos, rot, scale));
    }
    out
}

fn apply_rig_pose_group_mask(
    pose: &mut SkeletonPose,
    overlay: &SkeletonPose,
    base_defaults: Option<&SkeletonPose>,
    groups: &HashSet<&str>,
    meta: (Option<String>, Option<String>, Option<String>),
    tl: &mut ActorTimelineState,
) -> (bool, bool) {
    let copy = |dst: &mut SkeletonPose, bones: &[BoneId]| {
        for &b in bones {
            dst.local_rot[b.idx()] = overlay.local_rot[b.idx()];
        }
    };
    if groups.contains("root") {
        let base_yaw = base_defaults
            .map(|b| b.root_yaw_rad)
            .unwrap_or(tl.yaw_deg.to_radians());
        let base_pos = base_defaults.map(|b| b.root_pos).unwrap_or(tl.pos);
        pose.root_yaw_rad += overlay.root_yaw_rad - base_yaw;
        pose.root_pos += overlay.root_pos - base_pos;
        if (overlay.root_pos.y - base_pos.y).abs() > 0.015 {
            if !groups.contains("legL") {
                pose.foot_ik_l = overlay.foot_ik_l;
            }
            if !groups.contains("legR") {
                pose.foot_ik_r = overlay.foot_ik_r;
            }
        }
    }
    let head_locked = groups.contains("head");
    if head_locked {
        copy(pose, &[BoneId::Neck, BoneId::Head]);
    }
    if groups.contains("torso") {
        copy(
            pose,
            &[BoneId::Pelvis, BoneId::SpineLower, BoneId::SpineUpper],
        );
        let base_pelvis_y = base_defaults.map(|b| b.pelvis_offset.y).unwrap_or(0.0);
        pose.pelvis_offset.y += overlay.pelvis_offset.y - base_pelvis_y;
    }
    if groups.contains("clavicle") {
        copy(pose, &[BoneId::ClavicleL, BoneId::ClavicleR]);
    }
    let mut arms_locked = false;
    if groups.contains("armL") {
        copy(pose, &[BoneId::UpperArmL, BoneId::ForeArmL, BoneId::HandL]);
        arms_locked = true;
    }
    if groups.contains("armR") {
        copy(pose, &[BoneId::UpperArmR, BoneId::ForeArmR, BoneId::HandR]);
        arms_locked = true;
    }
    if groups.contains("legL") {
        pose.foot_ik_l = overlay.foot_ik_l;
    }
    if groups.contains("legR") {
        pose.foot_ik_r = overlay.foot_ik_r;
    }
    if groups.contains("squash") {
        pose.squash_stretch = overlay.squash_stretch;
    }
    if tl.hand_pose.is_none() {
        tl.hand_pose = meta.0;
    }
    if tl.hand_l_pose.is_none() {
        tl.hand_l_pose = meta.1;
    }
    if tl.hand_r_pose.is_none() {
        tl.hand_r_pose = meta.2;
    }
    (arms_locked, head_locked)
}

/// Applies `layerMode: "overlay"` channel motion onto an existing base locomotion/clip pose without
/// overwriting unrelated legs or root travel. Returns `(arms_locked, head_locked)`.
pub fn apply_channel_motion_overlay(
    pose: &mut SkeletonPose,
    cm: &CompiledChannelMotion,
    reg: &ControlChannels,
    tl: &mut ActorTimelineState,
    a_props: RigProportions,
    scale: f32,
    t: f32,
) -> (bool, bool) {
    let (rig_pose, (_, cm_hp, cm_hl, cm_hr)) = cm.sample_with_meta(reg, t);
    let overlay = solve_control_rig_pose(rig_pose, tl.pos, tl.yaw_deg.to_radians(), a_props, scale);

    let mut groups: HashSet<&str> = HashSet::new();
    for tr in &cm.doc.tracks {
        if let Ok(idx) = reg.index_of(&tr.ch) {
            if let Some(def) = reg.get(idx) {
                groups.insert(def.group.as_str());
            }
        }
    }
    let locks = apply_rig_pose_group_mask(pose, &overlay, None, &groups, (cm_hp, cm_hl, cm_hr), tl);
    let custom_vals = cm.sample_custom_bone_values(t);
    crate::custom_bone_channels::apply_bone_channel_euler_deltas(pose, &custom_vals);
    locks
}

/// Applies `controlRigLayerMode: "overlay"` onto an existing beat pose using all 33 active non-default bone groups.
pub fn apply_control_rig_keys_overlay(
    pose: &mut SkeletonPose,
    keys: &[ControlRigKeyframe],
    reg: &ControlChannels,
    tl: &mut ActorTimelineState,
    a_props: RigProportions,
    scale: f32,
    t: f32,
) -> (bool, bool) {
    if keys.is_empty() {
        return (false, false);
    }
    let overlay =
        evaluate_control_rig_pose(keys, t, tl.pos, tl.yaw_deg.to_radians(), a_props, scale);
    let (_, hp, hl, hr) = sample_control_rig_meta(keys, t);
    let mut groups: HashSet<&str> = HashSet::new();
    for slot in 0..33 {
        let def_val = reg.get(slot).map_or(0.0, |c| c.default);
        if keys
            .iter()
            .any(|k| k.pose.get(slot).is_some_and(|v| (v - def_val).abs() > 1e-4))
        {
            if let Some(ch_def) = reg.get(slot) {
                groups.insert(ch_def.group.as_str());
            }
        }
    }
    apply_rig_pose_group_mask(pose, &overlay, None, &groups, (hp, hl, hr), tl)
}

/// Class-B smooth entry/exit blend window (seconds) for beat semantic `focusTarget`/`reachProp`.
const SEMANTIC_BLEND_SEC: f32 = 0.45;
/// Class-B lateral half-separation (meters) when `reachHand = "both"` grasps a prop without side collisions.
const BOTH_HANDS_HALF_SPAN_M: f32 = 0.14;

/// Applies beat-level `focusTarget` (look-at) and `reachProp` (2-bone hand IK) semantic actions
/// with smooth entry/exit beat-boundary envelopes and separated dual-hand grips for `both`.
/// Returns `true` when `focusTarget` controlled the head/neck orientation.
pub fn apply_beat_semantic_targets(
    pose: &mut SkeletonPose,
    tl: &ActorTimelineState,
    actor_id: &str,
    actors: &[ActorSpec],
    timeline: &[TimelineBeat],
    prop_map: &HashMap<String, &PropSpec>,
    resolved_props: Option<&HashMap<String, (Vec3, Quat, f32)>>,
    a_props: RigProportions,
    scale: f32,
    t: f32,
) -> bool {
    let dur = tl.beat_dur.max(1e-3);
    let ramp = SEMANTIC_BLEND_SEC.min(dur * 0.35).max(1e-4);
    let w_in = crate::motion::eval_ease(Some("in_out_cubic"), (tl.local_t / ramp).clamp(0.0, 1.0));
    let rem = (dur - tl.local_t).max(0.0);
    let w_out = crate::motion::eval_ease(Some("in_out_cubic"), (rem / ramp).clamp(0.0, 1.0));
    let sem_w = w_in.min(w_out).clamp(0.0, 1.0);
    if sem_w <= 1e-4 {
        return false;
    }

    let resolve_prop_entry = |id: &str| -> Option<(Vec3, f32)> {
        if let Some(rmap) = resolved_props {
            if let Some(&(wp, _, ws)) = rmap.get(id) {
                return Some((wp, ws));
            }
        }
        prop_map.get(id).map(|p| {
            let (wp, _, ws) = evaluate_prop_transform(p, t);
            (wp, ws)
        })
    };

    let resolve_target_pos = |id: &str, height_hint: f32| -> Option<Vec3> {
        if let Some((wp, _)) = resolve_prop_entry(id) {
            return Some(wp + Vec3::new(0.0, height_hint, 0.0));
        }
        actors
            .iter()
            .find(|a| a.id == id && a.id != actor_id)
            .map(|other| {
                let otl = evaluate_actor_timeline(other, timeline, prop_map, t);
                otl.pos + Vec3::new(0.0, 1.35 * other.scale.max(0.2), 0.0)
            })
    };

    let mut did_focus = false;
    if let Some(ref fid) = tl.focus_target {
        if let Some(target_pos) = resolve_target_pos(fid.trim(), 0.25) {
            let head_origin = pose.root_pos
                + Vec3::new(
                    0.0,
                    (a_props.pelvis_height
                        + a_props.spine_lower_len
                        + a_props.spine_upper_len
                        + a_props.neck_len)
                        * scale.max(0.2),
                    0.0,
                );
            let to = target_pos - head_origin;
            let horiz = Vec3::new(to.x, 0.0, to.z);
            if horiz.length_squared() > 1e-4 {
                let target_yaw = horiz.x.atan2(horiz.z);
                let mut rel_yaw = target_yaw - pose.root_yaw_rad;
                while rel_yaw > std::f32::consts::PI {
                    rel_yaw -= std::f32::consts::TAU;
                }
                while rel_yaw < -std::f32::consts::PI {
                    rel_yaw += std::f32::consts::TAU;
                }
                let clamped_yaw = rel_yaw.clamp(-65.0f32.to_radians(), 65.0f32.to_radians());
                let pitch = (-to.y)
                    .atan2(horiz.length())
                    .clamp(-38.0f32.to_radians(), 38.0f32.to_radians());
                let tgt_neck =
                    Quat::from_euler(EulerRot::YXZ, clamped_yaw * 0.38, pitch * 0.38, 0.0);
                let tgt_head =
                    Quat::from_euler(EulerRot::YXZ, clamped_yaw * 0.62, pitch * 0.62, 0.0);
                pose.local_rot[BoneId::Neck.idx()] =
                    pose.local_rot[BoneId::Neck.idx()].slerp(tgt_neck, sem_w);
                pose.local_rot[BoneId::Head.idx()] =
                    pose.local_rot[BoneId::Head.idx()].slerp(tgt_head, sem_w);
                did_focus = sem_w > 0.35;
            }
        }
    }

    if let Some(ref rp) = tl.reach_prop {
        let key = rp.trim();
        if let (Some(prop), Some((p_pos, p_scale))) = (prop_map.get(key), resolve_prop_entry(key)) {
            let top_y = prop.seat_height.unwrap_or(0.0) * p_scale;
            let goal = p_pos + Vec3::new(0.0, top_y, 0.0);
            let rot_y = Quat::from_rotation_y(pose.root_yaw_rad);
            let char_back = (rot_y * Vec3::NEG_Z).normalize();
            let char_right = (rot_y * Vec3::X).normalize();
            let mode = tl
                .reach_hand
                .as_deref()
                .unwrap_or("right")
                .trim()
                .to_ascii_lowercase();
            let skel_cur = crate::skeleton::WorldSkeleton::solve(pose, a_props, scale);
            let half_span = (BOTH_HANDS_HALF_SPAN_M * p_scale.max(0.5)).clamp(0.08, 0.24);
            if mode == "left" || mode == "both" {
                let raw_goal = if mode == "both" {
                    goal - char_right * half_span
                } else {
                    goal
                };
                let hand_cur = skel_cur.bone_pos(BoneId::HandL);
                pose.hand_ik_l = Some(HandIkTarget {
                    world_pos: hand_cur.lerp(raw_goal, sem_w),
                    pole_dir: (char_back - char_right * 0.45).normalize(),
                });
            }
            if mode == "right" || mode == "both" {
                let raw_goal = if mode == "both" {
                    goal + char_right * half_span
                } else {
                    goal
                };
                let hand_cur = skel_cur.bone_pos(BoneId::HandR);
                pose.hand_ik_r = Some(HandIkTarget {
                    world_pos: hand_cur.lerp(raw_goal, sem_w),
                    pole_dir: (char_back + char_right * 0.45).normalize(),
                });
            }
        }
    }
    did_focus
}
