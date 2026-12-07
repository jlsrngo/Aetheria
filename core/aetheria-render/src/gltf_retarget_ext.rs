//! Modular VRM / glTF retarget extensions:
//! - VRM `leftEye` / `rightEye` bone look conjugation
//! - `HandPose` declarative finger curling reusing `hand_rig::finger_profile`
//! - Profile-driven multi-segment articulated chain CCD IK via `ik::solve_ccd_ik_chain`
//! - Post-smoothing 2-bone leg IK grounding preventing floor hover/penetration

use crate::face_atlas::FaceState;
use crate::gltf_model::LoadedGltfModel;
use crate::hand_rig::{finger_profile, HandPose};
use crate::ik::{solve_ccd_ik_chain, solve_two_bone_ik, JointLimits};
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{EulerRot, Mat4, Quat, Vec3};

/// Rotates VRM `leftEye` / `rightEye` nodes from normalized `FaceState.look` in parent-local rest frame.
pub(crate) fn apply_eye_bone_look(model: &LoadedGltfModel, face: &FaceState, node_r: &mut [Quat]) {
    let lx = face.look[0].clamp(-1.0, 1.0);
    let ly = face.look[1].clamp(-1.0, 1.0);
    if lx.abs() <= 1e-4 && ly.abs() <= 1e-4 {
        return;
    }
    let delta_world = Quat::from_euler(EulerRot::YXZ, lx * 0.22, -ly * 0.14, 0.0);
    for eye_ni in [model.left_eye_node, model.right_eye_node]
        .into_iter()
        .flatten()
    {
        if eye_ni >= node_r.len() || eye_ni >= model.nodes.len() {
            continue;
        }
        let parent_rest_w = model.nodes[eye_ni]
            .parent
            .and_then(|p| model.rest_world_rots.get(p).copied())
            .unwrap_or(Quat::IDENTITY);
        let delta_local = (parent_rest_w.inverse() * delta_world * parent_rest_w).normalize();
        node_r[eye_ni] = (delta_local * model.nodes[eye_ni].rest_r).normalize();
    }
}

/// Computes `(curl_rad, spread_z)` for a VRM/Rigify finger segment from explicit `HandPose`
/// or organic context-aware relaxation when `HandPose::Relaxed`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_finger_curl_and_splay(
    hand_pose: HandPose,
    nm: &str,
    is_left: bool,
    is_proximal: bool,
    seg_mul: f32,
    is_robo: bool,
    is_joy_dance: bool,
    global_t: f32,
    hand_raise: f32,
    talk_cadence: f32,
    is_walking: bool,
) -> (f32, f32) {
    let (finger_idx, rest_curl, splay_dir) = if nm.contains("thumb") {
        (0.0f32, 0.26f32, 0.12f32)
    } else if nm.contains("index") {
        (1.0f32, 0.40f32, 0.08f32)
    } else if nm.contains("middle") {
        (2.0f32, 0.52f32, 0.0f32)
    } else if nm.contains("ring") {
        (3.0f32, 0.64f32, -0.07f32)
    } else {
        (4.0f32, 0.74f32, -0.14f32)
    };

    if is_robo {
        let wave = (global_t * 2.1 - finger_idx * 0.48).sin();
        let grip = 0.48 + wave * 0.36;
        let splay = if is_proximal {
            splay_dir * (0.35 - wave * 0.55)
        } else {
            0.0
        };
        return ((grip * seg_mul).clamp(0.05, 1.18), splay);
    }

    let side_phase = if is_left { 0.0 } else { 1.6 };
    let ripple = (global_t * 3.2 + side_phase - finger_idx * 0.38).sin();

    // Explicit non-relaxed HandPose overrides default heuristic curling
    if hand_pose != HandPose::Relaxed {
        let (fingers, (t_abd, t_prox, t_dist)) = finger_profile(hand_pose);
        let (curl, raw_splay) = if nm.contains("thumb") {
            let base = if is_proximal { t_prox } else { t_dist };
            (
                base + ripple * 0.03,
                if is_proximal { t_abd * 0.35 } else { 0.0 },
            )
        } else {
            let idx = (finger_idx as usize).saturating_sub(1).min(3);
            let fa = fingers[idx];
            let base = if is_proximal {
                fa.curl_prox
            } else {
                fa.curl_dist
            };
            let sign = if is_left { 1.0 } else { -1.0 };
            (
                (base * 0.86 * seg_mul) + ripple * 0.025,
                if is_proximal { sign * fa.splay } else { 0.0 },
            )
        };
        return (curl.clamp(0.02, 1.42), raw_splay);
    }

    let walk_flex = if is_walking {
        (global_t * 5.2 + side_phase - finger_idx * 0.28).sin() * 0.18
    } else {
        0.0
    };
    let joy_t = global_t % 6.0;
    let joy_fist = is_joy_dance && (2.15..3.75).contains(&joy_t);
    let joy_open_wave = is_joy_dance && is_left && ((0.95..2.15).contains(&joy_t) || joy_t >= 3.75);
    let (target_curl, open_amt) = if joy_fist {
        let fist_base = if nm.contains("thumb") { 0.85 } else { 1.18 };
        (fist_base + ripple * 0.05, 0.0f32)
    } else if joy_open_wave {
        (0.05 + ripple.abs() * 0.08, 1.0f32)
    } else {
        let oa = (hand_raise * 0.88 + talk_cadence * 0.55).clamp(0.0, 0.92);
        let tc = rest_curl * (1.0 - oa * 0.82) + ripple * (0.14 + oa * 0.08) + walk_flex;
        (tc, oa)
    };
    let splay = if is_proximal {
        let sign = if is_left { 1.0 } else { -1.0 };
        if joy_fist {
            0.0
        } else {
            sign * splay_dir * (0.25 + open_amt * 1.25 + ripple * 0.25)
        }
    } else {
        0.0
    };
    ((target_curl * seg_mul).clamp(0.02, 1.42), splay)
}

