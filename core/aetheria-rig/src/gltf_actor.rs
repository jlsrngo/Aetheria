//! Skeletal 4-bone Linear Blend Skinning, BlendShape expression/lip-sync morphing,
//! humanoid `WorldSkeleton` retargeting, and MToon GPU emitter for `.glb` / `.vrm` actors.

use crate::character::MESH_GROUND_QUAD;
use crate::face_atlas::{FaceState, Viseme};
use crate::gltf_model::{GltfAnimClip, GltfChannelValues, GltfPrimitive, LoadedGltfModel};
use crate::gltf_retarget_ext::{
    apply_eye_bone_look, apply_post_smooth_leg_ik_grounding, apply_robo_chain_ccd_ik,
    resolve_finger_curl_and_splay,
};
use crate::hand_rig::HandPose;
use crate::mesh::{MeshData, Vertex};
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::skeleton::{BoneId, WorldSkeleton};
use crate::vrm_extensions::{evaluate_vrm_expressions, EvaluatedVrmExpressions};
use crate::vrm_spring::{apply_vrm_spring_bones_stateful, VrmSpringRuntime};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn gltf_tex_key(cache_id: &str, tex_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_7E81u64.hash(&mut h);
    cache_id.hash(&mut h);
    tex_idx.hash(&mut h);
    h.finish()
}

fn gltf_mesh_key(actor_id: &str, node_idx: usize, prim_idx: usize) -> u64 {
    let mut h = DefaultHasher::new();
    0x617F_3E54u64.hash(&mut h);
    actor_id.hash(&mut h);
    node_idx.hash(&mut h);
    prim_idx.hash(&mut h);
    h.finish()
}

fn sample_keyframe_index(times: &[f32], t: f32) -> (usize, usize, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let hi = times.partition_point(|&kt| kt <= t).clamp(1, last);
    let lo = hi - 1;
    let span = (times[hi] - times[lo]).max(1e-6);
    (lo, hi, ((t - times[lo]) / span).clamp(0.0, 1.0))
}