/// Drives profile-defined 3-bone articulated companion chains (`[upper, fore, end]`) with
/// multi-bone CCD IK toward an expressive animated hover/gesture target.
pub(crate) fn apply_profile_chain_ccd_ik<F>(
    model: &LoadedGltfModel,
    chain_names: [&str; 3],
    skel: &WorldSkeleton,
    global_t: f32,
    action_name: &str,
    node_t: &[Vec3],
    node_r: &mut [Quat],
    node_s: &[Vec3],
    compute_mats: F,
) where
    F: Fn(&LoadedGltfModel, &[Vec3], &[Quat], &[Vec3]) -> Vec<Mat4>,
{
    let find_node = |substr: &str| -> Option<usize> {
        let needle = substr.to_ascii_lowercase();
        model
            .nodes
            .iter()
            .position(|n| n.name.to_ascii_lowercase().contains(&needle))
    };
    let (Some(ui), Some(fi), Some(hi)) = (
        find_node(chain_names[0]),
        find_node(chain_names[1]),
        find_node(chain_names[2]),
    ) else {
        return;
    };
    let wm = compute_mats(model, node_t, node_r, node_s);
    let p0 = wm[ui].w_axis.truncate();
    let p1 = wm[fi].w_axis.truncate();
    let p2 = wm[hi].w_axis.truncate();

    let o0 = p1 - p0;
    let o1 = p2 - p1;
    if o0.length_squared() < 1e-6 || o1.length_squared() < 1e-6 {
        return;
    }

    let is_joy = action_name.eq_ignore_ascii_case("joy_dance");
    let phase = if is_joy {
        global_t * 4.6
    } else {
        global_t * 1.85
    };
    let reach_amp = if is_joy { 0.085 } else { 0.032 };
    let hand_l_raise = ((skel.bone_pos(BoneId::HandL).y - skel.bone_pos(BoneId::UpperArmL).y)
        + 0.05)
        .clamp(0.0, 0.45);
    let target = p2
        + Vec3::new(
            phase.cos() * reach_amp,
            phase.sin().abs() * reach_amp * 0.8 + hand_l_raise * 0.18,
            0.055 + phase.sin() * reach_amp * 0.65,
        );

    let limits = [
        JointLimits {
            min_pitch: -0.95,
            max_pitch: 0.95,
            min_yaw: -0.85,
            max_yaw: 0.85,
        },
        JointLimits {
            min_pitch: -1.15,
            max_pitch: 0.85,
            min_yaw: -0.65,
            max_yaw: 0.65,
        },
    ];
    let (_rots, solved_pos) = solve_ccd_ik_chain(p0, &[o0, o1], &limits, target, 8);
    if solved_pos.len() < 3 {
        return;
    }

    let mut cur_wm = wm;
    let new_d0 = (solved_pos[1] - solved_pos[0]).normalize_or_zero();
    let old_d0 = o0.normalize_or_zero();
    if new_d0.length_squared() > 1e-6 && old_d0.length_squared() > 1e-6 {
        let dq0 = Quat::from_rotation_arc(old_d0, new_d0);
        let p_wrot = model.nodes[ui]
            .parent
            .and_then(|pi| cur_wm.get(pi))
            .map(|m| Quat::from_mat4(m).normalize())
            .unwrap_or(Quat::IDENTITY);
        let u_wrot = Quat::from_mat4(&cur_wm[ui]).normalize();
        let next_w = (dq0 * u_wrot).normalize();
        node_r[ui] = (p_wrot.inverse() * next_w).normalize();
        cur_wm = compute_mats(model, node_t, node_r, node_s);
    }

    let old_d1 = (cur_wm[hi].w_axis.truncate() - cur_wm[fi].w_axis.truncate()).normalize_or_zero();
    let new_d1 = (solved_pos[2] - solved_pos[1]).normalize_or_zero();
    if new_d1.length_squared() > 1e-6 && old_d1.length_squared() > 1e-6 {
        let dq1 = Quat::from_rotation_arc(old_d1, new_d1);
        let p_wrot = model.nodes[fi]
            .parent
            .and_then(|pi| cur_wm.get(pi))
            .map(|m| Quat::from_mat4(m).normalize())
            .unwrap_or(Quat::IDENTITY);
        let f_wrot = Quat::from_mat4(&cur_wm[fi]).normalize();
        let next_w = (dq1 * f_wrot).normalize();
        node_r[fi] = (p_wrot.inverse() * next_w).normalize();
    }
}