fn apply_embedded_clip(
    clip: &GltfAnimClip,
    local_t_sec: f32,
    node_t: &mut [Vec3],
    node_r: &mut [Quat],
    node_s: &mut [Vec3],
) {
    let t = if clip.duration > 1e-4 {
        local_t_sec.rem_euclid(clip.duration)
    } else {
        0.0
    };
    for ch in &clip.channels {
        if ch.node_idx >= node_t.len() || ch.times.is_empty() {
            continue;
        }
        let (lo, hi, alpha) = sample_keyframe_index(&ch.times, t);
        match &ch.values {
            GltfChannelValues::Translations(vs) if hi < vs.len() => {
                node_t[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            GltfChannelValues::Rotations(qs) if hi < qs.len() => {
                node_r[ch.node_idx] = qs[lo].slerp(qs[hi], alpha).normalize();
            }
            GltfChannelValues::Scales(vs) if hi < vs.len() => {
                node_s[ch.node_idx] = vs[lo].lerp(vs[hi], alpha);
            }
            _ => {}
        }
    }
}

/// Retargets Aetheria `WorldSkeleton` joint rotations & pelvis weight-shift onto a VRM / Mixamo humanoid hierarchy,
/// plus expressive context-aware cascading finger animation and organic secondary sway on mechanical/backpack joints.
fn apply_world_skeleton_retarget(
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
    global_t: f32,
    action_name: &str,
    face: &FaceState,
    hand_l: HandPose,
    hand_r: HandPose,
    node_t: &mut [Vec3],
    node_r: &mut [Quat],
) {
    let root_rot_inv = skel.bone_rot(BoneId::Root).inverse();
    let pairs: &[(BoneId, Option<BoneId>)] = &[
        (BoneId::Pelvis, None),
        (BoneId::SpineLower, Some(BoneId::Pelvis)),
        (BoneId::SpineUpper, Some(BoneId::SpineLower)),
        (BoneId::Neck, Some(BoneId::SpineUpper)),
        (BoneId::Head, Some(BoneId::Neck)),
        (BoneId::ClavicleL, Some(BoneId::SpineUpper)),
        (BoneId::UpperArmL, Some(BoneId::ClavicleL)),
        (BoneId::ForeArmL, Some(BoneId::UpperArmL)),
        (BoneId::HandL, Some(BoneId::ForeArmL)),
        (BoneId::ClavicleR, Some(BoneId::SpineUpper)),
        (BoneId::UpperArmR, Some(BoneId::ClavicleR)),
        (BoneId::ForeArmR, Some(BoneId::UpperArmR)),
        (BoneId::HandR, Some(BoneId::ForeArmR)),
        (BoneId::ThighL, Some(BoneId::Pelvis)),
        (BoneId::ShinL, Some(BoneId::ThighL)),
        (BoneId::FootL, Some(BoneId::ShinL)),
        (BoneId::ThighR, Some(BoneId::Pelvis)),
        (BoneId::ShinR, Some(BoneId::ThighR)),
        (BoneId::FootR, Some(BoneId::ShinR)),
    ];

    // Detect X-axis handedness mismatch between WorldSkeleton (UpperArmR on +X) and VRM/glTF
    // (where VRM 1.0 rightUpperArm is on -X). When mirrored across YZ, (qx, qy, qz, qw) -> (qx, -qy, -qz, qw).
    let mirror_x = model
        .humanoid_map
        .get(&BoneId::UpperArmR)
        .and_then(|&ri| model.humanoid_map.get(&BoneId::ForeArmR).map(|&fi| (ri, fi)))
        .is_some_and(|(ri, fi)| (model.rest_world_rots[ri] * model.nodes[fi].rest_t).x < -0.02);

    // Transfer pelvis vertical bounce & lateral weight shift into VRM hips (so body breathes & bounces naturally!)
    if let Some(&pel_ni) = model.humanoid_map.get(&BoneId::Pelvis) {
        let local_pel = root_rot_inv * (skel.bone_pos(BoneId::Pelvis) - skel.bone_pos(BoneId::Root));
        let rest_pel_y = skel.props.pelvis_height * skel.scale;
        let dy = (local_pel.y - rest_pel_y).clamp(-0.22, 0.14);
        let dx = if mirror_x { -local_pel.x } else { local_pel.x }.clamp(-0.08, 0.08);
        let model_scale = (model.rest_height_m / (1.65 * skel.scale.max(0.1))).clamp(0.4, 2.0);
        node_t[pel_ni] = model.nodes[pel_ni].rest_t + Vec3::new(dx * model_scale, dy * model_scale, 0.0);
    }

    // Organic overlapping-action breathing & micro-sway phases (prevents stiff/robotic posture)
    let breath = (global_t * 1.85).sin();
    let breath_lag1 = (global_t * 1.85 - 0.45).sin();
    let breath_lag2 = (global_t * 1.85 - 0.90).sin();
    let sway_slow = (global_t * 0.95).sin();
    let sway_lag1 = (global_t * 0.95 - 0.55).sin();
    let sway_lag2 = (global_t * 0.95 - 1.10).sin();

    let arm_t_to_down = |uarm: BoneId, farm: BoneId| -> Quat {
        if let (Some(&ni), Some(&ci)) = (model.humanoid_map.get(&uarm), model.humanoid_map.get(&farm))
        {
            let vrm_arm_dir =
                (model.rest_world_rots[ni] * model.nodes[ci].rest_t).normalize_or_zero();
            if vrm_arm_dir.length_squared() > 0.5 {
                return Quat::from_rotation_arc(vrm_arm_dir, Vec3::NEG_Y);
            }
        }
        Quat::IDENTITY
    };
    let t_to_down_l = arm_t_to_down(BoneId::UpperArmL, BoneId::ForeArmL);
    let t_to_down_r = arm_t_to_down(BoneId::UpperArmR, BoneId::ForeArmR);

    for &(bid, parent_bid) in pairs {
        let Some(&ni) = model.humanoid_map.get(&bid) else {
            continue;
        };
        let parent_world_a = parent_bid
            .map(|pb| skel.bone_rot(pb))
            .unwrap_or_else(|| skel.bone_rot(BoneId::Root));
        let mut delta_actor = if parent_bid.is_none() {
            (root_rot_inv * skel.bone_rot(bid)).normalize()
        } else {
            (parent_world_a.inverse() * skel.bone_rot(bid)).normalize()
        };
        if mirror_x {
            delta_actor = Quat::from_xyzw(delta_actor.x, -delta_actor.y, -delta_actor.z, delta_actor.w);
        }

        // VRM/Mixamo rest pose is typically T-pose (arms ±X), whereas WorldSkeleton rest pose
        // hangs arms down (-Y). UpperArm absorbs `t_to_down`, so ForeArm & Hand must conjugate
        // in that post-T-to-down A-pose parent frame instead of the raw T-pose parent frame.
        if bid == BoneId::UpperArmL {
            delta_actor = (delta_actor * t_to_down_l).normalize();
        } else if bid == BoneId::UpperArmR {
            delta_actor = (delta_actor * t_to_down_r).normalize();
        }

        // Layered secondary life (relaxed shoulders, soft knees, breathing, contrapposto hip/spine sway, alive head, soft elbows/wrists)
        let life_delta = match bid {
            BoneId::Pelvis => Quat::from_euler(EulerRot::YXZ, breath * 0.020, 0.015, 0.0),
            BoneId::SpineLower => Quat::from_euler(EulerRot::YXZ, 0.0, 0.025 + breath * 0.028, -sway_slow * 0.026),
            BoneId::SpineUpper => Quat::from_euler(EulerRot::YXZ, sway_lag1 * 0.032, 0.02 + breath_lag1 * 0.036, sway_lag1 * 0.022),
            BoneId::Neck => Quat::from_euler(EulerRot::YXZ, sway_lag2 * 0.04, breath_lag2 * 0.028, sway_lag2 * 0.03),
            BoneId::Head => Quat::from_euler(
                EulerRot::YXZ,
                (global_t * 0.75 + 0.4).sin() * 0.075,
                breath_lag2 * 0.035,
                sway_lag2 * 0.055,
            ),
            // Gentle relaxed shoulder drop + breathing rise (prevents rigid T-bar shoulders)
            BoneId::ClavicleL => Quat::from_rotation_z(-0.055 + breath * 0.038),
            BoneId::ClavicleR => Quat::from_rotation_z(0.055 - breath * 0.038),
            BoneId::ForeArmL | BoneId::ForeArmR => Quat::from_rotation_x(-0.10 + breath_lag1 * 0.04),
            // Overlapping wrist follow-through so hands feel soft & fluid, never rigid paddles
            BoneId::HandL => Quat::from_euler(
                EulerRot::YXZ,
                sway_lag2 * 0.06,
                0.06 + breath_lag2 * 0.09,
                -0.06 + (global_t * 2.2 - 0.8).sin() * 0.06,
            ),
            BoneId::HandR => Quat::from_euler(
                EulerRot::YXZ,
                -sway_lag2 * 0.06,
                0.06 + breath_lag2 * 0.09,
                0.06 - (global_t * 2.2 - 0.8).sin() * 0.06,
            ),
            // Subtle relaxed knee softness in idle only (never distort active IK legs in walk/joy_dance!)
            BoneId::ThighL | BoneId::ThighR if action_name.eq_ignore_ascii_case("idle") => {
                Quat::from_rotation_x(-0.035)
            }
            BoneId::ShinL | BoneId::ShinR if action_name.eq_ignore_ascii_case("idle") => {
                Quat::from_rotation_x(0.065)
            }
            _ => Quat::IDENTITY,
        };
        if life_delta != Quat::IDENTITY {
            delta_actor = (delta_actor * life_delta).normalize();
        }

        // Conjugate `delta_actor` from actor-world space into glTF node `ni`'s parent-local space
        let parent_rest_world_r = model.nodes[ni]
            .parent
            .and_then(|p| model.rest_world_rots.get(p).copied())
            .unwrap_or(Quat::IDENTITY);
        let eff_parent_rest = match bid {
            BoneId::ForeArmL | BoneId::HandL => (t_to_down_l * parent_rest_world_r).normalize(),
            BoneId::ForeArmR | BoneId::HandR => (t_to_down_r * parent_rest_world_r).normalize(),
            _ => parent_rest_world_r,
        };
        let delta_parent_local =
            (eff_parent_rest.inverse() * delta_actor * eff_parent_rest).normalize();
        node_r[ni] = (delta_parent_local * model.nodes[ni].rest_r).normalize();
    }

    // Articulated organic poise & cascading overlapping-action wave for backpack mechanical extension + relaxed fingers
    let r_b0 = (global_t * 1.65).sin();
    let r_b1 = (global_t * 1.65 - 0.45).sin();
    let r_b2 = (global_t * 1.65 - 0.90).sin();
    let r_b3 = (global_t * 1.65 - 1.35).sin();
    let r_s0 = (global_t * 1.05 + 0.6).cos();
    let r_s1 = (global_t * 1.05 + 0.15).cos();
    let r_s2 = (global_t * 1.05 - 0.30).cos();

    // Detect backpack mechanical arm T-pose rest direction (e.g. +X) and lower to -Y A-pose frame
    let robo_t_to_down = model
        .nodes
        .iter()
        .enumerate()
        .find(|(_, n)| n.name.to_ascii_lowercase().contains("robo_upper_arm"))
        .and_then(|(ui, _)| {
            model
                .nodes
                .iter()
                .find(|cn| {
                    cn.parent == Some(ui)
                        && cn.name.to_ascii_lowercase().contains("robo_forearm")
                })
                .map(|cn| (model.rest_world_rots[ui] * cn.rest_t).normalize_or_zero())
        })
        .filter(|d| d.length_squared() > 0.5)
        .map(|d| Quat::from_rotation_arc(d, Vec3::NEG_Y))
        .unwrap_or(Quat::IDENTITY);

    let is_walk_act = action_name.eq_ignore_ascii_case("walk") || action_name.eq_ignore_ascii_case("run");
    let is_joy_dance = action_name.eq_ignore_ascii_case("joy_dance");
    let bag_bounce = if is_joy_dance {
        (global_t * 14.4 - 0.35).sin() * 0.11
    } else if is_walk_act {
        (global_t * 7.2 - 0.35).sin() * 0.055
    } else {
        r_b0 * 0.022
    };
    let bag_sway = if is_joy_dance {
        (global_t * 7.2 - 0.45).cos() * 0.14
    } else if is_walk_act {
        (global_t * 3.6 - 0.45).cos() * 0.065
    } else {
        r_s0 * 0.032
    };

    for (ni, node) in model.nodes.iter().enumerate() {
        let nm = node.name.to_ascii_lowercase();
        let (robo_world_delta, use_robo_apose_parent) = if nm == "bagpack" || nm == "backpack" {
            // Subtle weighted backpack jiggle & bounce synced to breathing and footsteps
            (
                Some(Quat::from_euler(EulerRot::YXZ, bag_sway * 0.7, bag_bounce, -bag_sway * 0.85)),
                false,
            )
        } else if nm.contains("bag_rope") {
            // Cascading pendulum sway on dangling backpack straps/ropes (.001 -> .002)
            let depth = if nm.contains(".002") { 2.0 } else if nm.contains(".001") { 1.0 } else { 0.0 };
            let side = if nm.contains("_l") { 1.0 } else { -1.0 };
            let rope_w = (global_t * 2.6 - depth * 0.55 + side * 0.7).sin();
            let walk_amp = if is_walk_act { 0.16 } else { 0.08 };
            (
                Some(Quat::from_euler(
                    EulerRot::YXZ,
                    rope_w * walk_amp * 0.5,
                    rope_w * walk_amp * (1.0 + depth * 0.35),
                    side * rope_w * walk_amp * 0.65,
                )),
                false,
            )
        } else if nm.contains("hair_sub") {
            let sub_depth = if nm.contains(".001") { 1.4 } else { 0.85 };
            let sub_w = (global_t * 3.8 - sub_depth * 0.45).sin();
            (
                Some(Quat::from_euler(
                    EulerRot::YXZ,
                    sub_w * 0.08 * sub_depth,
                    bag_bounce * 1.8 * sub_depth + sub_w * 0.12,
                    bag_sway * 1.4 * sub_depth,
                )),
                false,
            )
        } else if nm.contains("robo_root_pole") {
            (
                Some(Quat::from_euler(EulerRot::YXZ, r_s0 * 0.08 + bag_sway * 0.6, r_b0 * 0.06 + bag_bounce, r_b0 * 0.05)),
                false,
            )
        } else if nm.contains("robo_shoulder") {
            // Keep mecha companion arm cleanly swept behind back so it never clips human arms/chest during turns
            let back_yaw = 0.72f32;
            (
                Some(Quat::from_euler(
                    EulerRot::YXZ,
                    back_yaw + r_s0 * 0.08 + bag_sway * 0.4,
                    0.16 + r_b0 * 0.06 + bag_bounce * 0.8,
                    -0.18 + r_b0 * 0.05,
                )),
                false,
            )
        } else if nm.contains("robo_upper_arm") {
            let out_roll = 0.48f32;
            let poise = Quat::from_euler(
                EulerRot::YXZ,
                0.28 + r_s1 * 0.08,
                0.44 + r_b1 * 0.08 + bag_bounce * 0.7,
                out_roll + r_b1 * 0.08 + bag_sway * 0.4,
            );
            (Some((poise * robo_t_to_down).normalize()), false)
        } else if nm.contains("robo_forearm") {
            let pitch_f = if is_joy_dance { -1.25 } else { -1.62 };
            (
                Some(Quat::from_euler(
                    EulerRot::YXZ,
                    -0.24 + r_s2 * 0.12,
                    pitch_f + r_b2 * 0.16 + bag_bounce * 1.2,
                    0.26 + r_b2 * 0.10,
                )),
                true,
            )
        } else if nm.contains("robo_hand") {
            (
                Some(Quat::from_euler(EulerRot::YXZ, r_s2 * 0.15, -0.18 + r_b3 * 0.16, r_b3 * 0.12)),
                true,
            )
        } else {
            (None, false)
        };

        if let Some(delta_w) = robo_world_delta {
            let parent_rest_world_r = node
                .parent
                .and_then(|p| model.rest_world_rots.get(p).copied())
                .unwrap_or(Quat::IDENTITY);
            let eff_parent_rest = if use_robo_apose_parent {
                (robo_t_to_down * parent_rest_world_r).normalize()
            } else {
                parent_rest_world_r
            };
            let delta_parent_local =
                (eff_parent_rest.inverse() * delta_w * eff_parent_rest).normalize();
            node_r[ni] = (delta_parent_local * model.nodes[ni].rest_r).normalize();
        } else if nm.contains("f_index") || nm.contains("f_middle") || nm.contains("f_ring") || nm.contains("f_pinky") || nm.contains("thumb") {
            // Context-aware, cascading organic finger animation (+localX curls INWARD toward palm in Rigify/VRM):
            // - Raised hand (wave): opens warmly with soft splay + cascading finger ripple
            // - Talking/gesturing: expressive open/close cadence with index-to-pinky wave
            // - Walking/idle: relaxed cup with living rhythmic flex & per-finger phase lag
            // - Mecha companion hand (`robo_f_*`): slow expressive cascading finger flex & grip breathing
            let is_robo = nm.contains("robo_");
            let is_left = nm.ends_with(".l") || nm.contains("_l");
            let is_proximal = nm.contains(".01") || nm.contains("proximal");
            let seg_mul = if nm.contains(".02") || nm.contains("intermediate") {
                1.25
            } else if nm.contains(".03") || nm.contains("distal") {
                0.80
            } else {
                0.92
            };

            let hand_r_raise = ((skel.bone_pos(BoneId::HandR).y - skel.bone_pos(BoneId::UpperArmR).y) + 0.08)
                .clamp(0.0, 0.36)
                / 0.36;
            let hand_l_raise = ((skel.bone_pos(BoneId::HandL).y - skel.bone_pos(BoneId::UpperArmL).y) + 0.08)
                .clamp(0.0, 0.36)
                / 0.36;
            let is_talking = face.mouth_open > 0.04 || action_name.eq_ignore_ascii_case("talk_gesture");
            let talk_cadence = if is_talking { 0.5 + 0.5 * (global_t * 4.4).sin() } else { 0.0 };
            let is_walking = action_name.eq_ignore_ascii_case("walk") || action_name.eq_ignore_ascii_case("run");
            let hand_raise = if is_left { hand_l_raise } else { hand_r_raise };
            let hp = if is_left { hand_l } else { hand_r };

            let (curl, spread_z) = resolve_finger_curl_and_splay(
                hp,
                &nm,
                is_left,
                is_proximal,
                seg_mul,
                is_robo,
                is_joy_dance,
                global_t,
                hand_raise,
                talk_cadence,
                is_walking,
            );

            let finger_q = Quat::from_euler(EulerRot::YXZ, 0.0, curl, spread_z);
            node_r[ni] = (node_r[ni] * finger_q).normalize();
        }
    }

    let rest_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();
    apply_robo_chain_ccd_ik(
        model,
        skel,
        global_t,
        action_name,
        node_t,
        node_r,
        &rest_s,
        compute_world_matrices,
    );
    apply_eye_bone_look(model, face, node_r);
}

fn compute_world_matrices(
    model: &LoadedGltfModel,
    node_t: &[Vec3],
    node_r: &[Quat],
    node_s: &[Vec3],
) -> Vec<Mat4> {
    let n = model.nodes.len();
    let mut mats = vec![Mat4::IDENTITY; n];
    let mut done = vec![false; n];

    fn resolve(
        i: usize,
        model: &LoadedGltfModel,
        nt: &[Vec3],
        nr: &[Quat],
        ns: &[Vec3],
        mats: &mut [Mat4],
        done: &mut [bool],
    ) {
        if done[i] {
            return;
        }
        let local_m = Mat4::from_scale_rotation_translation(ns[i], nr[i], nt[i]);
        if let Some(p) = model.nodes[i].parent {
            if p < model.nodes.len() && p != i {
                resolve(p, model, nt, nr, ns, mats, done);
                mats[i] = mats[p] * local_m;
                done[i] = true;
                return;
            }
        }
        mats[i] = local_m;
        done[i] = true;
    }

    for i in 0..n {
        resolve(i, model, node_t, node_r, node_s, &mut mats, &mut done);
    }
    mats
}

fn morph_weight_for_target(name: &str, face: &FaceState, global_t: f32, action_name: &str) -> f32 {
    let n = name.trim().to_ascii_lowercase();
    let expr = face.expr.trim().to_ascii_lowercase();
    let mo = face.mouth_open.clamp(0.0, 1.0);
    let is_joy = action_name.eq_ignore_ascii_case("joy_dance");

    // Smoothly ramped 4-beat facial animation for `joy_dance` (no binary 1-frame expression pops!)
    if is_joy {
        let jt = global_t % 6.0;
        let smooth_box = |a: f32, b: f32, r: f32| -> f32 {
            let in_w = ((jt - (a - r)) / (2.0 * r)).clamp(0.0, 1.0);
            let out_w = ((b + r - jt) / (2.0 * r)).clamp(0.0, 1.0);
            let s1 = in_w * in_w * (3.0 - 2.0 * in_w);
            let s2 = out_w * out_w * (3.0 - 2.0 * out_w);
            s1 * s2
        };
        let beat3_w = smooth_box(2.15, 3.75, 0.16);
        let beat2_sq = smooth_box(1.35, 1.95, 0.16);
        let eyes_closed = (beat3_w + beat2_sq).clamp(0.0, 1.0);
        let hop_laugh = 0.45 + 0.45 * (global_t * 6.8).sin().abs();

        if n == "eye_v" {
            return beat3_w * 0.95;
        }
        if n == "eye_smile" {
            return beat2_sq * 0.90;
        }
        if n == "face_happy" {
            return beat2_sq * 0.45;
        }
        if n == "eye_open" || n == "eye_brow_up" {
            return (1.0 - eyes_closed) * 0.75;
        }
        if n == "cheek" || n == "cheek_pop" {
            return 0.65 + 0.28 * beat3_w + 0.12 * hop_laugh;
        }
        if n == "lip_a" || n == "mouse_open" {
            return (hop_laugh * (0.75 + 0.25 * beat3_w)).clamp(0.28, 0.94);
        }
        if n == "mouth_wide" || n == "lip_up" {
            return 0.80;
        }
        if n == "look_left" {
            return (global_t * 1.4).sin().max(0.0) * 0.35;
        }
        if n == "look_right" {
            return (-(global_t * 1.4).sin()).max(0.0) * 0.35;
        }
        if n.contains("blink") || n == "eye_close" || n == "fcl_eye_close" {
            return (1.0 - eyes_closed) * face.blink.clamp(0.0, 1.0);
        }
        return 0.0;
    }

    if n == "aa" || n == "a" || n == "vrc.v_aa" || n == "fcl_mth_a" || n == "lip_a" || n == "mouse_open" {
        return if face.viseme == Viseme::A { mo.max(0.15) } else { 0.0 };
    }
    if n == "ih" || n == "i" || n == "vrc.v_ih" || n == "fcl_mth_i" || n == "lip_i" {
        return if face.viseme == Viseme::I { mo.max(0.15) } else { 0.0 };
    }
    if n == "ou" || n == "u" || n == "vrc.v_ou" || n == "fcl_mth_u" || n == "lip_u" {
        return if face.viseme == Viseme::U { mo.max(0.15) } else { 0.0 };
    }
    if n == "ee" || n == "e" || n == "vrc.v_e" || n == "fcl_mth_e" || n == "lip_e" {
        return if face.viseme == Viseme::E { mo.max(0.15) } else { 0.0 };
    }
    if n == "oh" || n == "o" || n == "vrc.v_oh" || n == "fcl_mth_o" || n == "lip_o" {
        return if face.viseme == Viseme::O { mo.max(0.15) } else { 0.0 };
    }
    if n.contains("blink") || n == "eye_close" || n == "fcl_eye_close" {
        return face.blink.clamp(0.0, 1.0);
    }
    if (n.contains("happy") || n.contains("joy") || n.contains("smile") || n == "cheek")
        && (expr == "senang" || expr == "semangat" || expr == "happy")
    {
        return 0.85;
    }
    if (n.contains("angry") || n.contains("anger")) && (expr == "marah" || expr == "angry") {
        return 0.85;
    }
    if (n.contains("sad") || n.contains("sorrow")) && (expr == "sedih" || expr == "sad") {
        return 0.85;
    }
    if n == "look_left" || n == "lookleft" {
        return (-face.look[0].clamp(-1.0, 1.0)).max(0.0);
    }
    if n == "look_right" || n == "lookright" {
        return face.look[0].clamp(-1.0, 1.0).max(0.0);
    }
    if n == "look_up" || n == "lookup" {
        return face.look[1].clamp(-1.0, 1.0).max(0.0);
    }
    if n == "look_down" || n == "lookdown" {
        return (-face.look[1].clamp(-1.0, 1.0)).max(0.0);
    }
    if (n.contains("surprised") || n.contains("shock") || n == "face_surprise")
        && (expr == "kaget" || expr == "surprised")
    {
        return 0.85;
    }
    0.0
}

fn build_skinned_mesh(
    prim: &GltfPrimitive,
    mesh_idx: usize,
    skin_mats: Option<&[Mat4]>,
    foot_joint_mask: Option<&[bool]>,
    node_mat: Mat4,
    face: &FaceState,
    global_t: f32,
    action_name: &str,
    expr_eval: &EvaluatedVrmExpressions,
) -> (MeshData, f32) {
    let vcount = prim.positions.len();
    let has_skin = skin_mats.is_some()
        && prim.joints.len() == vcount
        && prim.weights.len() == vcount;

    let morph_ws: Vec<f32> = prim
        .morph_targets
        .iter()
        .enumerate()
        .map(|(mi, mt)| {
            let bind_w = expr_eval.morph_weights.get(&(mesh_idx, mi)).copied().unwrap_or(0.0);
            let name_w = morph_weight_for_target(&mt.name, face, global_t, action_name);
            bind_w.max(name_w)
        })
        .collect();

    let mut foot_min_y = f32::INFINITY;
    let mut vertices = Vec::with_capacity(vcount);
    for i in 0..vcount {
        let mut p = Vec3::from_array(prim.positions[i]);
        for (mi, mt) in prim.morph_targets.iter().enumerate() {
            let w = morph_ws[mi];
            if w > 1e-4 {
                p += Vec3::from_array(mt.pos_deltas[i]) * w;
            }
        }
        let n = Vec3::from_array(prim.normals[i]);

        let mut foot_w = 0.0f32;
        let (final_p, final_n) = if has_skin {
            let mats = skin_mats.expect("checked");
            let js = prim.joints[i];
            let ws = prim.weights[i];
            let mut sum_p = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            let mut w_tot = 0.0f32;
            for k in 0..4 {
                let w = ws[k];
                let ji = js[k] as usize;
                if w > 1e-5 && ji < mats.len() {
                    let m = mats[ji];
                    sum_p += m.transform_point3(p) * w;
                    sum_n += m.transform_vector3(n) * w;
                    w_tot += w;
                    if let Some(mask) = foot_joint_mask {
                        if mask.get(ji).copied().unwrap_or(false) {
                            foot_w += w;
                        }
                    }
                }
            }
            if w_tot > 1e-4 {
                ((sum_p / w_tot), sum_n.normalize_or_zero())
            } else {
                (node_mat.transform_point3(p), node_mat.transform_vector3(n).normalize_or_zero())
            }
        } else {
            (
                node_mat.transform_point3(p),
                node_mat.transform_vector3(n).normalize_or_zero(),
            )
        };

        if foot_w > 0.25 && final_p.y.is_finite() && final_p.y < foot_min_y {
            foot_min_y = final_p.y;
        }
        let nn = if final_n.length_squared() > 1e-6 {
            final_n
        } else {
            Vec3::Y
        };
        vertices.push(Vertex {
            pos: final_p.to_array(),
            normal: nn.to_array(),
            smooth_normal: nn.to_array(),
            uv: prim.uvs[i],
        });
    }

    let mut mesh = MeshData {
        vertices,
        indices: prim.indices.clone(),
    };
    mesh.compute_welded_smooth_normals();
    (mesh, foot_min_y)
}

/// Real-time joint bend factors + body velocity driving pose-reactive cloth creases & hem billow
/// on rigidly-skinned cloth materials (e.g. `huku_bake`, shirts, pants, skirts) without warping rigid belts/skin.
#[derive(Debug, Clone, Copy, Default)]
struct ClothFoldState {
    waist_bend: f32,
    knee_l_bend: f32,
    knee_r_bend: f32,
    hip_l_bend: f32,
    hip_r_bend: f32,
    elbow_l_bend: f32,
    elbow_r_bend: f32,
    local_vel: Vec3,
    global_t: f32,
}

impl ClothFoldState {
    fn from_skeleton(skel: &WorldSkeleton, local_vel: Vec3, global_t: f32) -> Self {
        let rel_angle = |a: BoneId, b: BoneId| -> f32 {
            let qa = skel.bone_rot(a).normalize();
            let qb = skel.bone_rot(b).normalize();
            2.0 * qa.dot(qb).abs().clamp(0.0, 1.0).acos()
        };
        Self {
            waist_bend: (rel_angle(BoneId::Pelvis, BoneId::SpineUpper) / 0.45).clamp(0.0, 1.0),
            knee_l_bend: (rel_angle(BoneId::ThighL, BoneId::ShinL) / 1.05).clamp(0.0, 1.0),
            knee_r_bend: (rel_angle(BoneId::ThighR, BoneId::ShinR) / 1.05).clamp(0.0, 1.0),
            hip_l_bend: (rel_angle(BoneId::Pelvis, BoneId::ThighL) / 0.90).clamp(0.0, 1.0),
            hip_r_bend: (rel_angle(BoneId::Pelvis, BoneId::ThighR) / 0.90).clamp(0.0, 1.0),
            elbow_l_bend: (rel_angle(BoneId::UpperArmL, BoneId::ForeArmL) / 1.35).clamp(0.0, 1.0),
            elbow_r_bend: (rel_angle(BoneId::UpperArmR, BoneId::ForeArmR) / 1.35).clamp(0.0, 1.0),
            local_vel,
            global_t,
        }
    }
}

fn is_cloth_material(mat_name: &str) -> bool {
    let m = mat_name.to_ascii_lowercase();
    let excluded = ["metal", "belt", "buckle", "plastic", "glass", "eye", "hair", "body", "skin", "face", "shoe"];
    if excluded.iter().any(|k| m.contains(k)) {
        return false;
    }
    let cloth_keys = ["huku", "cloth", "shirt", "pant", "skirt", "coat", "dress", "tunic", "jacket", "hoodie", "uniform", "fabric", "tops", "bottoms", "sleeve"];
    cloth_keys.iter().any(|k| m.contains(k))
}

/// Applies pose-driven anime cloth crease normals + tiny micro-relief on cloth primitives when joints bend,
/// plus subtle inertial billow strictly on the free lower tunic/skirt hem (never warping the rigid belt!).
fn apply_pose_driven_cloth_folds(mesh: &mut MeshData, cf: &ClothFoldState, rest_h: f32) {
    let h_inv = 1.0 / rest_h.max(0.5);
    let bounce_flare = (-cf.local_vel.y * 0.85).clamp(-1.0, 1.0);
    let sway_drag = (-cf.local_vel.x * 0.65).clamp(-1.0, 1.0);

    for v in &mut mesh.vertices {
        let p = Vec3::from_array(v.pos);
        let n = Vec3::from_array(v.normal);
        let hy = (p.y * h_inv).clamp(0.0, 1.0);
        let is_left = p.x >= 0.0;

        // 1. Pants & knee compression folds (hy in 0.16..0.44): horizontal creases across bent knees/thighs
        let kb = if is_left { cf.knee_l_bend } else { cf.knee_r_bend };
        let hb = if is_left { cf.hip_l_bend } else { cf.hip_r_bend };
        let knee_zone = ((hy - 0.16) / 0.06).clamp(0.0, 1.0) * ((0.45 - hy) / 0.06).clamp(0.0, 1.0);
        let knee_amt = (kb * 0.90 + hb * 0.35).clamp(0.0, 1.0) * knee_zone;

        // 2. Tunic & waist creases (hy in 0.46..0.75, attenuated right on belt band 0.54..0.58)
        let belt_guard = 1.0 - (((0.025 - (hy - 0.56).abs()) / 0.025).clamp(0.0, 1.0) * 0.85);
        let torso_zone = ((hy - 0.45) / 0.05).clamp(0.0, 1.0) * ((0.76 - hy) / 0.06).clamp(0.0, 1.0) * belt_guard;
        let torso_amt = (cf.waist_bend * 0.75 + 0.45 * (cf.hip_l_bend + cf.hip_r_bend) * 0.5 + 0.18).clamp(0.0, 1.0) * torso_zone;

        // 3. Sleeve elbow creases (arms: |x| > 0.15m, hy > 0.55)
        let eb = if is_left { cf.elbow_l_bend } else { cf.elbow_r_bend };
        let arm_zone = ((p.x.abs() - 0.14) / 0.05).clamp(0.0, 1.0) * ((hy - 0.55) / 0.05).clamp(0.0, 1.0);
        let arm_amt = eb * arm_zone;

        let mut crease_n_y = 0.0f32;
        let mut crease_n_x = 0.0f32;
        let mut relief_m = 0.0f32;

        if knee_amt > 0.02 {
            let ph = hy * 118.0 + p.x * 16.0;
            let wave = ph.sin() + 0.42 * (ph * 1.9 + 0.7).sin();
            crease_n_y += wave * 0.42 * knee_amt;
            crease_n_x += (ph * 0.8).cos() * 0.14 * knee_amt;
            relief_m += wave * 0.0014 * knee_amt;
        }
        if torso_amt > 0.02 {
            let ph = hy * 92.0 + p.x * 20.0 * if is_left { 1.0 } else { -1.0 };
            let wave = ph.sin() + 0.35 * (hy * 175.0 - p.x * 14.0).sin();
            crease_n_y += wave * 0.34 * torso_amt;
            crease_n_x += (ph * 0.7).cos() * 0.16 * torso_amt;
            relief_m += wave * 0.0011 * torso_amt;
        }
        if arm_amt > 0.02 {
            let ph = p.x * 78.0 + hy * 30.0;
            let wave = ph.sin();
            crease_n_x += wave * 0.35 * arm_amt;
            relief_m += wave * 0.0010 * arm_amt;
        }

        // 4. Subtle inertial billow strictly on free lower tunic hem (hy in 0.41..0.52, below belt!)
        let hem_zone = ((hy - 0.41) / 0.03).clamp(0.0, 1.0) * ((0.52 - hy) / 0.04).clamp(0.0, 1.0);
        if hem_zone > 0.01 {
            let ripple = (p.x * 24.0 + cf.global_t * 5.2).sin() * 0.5 + 0.5;
            let outward = (0.0022 * bounce_flare + 0.0016 * ripple * (bounce_flare.abs() + sway_drag.abs())) * hem_zone;
            let horiz_n = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
            let sway_vec = Vec3::new(sway_drag * 0.0032 * hem_zone, 0.0, 0.0);
            let next_p = p + horiz_n * outward + sway_vec + n * relief_m;
            v.pos = next_p.to_array();
            crease_n_y += (bounce_flare * 0.18 + (ripple - 0.5) * 0.16) * hem_zone;
        } else if relief_m.abs() > 1e-6 {
            v.pos = (p + n * relief_m).to_array();
        }

        if crease_n_y.abs() > 1e-4 || crease_n_x.abs() > 1e-4 {
            let perturbed = (n + Vec3::new(crease_n_x, crease_n_y, 0.0)).normalize_or_zero();
            if perturbed.length_squared() > 1e-6 {
                v.normal = perturbed.to_array();
            }
        }
    }
}

/// Deterministic per-actor inertial joint smoother + stateful Verlet SpringBone + stance-foot XZ lock.
#[derive(Debug, Clone, Default)]
pub struct GltfPoseSmoother {
    last_t: f32,
    node_t: Vec<Vec3>,
    node_r: Vec<Quat>,
    pub spring_rt: VrmSpringRuntime,
    stance_anchor_l: Option<Vec2>,
    stance_anchor_r: Option<Vec2>,
    pin_offset_xz: Vec2,
    smoothed_min_foot_y: Option<f32>,
}

impl GltfPoseSmoother {
    pub(crate) fn has_valid_history(&self, global_t: f32, n_t: usize, n_r: usize) -> bool {
        let dt = global_t - self.last_t;
        self.node_r.len() == n_r && self.node_t.len() == n_t && dt > 1e-5 && dt <= 0.25
    }

    /// Temporally smooths the floor-contact `min_foot_y` so landing/crossover between Left and Right
    /// feet never causes a 1-frame vertical jolt/flicker.
    fn smooth_min_foot_y(&mut self, raw_min_y: f32) -> f32 {
        if !raw_min_y.is_finite() {
            return self.smoothed_min_foot_y.unwrap_or(0.0);
        }
        let next = match self.smoothed_min_foot_y {
            Some(prev) if prev.is_finite() => {
                // Instant downward floor protection (0mm clip) + fast upward follow (0.72) so
                // rapid squat/stand transitions never lag behind and shift soles up/down by 10+ pixels!
                if raw_min_y < prev {
                    raw_min_y
                } else {
                    prev + (raw_min_y - prev) * 0.72
                }
            }
            _ => raw_min_y,
        };
        self.smoothed_min_foot_y = Some(next);
        next
    }

    /// Locks planted stance foot/feet to stationary world XZ anchors using continuous weights
    /// so descending foot touchdown blends in smoothly with zero 1-frame twitch.
    fn solve_stance_xz_pin(
        &mut self,
        raw_fl: Option<(Vec3, f32)>,
        raw_fr: Option<(Vec3, f32)>,
        scale: f32,
    ) -> Vec2 {
        let update_foot = |slot: &mut Option<Vec2>, info: Option<(Vec3, f32)>| -> (Vec2, f32) {
            let Some((pos, h_above)) = info else {
                *slot = None;
                return (Vec2::ZERO, 0.0);
            };
            let xz = Vec2::new(pos.x, pos.z);
            let w = (1.0 - (h_above / (0.075 * scale.max(0.2))).clamp(0.0, 1.0)).powi(2);
            if w <= 0.02 {
                *slot = None;
                return (Vec2::ZERO, 0.0);
            }
            let anchor = *slot.get_or_insert(xz + self.pin_offset_xz);
            (anchor - xz, w)
        };

        let (corr_l, wl) = update_foot(&mut self.stance_anchor_l, raw_fl);
        let (corr_r, wr) = update_foot(&mut self.stance_anchor_r, raw_fr);
        let w_sum = wl + wr;
        let target_corr = if w_sum > 1e-4 {
            (corr_l * wl + corr_r * wr) / w_sum
        } else {
            self.pin_offset_xz * 0.88
        };
        // Tight lock when firmly planted (0.95) kills 100% of X/Z foot sliding during rapid knee bends,
        // while still blending smoothly (0.35) when transitioning between stance and swing!
        let s = scale.max(0.2);
        let clamped = Vec2::new(
            target_corr.x.clamp(-0.14 * s, 0.14 * s),
            target_corr.y.clamp(-0.28 * s, 0.28 * s),
        );
        let lock_w = wl.max(wr);
        let blend = if lock_w > 0.78 { 1.0 } else { 0.35 };
        self.pin_offset_xz = self.pin_offset_xz.lerp(clamped, blend);
        self.pin_offset_xz
    }

    pub fn filter(
        &mut self,
        model: &LoadedGltfModel,
        global_t: f32,
        action_name: &str,
        node_t: &mut [Vec3],
        node_r: &mut [Quat],
    ) {
        let dt = global_t - self.last_t;
        if self.node_r.len() != node_r.len()
            || self.node_t.len() != node_t.len()
            || dt <= 1e-5
            || dt > 0.25
        {
            self.node_t = node_t.to_vec();
            self.node_r = node_r.to_vec();
            self.last_t = global_t;
            self.stance_anchor_l = None;
            self.stance_anchor_r = None;
            self.pin_offset_xz = Vec2::ZERO;
            self.smoothed_min_foot_y = None;
            return;
        }
        self.last_t = global_t;

        // Silky inertial smoothing during joy_dance (0.78x base tau) + NaN-proof nlerp/slerp guard
        // (prevents sticky NaN quaternions if any joint approaches dot >= 1.0 or antipodal flip!)
        let crisp_scale = if action_name.eq_ignore_ascii_case("joy_dance") { 0.78f32 } else { 1.0f32 };
        for i in 0..node_r.len() {
            let nm = model.nodes[i].name.to_ascii_lowercase();
            // Unify pelvis + legs + feet to the exact same tau (0.048s) so hips and ankles stay
            // 100% phase-locked with zero relative vibration at ground contact!
            let base_tau = if nm.contains("robo_") {
                0.140f32
            } else if nm.contains("hips")
                || nm.contains("pelvis")
                || nm.contains("root")
                || nm.contains("thigh")
                || nm.contains("shin")
                || nm.contains("leg")
                || nm.contains("knee")
                || nm.contains("foot")
                || nm.contains("ankle")
                || nm.contains("toe")
            {
                0.048f32
            } else if nm.contains("f_index")
                || nm.contains("f_middle")
                || nm.contains("f_ring")
                || nm.contains("f_pinky")
                || nm.contains("thumb")
            {
                0.065f32
            } else if nm.contains("arm")
                || nm.contains("hand")
                || nm.contains("shoulder")
                || nm.contains("clavicle")
            {
                0.095f32
            } else {
                0.080f32
            };
            let tau = (base_tau * crisp_scale).max(0.012);
            let alpha = (1.0 - (-dt / tau).exp()).clamp(0.05, 1.0);
            if node_t[i].is_finite() {
                if !self.node_t[i].is_finite() {
                    self.node_t[i] = node_t[i];
                } else {
                    self.node_t[i] = self.node_t[i].lerp(node_t[i], alpha);
                }
                node_t[i] = self.node_t[i];
            }
            let mut target_r = if node_r[i].is_finite() && node_r[i].length_squared() > 1e-6 {
                node_r[i].normalize()
            } else {
                model.nodes[i].rest_r
            };
            if !self.node_r[i].is_finite() || self.node_r[i].length_squared() < 1e-6 {
                self.node_r[i] = target_r;
            } else {
                let mut dot = self.node_r[i].dot(target_r);
                if dot < 0.0 {
                    target_r = -target_r;
                    dot = -dot;
                }
                let blended = if dot > 0.9995 {
                    self.node_r[i].lerp(target_r, alpha)
                } else {
                    self.node_r[i].slerp(target_r, alpha)
                };
                self.node_r[i] = if blended.is_finite() && blended.length_squared() > 1e-6 {
                    blended.normalize()
                } else {
                    target_r
                };
            }
            node_r[i] = self.node_r[i];
        }
    }
}

/// Emits a fully skinned, textured MToon anime `.glb` / `.vrm` actor standing cleanly on `y = 0`.
pub fn emit_gltf_actor(
    actor_id: &str,
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    emit_gltf_actor_with_hands(
        actor_id,
        model,
        skel,
        world_pos,
        actor_world_vel,
        yaw_deg,
        scale,
        local_t,
        global_t,
        action_name,
        explicit_anim,
        face,
        HandPose::Relaxed,
        HandPose::Relaxed,
        None,
        renderer,
        out,
    );
}

/// Emits a skinned `.glb` / `.vrm` actor with optional per-actor inertial joint smoothing.
pub fn emit_gltf_actor_smooth(
    actor_id: &str,
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    smoother: Option<&mut GltfPoseSmoother>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    emit_gltf_actor_with_hands(
        actor_id,
        model,
        skel,
        world_pos,
        actor_world_vel,
        yaw_deg,
        scale,
        local_t,
        global_t,
        action_name,
        explicit_anim,
        face,
        HandPose::Relaxed,
        HandPose::Relaxed,
        smoother,
        renderer,
        out,
    );
}

/// Emits a skinned `.glb` / `.vrm` actor with explicit left/right `HandPose` gestures,
/// eye bone/morph look, `VRMC_vrm.expressions`, `squash_stretch`, and post-smoothing leg IK.
#[allow(clippy::too_many_arguments)]
pub fn emit_gltf_actor_with_hands(
    actor_id: &str,
    model: &LoadedGltfModel,
    skel: &WorldSkeleton,
    world_pos: Vec3,
    actor_world_vel: Vec3,
    yaw_deg: f32,
    scale: f32,
    local_t: f32,
    global_t: f32,
    action_name: &str,
    explicit_anim: Option<&str>,
    face: &FaceState,
    hand_l: HandPose,
    hand_r: HandPose,
    smoother: Option<&mut GltfPoseSmoother>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) {
    // 1. Upload embedded textures once
    for (ti, tex) in model.textures.iter().enumerate() {
        let tk = gltf_tex_key(&model.cache_id, ti);
        if !renderer.has_texture(tk) {
            renderer.upload_rgba_texture(tk, tex.width, tex.height, &tex.rgba);
        }
    }

    // 2. Evaluate local node pose (embedded glTF clip OR humanoid WorldSkeleton retargeting)
    let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
    let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
    let mut node_s: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();

    let clip_opt = explicit_anim
        .and_then(|q| model.find_animation(q))
        .or_else(|| model.find_animation(action_name));
    if let Some(clip) = clip_opt {
        apply_embedded_clip(clip, local_t, &mut node_t, &mut node_r, &mut node_s);
    } else if !model.humanoid_map.is_empty() {
        apply_world_skeleton_retarget(
            model, skel, global_t, action_name, face, hand_l, hand_r, &mut node_t, &mut node_r,
        );
    }
    let mut smoother = smoother;
    if let Some(sm) = smoother.as_deref_mut() {
        let had_hist = sm.has_valid_history(global_t, node_t.len(), node_r.len());
        let pre_mats = if had_hist {
            Some(compute_world_matrices(model, &node_t, &node_r, &node_s))
        } else {
            None
        };
        sm.filter(model, global_t, action_name, &mut node_t, &mut node_r);
        if let Some(ref pre) = pre_mats {
            apply_post_smooth_leg_ik_grounding(
                model,
                pre,
                &node_t,
                &mut node_r,
                &node_s,
                compute_world_matrices,
            );
        }
    }

    let local_vel = Quat::from_rotation_y(-yaw_deg.to_radians()) * actor_world_vel;
    let mut world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);

    // 2b. World-space flat-sole leveling on planted foot/feet (eliminates ankle pitch/roll tremble at floor contact!)
    let foot_l_ni = model.humanoid_map.get(&BoneId::FootL).copied();
    let foot_r_ni = model.humanoid_map.get(&BoneId::FootR).copied();
    let fl_y = foot_l_ni.and_then(|i| world_mats.get(i)).map(|m| m.w_axis.y);
    let fr_y = foot_r_ni.and_then(|i| world_mats.get(i)).map(|m| m.w_axis.y);
    let lowest_ankle_y = match (fl_y, fr_y) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => 0.0,
    };
    let mut leveled_any = false;
    for fni in [foot_l_ni, foot_r_ni].into_iter().flatten() {
        let fy = world_mats[fni].w_axis.y;
        let h_above = (fy - lowest_ankle_y).max(0.0);
        // Smoothly flatten sole pitch & roll well before touchdown (9.5cm ramp) so landing has zero ankle snap
        let flat_w = (1.0 - (h_above / 0.095).clamp(0.0, 1.0)).powi(2);
        if flat_w > 0.01 {
            let parent_w_rot = model.nodes[fni]
                .parent
                .and_then(|p| world_mats.get(p))
                .map(|m| Quat::from_mat4(m).normalize())
                .unwrap_or(Quat::IDENTITY);
            let cur_w_rot = (parent_w_rot * node_r[fni]).normalize();
            let rest_w_rot = model.rest_world_rots.get(fni).copied().unwrap_or(Quat::IDENTITY);
            // Extract yaw-only delta around world +Y from `cur_w_rot * rest_w_rot^-1` so sole stays 100% level!
            let delta_w = (cur_w_rot * rest_w_rot.inverse()).normalize();
            let (yaw_only, _, _) = delta_w.to_euler(EulerRot::YXZ);
            let flat_w_rot = (Quat::from_rotation_y(yaw_only) * rest_w_rot).normalize();
            let flat_local = (parent_w_rot.inverse() * flat_w_rot).normalize();
            let mut tgt = flat_local;
            if node_r[fni].dot(tgt) < 0.0 {
                tgt = -tgt;
            }
            node_r[fni] = node_r[fni].slerp(tgt, flat_w).normalize();
            leveled_any = true;
        }
    }
    if leveled_any {
        world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    }

    if !model.spring_chains.is_empty() {
        let spring_rt = smoother.as_deref_mut().map(|sm| &mut sm.spring_rt);
        apply_vrm_spring_bones_stateful(
            &model.spring_chains,
            &model.nodes,
            &world_mats,
            local_vel,
            global_t,
            spring_rt,
            &mut node_r,
        );
        world_mats = compute_world_matrices(model, &node_t, &node_r, &node_s);
    }

    // 3. Skin all primitives, apply pose-driven anime cloth folds on cloth materials (`huku_bake`, etc.),
    // and measure exact lowest FOOT/TOE vertex so toes & heels stay pinned cleanly above the floor!
    let cloth_state = ClothFoldState::from_skeleton(skel, local_vel, global_t);
    let expr_eval = evaluate_vrm_expressions(&model.expressions, &model.nodes, face, global_t, action_name);
    let mut skinned_prims: Vec<(&GltfPrimitive, u64)> = Vec::new();
    let mut min_foot_y = f32::INFINITY;
    for (ni, node) in model.nodes.iter().enumerate() {
        let Some(mi) = node.mesh_idx else { continue };
        let Some(mesh_def) = model.meshes.get(mi) else { continue };

        let (skin_mats, foot_mask): (Option<Vec<Mat4>>, Option<Vec<bool>>) =
            if let Some(skin) = node.skin_idx.and_then(|si| model.skins.get(si)) {
                let mats = skin
                    .joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &joint_node)| {
                        let ibm = skin
                            .inverse_bind_matrices
                            .get(ji)
                            .copied()
                            .unwrap_or(Mat4::IDENTITY);
                        world_mats.get(joint_node).copied().unwrap_or(Mat4::IDENTITY) * ibm
                    })
                    .collect();
                let mask = skin
                    .joints
                    .iter()
                    .map(|&jn| {
                        let nm = model.nodes.get(jn).map(|n| n.name.to_ascii_lowercase()).unwrap_or_default();
                        Some(jn) == foot_l_ni
                            || Some(jn) == foot_r_ni
                            || ((nm.contains("foot") || nm.contains("toe") || nm.contains("ankle"))
                                && !nm.contains("rope"))
                    })
                    .collect();
                (Some(mats), Some(mask))
            } else {
                (None, None)
            };

        for (pi, prim) in mesh_def.primitives.iter().enumerate() {
            let (mut skinned, f_min_y) = build_skinned_mesh(
                prim,
                mi,
                skin_mats.as_deref(),
                foot_mask.as_deref(),
                world_mats[ni],
                face,
                global_t,
                action_name,
                &expr_eval,
            );
            if is_cloth_material(&prim.material_name) {
                apply_pose_driven_cloth_folds(&mut skinned, &cloth_state, model.rest_height_m);
            }
            if f_min_y < min_foot_y {
                min_foot_y = f_min_y;
            }
            let mkey = gltf_mesh_key(actor_id, ni, pi);
            renderer.upload_mesh(mkey, &skinned);
            skinned_prims.push((prim, mkey));
        }
    }

    // 4. Normalize to ~1.65m anime stature + ground-anchored `squash_stretch` + smoothed toe/heel floor pin (+3mm)
    // + continuous stance-foot XZ anchor lock so foot touchdown has ZERO 1-frame jolt/flicker!
    let target_h = 1.65 * scale;
    let norm_s = target_h / model.rest_height_m.max(0.1);
    let ss = Vec3::new(
        if skel.squash_stretch.x.is_finite() { skel.squash_stretch.x.clamp(0.76, 1.30) } else { 1.0 },
        if skel.squash_stretch.y.is_finite() { skel.squash_stretch.y.clamp(0.76, 1.30) } else { 1.0 },
        if skel.squash_stretch.z.is_finite() { skel.squash_stretch.z.clamp(0.76, 1.30) } else { 1.0 },
    );
    let raw_min_y = if min_foot_y.is_finite() { min_foot_y } else { model.min_y };
    let effective_min_y = if let Some(sm) = smoother.as_deref_mut() {
        sm.smooth_min_foot_y(raw_min_y)
    } else {
        raw_min_y
    };
    let base_root_model = Mat4::from_translation(world_pos + Vec3::new(0.0, 0.003, 0.0))
        * Mat4::from_rotation_y(yaw_deg.to_radians())
        * Mat4::from_scale(Vec3::new(norm_s * ss.x, norm_s * ss.y, norm_s * ss.z))
        * Mat4::from_translation(Vec3::new(0.0, -effective_min_y, 0.0));

    let pin_xz = if let Some(sm) = smoother.as_deref_mut() {
        let fl_w = foot_l_ni.and_then(|i| world_mats.get(i)).map(|m| (base_root_model * *m).w_axis.truncate());
        let fr_w = foot_r_ni.and_then(|i| world_mats.get(i)).map(|m| (base_root_model * *m).w_axis.truncate());
        let min_fy = match (fl_w, fr_w) {
            (Some(a), Some(b)) => a.y.min(b.y),
            (Some(a), None) => a.y,
            (None, Some(b)) => b.y,
            (None, None) => 0.0,
        };
        let to_info = |p: Option<Vec3>| p.map(|v| (v, (v.y - min_fy).max(0.0)));
        sm.solve_stance_xz_pin(to_info(fl_w), to_info(fr_w), scale)
    } else {
        Vec2::ZERO
    };
    let root_model = Mat4::from_translation(Vec3::new(pin_xz.x, 0.0, pin_xz.y)) * base_root_model;

    // Soft radial body shadow + crisp per-foot AO contact shadows so planted soles read firmly grounded
    out.push(DrawItem {
        mesh_key: MESH_GROUND_QUAD,
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(0.64 * scale, 1.0, 0.52 * scale),
            Quat::IDENTITY,
            Vec3::new(world_pos.x + pin_xz.x, 0.004, world_pos.z + pin_xz.y),
        ),
        base_color: [0.10, 0.09, 0.14, 0.30],
        shadow_color: [0.10, 0.09, 0.14, 0.30],
        outline_color: [0.0; 4],
        outline_width: 0.0,
        rim_strength: 0.0,
        fog_strength: 0.0,
        texture_key: None,
        kind: DrawKind::ContactShadow,
        ..Default::default()
    });
    for foot_ni in [foot_l_ni, foot_r_ni].into_iter().flatten() {
        if let Some(&fm) = world_mats.get(foot_ni) {
            let f_world = (root_model * fm).w_axis.truncate();
            // Ankle is ~0.07-0.11m above sole when planted; fade shadow out smoothly as foot lifts
            let lift = (f_world.y - 0.11 * scale).max(0.0);
            let ground_w = (1.0 - (lift / (0.28 * scale)).clamp(0.0, 1.0)).powi(2);
            if ground_w > 0.04 {
                let sz = (0.24 + 0.08 * (1.0 - ground_w)) * scale;
                let a = 0.56 * ground_w;
                out.push(DrawItem {
                    mesh_key: MESH_GROUND_QUAD,
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(sz * 0.85, 1.0, sz * 1.15),
                        Quat::from_rotation_y(yaw_deg.to_radians()),
                        Vec3::new(f_world.x, 0.005, f_world.z + 0.03 * scale),
                    ),
                    base_color: [0.07, 0.06, 0.10, a],
                    shadow_color: [0.07, 0.06, 0.10, a],
                    outline_color: [0.0; 4],
                    outline_width: 0.0,
                    rim_strength: 0.0,
                    fog_strength: 0.0,
                    texture_key: None,
                    kind: DrawKind::ContactShadow,
                    ..Default::default()
                });
            }
        }
    }

    // 5. Emit all skinned mesh primitives with MToon anime shading + ink outline
    for (prim, mkey) in skinned_prims {

            let tkey = prim.texture_idx.map(|ti| gltf_tex_key(&model.cache_id, ti));
            let mat_l = prim.material_name.to_ascii_lowercase();
            let is_eye_or_mouth = [
                "eye", "iris", "lash", "brow", "mouth", "teeth", "tongue", "highlight", "blush",
                "cheek", "tear", "sclera", "cornea", "lip",
            ]
            .iter()
            .any(|kw| mat_l.contains(kw));
            let is_face_skin = ["face", "head", "skin"].iter().any(|kw| mat_l.contains(kw));

            let (kind, outline_w) = if prim.alpha_blend && tkey.is_some() {
                (DrawKind::FacePatch, 0.0)
            } else if let Some(mtoon_w) = prim.mtoon_outline_width {
                if mtoon_w <= 1e-5 || prim.alpha_cutout || prim.double_sided || is_eye_or_mouth {
                    (DrawKind::MToonNoOutline, 0.0)
                } else {
                    (DrawKind::MToon, mtoon_w * scale)
                }
            } else if prim.alpha_cutout || prim.double_sided || is_eye_or_mouth {
                (DrawKind::MToonNoOutline, 0.0)
            } else if is_face_skin {
                (DrawKind::MToon, 0.0024 * scale)
            } else {
                (DrawKind::MToon, 0.0072 * scale)
            };

            // Emissive accents (e.g. VRM glowing details like `green_emit`): unshaded bright self-lit color
            let is_emissive = prim.emissive_factor[0] + prim.emissive_factor[1] + prim.emissive_factor[2] > 0.15
                || mat_l.contains("emit");
            let base_c = if is_emissive && tkey.is_none() {
                [
                    (prim.base_color[0] + prim.emissive_factor[0]).clamp(0.0, 1.0),
                    (prim.base_color[1] + prim.emissive_factor[1]).clamp(0.0, 1.0),
                    (prim.base_color[2] + prim.emissive_factor[2]).clamp(0.0, 1.0),
                    prim.base_color[3],
                ]
            } else {
                prim.base_color
            };

            // Merge VRM expression material/UV overrides + MToon authored material properties
            let mat_ovr = prim
                .material_idx
                .and_then(|mi| expr_eval.by_material_idx.get(&mi))
                .or_else(|| expr_eval.by_material_name.get(&mat_l));
            let base_c = mat_ovr
                .and_then(|o| o.base_color)
                .unwrap_or(base_c);
            let emissive_boost = mat_ovr.and_then(|o| o.emissive_color).unwrap_or([0.0; 3]);
            let base_c = if emissive_boost[0] + emissive_boost[1] + emissive_boost[2] > 0.01 {
                [
                    (base_c[0] + emissive_boost[0]).clamp(0.0, 1.0),
                    (base_c[1] + emissive_boost[1]).clamp(0.0, 1.0),
                    (base_c[2] + emissive_boost[2]).clamp(0.0, 1.0),
                    base_c[3],
                ]
            } else {
                base_c
            };

            // Warm anime cel shade multiplier (prefer authored MToon shadeColorFactor / _ShadeColor!)
            let shade_mul = if is_emissive {
                if tkey.is_some() { [1.0, 1.0, 1.0, 1.0] } else { base_c }
            } else if let Some(ovr_sc) = mat_ovr.and_then(|o| o.shade_color) {
                ovr_sc
            } else if let Some(mtoon_sc) = prim.mtoon.shade_color {
                // Lift authored MToon shade color with an anime GI ambient floor so dark VRM0/1
                // _ShadeColor values (authored for Unity GI) never crush white clothes to pitch black.
                let floor = if is_face_skin {
                    [0.88f32, 0.81, 0.80]
                } else {
                    [0.76f32, 0.75, 0.82]
                };
                [
                    (floor[0] * 0.65 + mtoon_sc[0].clamp(0.0, 1.0) * 0.35).max(floor[0] * 0.85),
                    (floor[1] * 0.65 + mtoon_sc[1].clamp(0.0, 1.0) * 0.35).max(floor[1] * 0.85),
                    (floor[2] * 0.65 + mtoon_sc[2].clamp(0.0, 1.0) * 0.35).max(floor[2] * 0.85),
                    1.0,
                ]
            } else if tkey.is_some() {
                if is_face_skin {
                    [0.91, 0.83, 0.81, 1.0]
                } else {
                    [0.82, 0.78, 0.86, 1.0]
                }
            } else {
                crate::schema::derive_cel_shadow(base_c)
            };

            let mut rim_rgb = mat_ovr
                .and_then(|o| o.rim_color)
                .unwrap_or(prim.mtoon.rim_color);
            let mut rim_strength = if is_face_skin && prim.mtoon.shade_color.is_none() {
                0.35
            } else {
                prim.mtoon.rim_strength
            };
            if let Some(mc) = prim.mtoon_matcap_tint {
                rim_rgb = [
                    (rim_rgb[0] * 0.65 + mc[0] * 0.35).clamp(0.0, 1.0),
                    (rim_rgb[1] * 0.65 + mc[1] * 0.35).clamp(0.0, 1.0),
                    (rim_rgb[2] * 0.65 + mc[2] * 0.35).clamp(0.0, 1.0),
                ];
                rim_strength = (rim_strength + 0.18).clamp(0.0, 1.0);
            }
            let outline_c = mat_ovr
                .and_then(|o| o.outline_color)
                .unwrap_or([0.14, 0.10, 0.12, 1.0]);
            let uv_tf = mat_ovr
                .and_then(|o| o.uv_transform)
                .unwrap_or(prim.mtoon.uv_transform);

            out.push(DrawItem {
                mesh_key: mkey,
                model: root_model,
                base_color: base_c,
                shadow_color: shade_mul,
                outline_color: outline_c,
                outline_width: outline_w,
                rim_strength,
                fog_strength: 0.12,
                texture_key: tkey,
                kind,
                rim_color: [rim_rgb[0], rim_rgb[1], rim_rgb[2], prim.mtoon.rim_power],
                mtoon_params: [
                    prim.mtoon.shade_shift,
                    prim.mtoon.shade_toony,
                    prim.mtoon.rim_lift,
                    1.0,
                ],
                uv_transform: uv_tf,
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gltf_model::GltfNode;
    use crate::skeleton::{RigProportions, SkeletonPose};
    use std::collections::HashMap;

    #[test]
    fn tpose_retarget_preserves_elbow_flexion_and_inward_finger_curl() {
        // Minimal VRM 1.0 T-pose right arm chain: SpineUpper -> ClavicleR -> UpperArmR (-X) -> ForeArmR -> HandR -> f_index.01.R
        // with Rigify axes: localY along -X (RotZ(+90°)), localZ = palm (-Y) via RotX(+90°) after RotZ(+90°).
        let rot_uarm_r = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let rot_hand_r = rot_uarm_r * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let nodes = vec![
            GltfNode { name: "chest".into(), parent: None, rest_t: Vec3::new(0.0, 1.1, 0.0), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
            GltfNode { name: "shoulder.R".into(), parent: Some(0), rest_t: Vec3::new(-0.08, 0.25, 0.0), rest_r: rot_uarm_r, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
            GltfNode { name: "upper_arm.R".into(), parent: Some(1), rest_t: Vec3::new(0.0, 0.10, 0.0), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
            GltfNode { name: "forearm.R".into(), parent: Some(2), rest_t: Vec3::new(0.0, 0.26, 0.0), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
            GltfNode { name: "hand.R".into(), parent: Some(3), rest_t: Vec3::new(0.0, 0.24, 0.0), rest_r: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
            GltfNode { name: "f_index.01.R".into(), parent: Some(4), rest_t: Vec3::new(0.0, 0.08, 0.0), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
        ];
        let rest_world_rots = vec![Quat::IDENTITY, rot_uarm_r, rot_uarm_r, rot_uarm_r, rot_hand_r, rot_hand_r];
        let mut humanoid_map = HashMap::new();
        humanoid_map.insert(BoneId::SpineUpper, 0);
        humanoid_map.insert(BoneId::ClavicleR, 1);
        humanoid_map.insert(BoneId::UpperArmR, 2);
        humanoid_map.insert(BoneId::ForeArmR, 3);
        humanoid_map.insert(BoneId::HandR, 4);
        let model = LoadedGltfModel {
            cache_id: "tpose_test".into(),
            nodes,
            meshes: Vec::new(),
            skins: Vec::new(),
            textures: Vec::new(),
            animations: Vec::new(),
            humanoid_map,
            left_eye_node: None,
            right_eye_node: None,
            expressions: Vec::new(),
            spring_chains: Vec::new(),
            rest_world_rots,
            min_y: 0.0,
            rest_height_m: 1.55,
        };

        let mut pose = SkeletonPose::default();
        pose.set_euler(BoneId::ForeArmR, -0.80, 0.0, 0.0); // ~46° forward elbow flexion
        let skel = WorldSkeleton::solve(&pose, RigProportions::anime_hero(), 1.0);

        let mut node_t: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
        let mut node_r: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
        apply_world_skeleton_retarget(
            &model,
            &skel,
            0.2,
            "idle",
            &FaceState::default(),
            HandPose::Relaxed,
            HandPose::Relaxed,
            &mut node_t,
            &mut node_r,
        );
        let mats = compute_world_matrices(&model, &node_t, &node_r, &vec![Vec3::ONE; model.nodes.len()]);

        let uarm_dir = (mats[3].w_axis.truncate() - mats[2].w_axis.truncate()).normalize();
        let farm_dir = (mats[4].w_axis.truncate() - mats[3].w_axis.truncate()).normalize();
        let elbow_deg = uarm_dir.dot(farm_dir).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(elbow_deg > 35.0, "ForeArmR flexion collapsed to {elbow_deg:.1}° (T-pose conjugation bug)");
        assert!(farm_dir.z > 0.55, "ForeArmR should bend forward (+Z), got {farm_dir:?}");

        // Finger curl must rotate toward palm (hand local +Z), never backward (-Z)
        let hand_rot = mats[4].to_scale_rotation_translation().1;
        let finger_world_dir = mats[5].to_scale_rotation_translation().1 * Vec3::Y;
        let finger_in_hand = hand_rot.inverse() * finger_world_dir;
        assert!(finger_in_hand.z > 0.10, "finger curled backward instead of inward toward palm: {finger_in_hand:?}");

        // Explicit HandPose::Open extends index straighter than HandPose::Fist
        let mut nr_open = model.nodes.iter().map(|n| n.rest_r).collect::<Vec<_>>();
        let mut nr_fist = model.nodes.iter().map(|n| n.rest_r).collect::<Vec<_>>();
        apply_world_skeleton_retarget(
            &model, &skel, 0.2, "idle", &FaceState::default(),
            HandPose::Open, HandPose::Open, &mut node_t.clone(), &mut nr_open,
        );
        apply_world_skeleton_retarget(
            &model, &skel, 0.2, "idle", &FaceState::default(),
            HandPose::Fist, HandPose::Fist, &mut node_t.clone(), &mut nr_fist,
        );
        let mats_open = compute_world_matrices(&model, &node_t, &nr_open, &vec![Vec3::ONE; model.nodes.len()]);
        let mats_fist = compute_world_matrices(&model, &node_t, &nr_fist, &vec![Vec3::ONE; model.nodes.len()]);
        let f_open = (mats_open[4].to_scale_rotation_translation().1.inverse()
            * (mats_open[5].to_scale_rotation_translation().1 * Vec3::Y)).z;
        let f_fist = (mats_fist[4].to_scale_rotation_translation().1.inverse()
            * (mats_fist[5].to_scale_rotation_translation().1 * Vec3::Y)).z;
        assert!(f_fist > f_open + 0.35, "Fist should curl index significantly deeper than Open (fist_z={f_fist:.3}, open_z={f_open:.3})");
    }

    #[test]
    fn eye_look_rotates_vrm_eye_nodes_and_evaluates_vrm1_expressions() {
        use crate::gltf_model::{GltfMesh, GltfMorphTarget, GltfPrimitive};
        use crate::vrm_extensions::{
            evaluate_vrm_expressions, MToonMaterialParams, VrmExpression, VrmMaterialColorBind,
            VrmMaterialColorType, VrmMorphBind, VrmTextureTransformBind,
        };
        let nodes = vec![
            GltfNode { name: "Head".into(), parent: None, rest_t: Vec3::new(0.0, 1.4, 0.0), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: Some(0), skin_idx: None },
            GltfNode { name: "LeftEye".into(), parent: Some(0), rest_t: Vec3::new(0.03, 0.05, 0.06), rest_r: Quat::IDENTITY, rest_s: Vec3::ONE, mesh_idx: None, skin_idx: None },
        ];
        let model = LoadedGltfModel {
            cache_id: "eye_expr_test".into(),
            nodes,
            meshes: vec![GltfMesh {
                primitives: vec![GltfPrimitive {
                    positions: vec![[0.0, 0.0, 0.0]],
                    normals: vec![[0.0, 0.0, 1.0]],
                    uvs: vec![[0.0, 0.0]],
                    joints: Vec::new(),
                    weights: Vec::new(),
                    indices: vec![0],
                    morph_targets: vec![GltfMorphTarget { name: "m0".into(), pos_deltas: vec![[0.0, 0.02, 0.0]] }],
                    base_color: [1.0; 4],
                    texture_idx: None,
                    double_sided: false,
                    alpha_cutout: false,
                    alpha_blend: false,
                    material_name: "eye_mat".into(),
                    material_idx: Some(0),
                    mtoon_outline_width: Some(0.0),
                    mtoon: MToonMaterialParams::default(),
                    mtoon_matcap_tint: None,
                    emissive_factor: [0.0; 3],
                }],
            }],
            skins: Vec::new(),
            textures: Vec::new(),
            animations: Vec::new(),
            humanoid_map: [(BoneId::Head, 0)].into_iter().collect(),
            left_eye_node: Some(1),
            right_eye_node: None,
            expressions: vec![VrmExpression {
                name: "happy".into(),
                morph_binds: vec![VrmMorphBind { node_idx: Some(0), mesh_idx: None, index: 0, weight: 0.9 }],
                texture_transform_binds: vec![VrmTextureTransformBind { material_idx: 0, scale: [1.0, 1.0], offset: [0.25, 0.0] }],
                material_color_binds: vec![VrmMaterialColorBind {
                    material_idx: Some(0),
                    material_name: None,
                    bind_type: VrmMaterialColorType::ShadeColor,
                    target_value: [0.6, 0.4, 0.5, 1.0],
                }],
            }],
            spring_chains: Vec::new(),
            rest_world_rots: vec![Quat::IDENTITY, Quat::IDENTITY],
            min_y: 0.0,
            rest_height_m: 1.5,
        };

        let skel = WorldSkeleton::solve(&SkeletonPose::default(), RigProportions::anime_hero(), 1.0);
        let face = FaceState { expr: "senang".into(), look: [0.8, 0.0], ..Default::default() };
        let mut nt: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
        let mut nr: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
        apply_world_skeleton_retarget(&model, &skel, 0.1, "idle", &face, HandPose::Relaxed, HandPose::Relaxed, &mut nt, &mut nr);
        assert!(nr[1].angle_between(Quat::IDENTITY) > 0.10, "leftEye should rotate with face.look");

        let ev = evaluate_vrm_expressions(&model.expressions, &model.nodes, &face, 0.1, "idle");
        assert!(ev.morph_weights.get(&(0, 0)).copied().unwrap_or(0.0) > 0.5);
        assert!(ev.by_material_idx.get(&0).and_then(|o| o.uv_transform).unwrap()[2] > 0.15);
        assert!(ev.by_material_idx.get(&0).and_then(|o| o.shade_color).is_some());
    }
}