/// Runs analytic 2-bone IK on `Thigh -> Shin -> Foot` after inertial joint smoothing so
/// temporal slerp never causes feet to float above or dip below their pre-smoothed floor contacts.
pub(crate) fn apply_post_smooth_leg_ik_grounding<F>(
    model: &LoadedGltfModel,
    pre_mats: &[Mat4],
    node_t: &[Vec3],
    node_r: &mut [Quat],
    node_s: &[Vec3],
    compute_mats: F,
) where
    F: Fn(&LoadedGltfModel, &[Vec3], &[Quat], &[Vec3]) -> Vec<Mat4>,
{
    let mut post_mats = compute_mats(model, node_t, node_r, node_s);

    let pre_fl_y = model
        .humanoid_map
        .get(&BoneId::FootL)
        .and_then(|&i| pre_mats.get(i))
        .map(|m| m.w_axis.y);
    let pre_fr_y = model
        .humanoid_map
        .get(&BoneId::FootR)
        .and_then(|&i| pre_mats.get(i))
        .map(|m| m.w_axis.y);
    let lowest_pre_y = match (pre_fl_y, pre_fr_y) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return,
    };

    for (thigh_b, shin_b, foot_b) in [
        (BoneId::ThighL, BoneId::ShinL, BoneId::FootL),
        (BoneId::ThighR, BoneId::ShinR, BoneId::FootR),
    ] {
        let (Some(&ti), Some(&si), Some(&fi)) = (
            model.humanoid_map.get(&thigh_b),
            model.humanoid_map.get(&shin_b),
            model.humanoid_map.get(&foot_b),
        ) else {
            continue;
        };
        let target_ankle = pre_mats[fi].w_axis.truncate();
        // Ground-contact weighting: strongest within 12cm of lowest pre-smoothed sole
        let h_above = (target_ankle.y - lowest_pre_y).max(0.0);
        let weight = (1.0 - (h_above / 0.12).clamp(0.0, 1.0)).powi(2);
        if weight <= 0.05 {
            continue;
        }

        let hip = post_mats[ti].w_axis.truncate();
        let knee = post_mats[si].w_axis.truncate();
        let ankle = post_mats[fi].w_axis.truncate();
        if (ankle - target_ankle).length() < 0.0015 {
            continue;
        }

        let l1 = (knee - hip).length().max(0.05);
        let l2 = (ankle - knee).length().max(0.05);
        let blended_target = ankle.lerp(target_ankle, weight);
        let raw_pole = knee - 0.5 * (hip + ankle);
        let pole = if raw_pole.length_squared() > 1e-6 {
            raw_pole.normalize()
        } else {
            Vec3::Z
        };

        let res = solve_two_bone_ik(hip, blended_target, l1, l2, pole);
        let u0 = (knee - hip).normalize_or_zero();
        let u1 = (res.mid_pos - hip).normalize_or_zero();
        let v0 = (ankle - knee).normalize_or_zero();
        let v1 = (res.end_pos - res.mid_pos).normalize_or_zero();
        if u0.length_squared() < 1e-6
            || u1.length_squared() < 1e-6
            || v0.length_squared() < 1e-6
            || v1.length_squared() < 1e-6
        {
            continue;
        }

        let dq_upper = Quat::from_rotation_arc(u0, u1);
        let hip_parent_wrot = model.nodes[ti]
            .parent
            .and_then(|p| post_mats.get(p))
            .map(|m| Quat::from_mat4(m).normalize())
            .unwrap_or(Quat::IDENTITY);
        let wrot_thigh = Quat::from_mat4(&post_mats[ti]).normalize();
        let new_wrot_thigh = (dq_upper * wrot_thigh).normalize();
        node_r[ti] = (hip_parent_wrot.inverse() * new_wrot_thigh).normalize();

        let v_after = (dq_upper * v0).normalize_or_zero();
        let dq_lower = Quat::from_rotation_arc(v_after, v1);
        let wrot_shin = Quat::from_mat4(&post_mats[si]).normalize();
        let new_wrot_shin = (dq_lower * dq_upper * wrot_shin).normalize();
        let shin_parent_wrot = if model.nodes[si].parent == Some(ti) {
            new_wrot_thigh
        } else {
            model.nodes[si]
                .parent
                .and_then(|p| post_mats.get(p))
                .map(|m| Quat::from_mat4(m).normalize())
                .unwrap_or(new_wrot_thigh)
        };
        node_r[si] = (shin_parent_wrot.inverse() * new_wrot_shin).normalize();
        post_mats = compute_mats(model, node_t, node_r, node_s);
    }
}
