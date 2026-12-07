//! Prompt 23 M0 Baseline Measurements (NEW file only; zero existing code edits).
//! Measures:
//! (e) Silent ignore of unknown keys (`deny_unknown_fields` = 0)
//! (a) H4: 6 turn/spin cases raw WorldSkeleton foot drift vs qa_channels reported drift @ 30 fps
//! (b) H5: VRM spring tip random 32 timestamps vs sequential 30 fps
//! (c) H6: focusTarget & reachProp beat-boundary angular/positional jumps + `both` L-R gap
//! (d) H7: joy_dance current embedded clip vs 856c8ee procedural equations richness

use aetheria_render::gltf_model::GltfNode;
use aetheria_render::motion_clip_def::MotionClipDef;
use aetheria_render::qa::evaluate_rig_motion_qa;
use aetheria_render::qa_channels::evaluate_channel_qa;
use aetheria_render::scene::RigScene;
use aetheria_render::schema::{PropSpec, RigFilmSpec};
use aetheria_render::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton};
use aetheria_render::vrm_spring::{
    apply_vrm_spring_bones, apply_vrm_spring_bones_stateful, VrmSpringChain, VrmSpringJoint,
    VrmSpringRuntime,
};
use glam::{Mat4, Quat, Vec3};
use serde_json::json;
use std::collections::HashMap;
use std::f32::consts::PI;

fn world_mats_of(nodes: &[GltfNode]) -> Vec<Mat4> {
    let mut mats = vec![Mat4::IDENTITY; nodes.len()];
    for i in 0..nodes.len() {
        let local = Mat4::from_scale_rotation_translation(
            nodes[i].rest_s,
            nodes[i].rest_r,
            nodes[i].rest_t,
        );
        mats[i] = match nodes[i].parent {
            Some(p) => mats[p] * local,
            None => local,
        };
    }
    mats
}

fn prop_map_of(spec: &RigFilmSpec) -> HashMap<String, &PropSpec> {
    spec.stage.props.iter().map(|p| (p.id.clone(), p)).collect()
}

fn measure_world_foot_drift_30fps(spec: RigFilmSpec, label: &str) {
    let qa2 = {
        let scene = RigScene::new(spec.clone(), None).expect("RigScene");
        evaluate_channel_qa(&scene, Some(30))
    };
    let scene = RigScene::new(spec, None).expect("RigScene");
    let actor = &scene.spec.actors[0];
    let pmap = prop_map_of(&scene.spec);
    let props = scene.actor_props(actor);
    let dur = scene.spec.duration_sec();
    let n = (dur * 30.0).round() as usize;

    let mut prev_l: Option<Vec3> = None;
    let mut prev_r: Option<Vec3> = None;
    let mut max_mm = 0.0f32;
    let mut sum_mm = 0.0f32;
    let mut cnt = 0usize;

    for i in 0..=n {
        let t = (i as f32 / 30.0).min(dur);
        let (_, pose) = scene.eval_actor_pose_public(actor, &pmap, t);
        let skel = WorldSkeleton::solve(&pose, props, actor.scale);
        for (target_opt, foot_b, prev_slot) in [
            (pose.foot_ik_l, BoneId::FootL, &mut prev_l),
            (pose.foot_ik_r, BoneId::FootR, &mut prev_r),
        ] {
            if target_opt.is_some_and(|ik| ik.ground_locked) {
                let p = skel.bone_pos(foot_b);
                if let Some(prev) = *prev_slot {
                    let d_mm = Vec3::new(p.x - prev.x, 0.0, p.z - prev.z).length() * 1000.0;
                    max_mm = max_mm.max(d_mm);
                    sum_mm += d_mm;
                    cnt += 1;
                }
                *prev_slot = Some(p);
            } else {
                *prev_slot = None;
            }
        }
    }
    println!(
        "H4 [{label}]: raw_world_max={max_mm:.2} mm/frame, raw_mean={:.2} mm/frame, qaV2_status={}, issues={:?}",
        if cnt > 0 { sum_mm / cnt as f32 } else { 0.0 },
        qa2.status,
        qa2.issues
    );
}

fn check_unknown_keys() {
    let raw = json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{
            "t": [0.0, 2.0],
            "actor": "hero",
            "base": "idle",
            "yawTO": 90.0,
            "bogusControlField": "wave"
        }]
    })
    .to_string();
    let parsed: Result<RigFilmSpec, _> = serde_json::from_str(&raw);
    match parsed {
        Ok(spec) => {
            println!(
                "UNKNOWN_KEY_CHECK: Ok(parsed silently!), timeline[0].yaw_to={:?}",
                spec.timeline[0].yaw_to
            );
        }
        Err(e) => println!("UNKNOWN_KEY_CHECK: Err({e})"),
    }
}

fn check_h4_turns() {
    println!("\n=== M0(a) H4: Foot Drift During Turns @ 30fps ===");
    let turn_case = |label: &str, dur: f32, yaw_end: f32| {
        let spec: RigFilmSpec = serde_json::from_value(json!({
            "actors": [{ "id": "hero", "preset": "aria" }],
            "timeline": [{ "t": [0.0, dur], "actor": "hero", "base": "idle", "yaw": 0.0, "yawTo": yaw_end }]
        }))
        .unwrap();
        measure_world_foot_drift_30fps(spec, label);
    };
    turn_case("turn_inplace_90deg_s_2s", 2.0, 180.0);
    turn_case("turn_inplace_180deg_s_2s", 2.0, 360.0);
    turn_case("turn_inplace_360deg_s_2s", 2.0, 720.0);

    let walk_turn = |label: &str, yaw_end: f32| {
        let spec: RigFilmSpec = serde_json::from_value(json!({
            "actors": [{ "id": "hero", "preset": "aria" }],
            "timeline": [
                { "t": [0.0, 1.5], "actor": "hero", "base": "walk", "moveTo": [0.0, 0.0, 1.2], "yaw": 0.0 },
                { "t": [1.5, 2.5], "actor": "hero", "base": "idle", "yaw": 0.0, "yawTo": yaw_end }
            ]
        }))
        .unwrap();
        measure_world_foot_drift_30fps(spec, label);
    };
    walk_turn("walk_then_turn_90", 90.0);
    walk_turn("walk_then_turn_180", 180.0);

    let t3_spec: RigFilmSpec = serde_json::from_value(json!({
        "actors": [{
            "id": "hero",
            "preset": "aria",
            "inlineChannelMotion": {
                "version": 1,
                "id": "t3_double_spin",
                "duration": 5.0,
                "tracks": [{
                    "ch": "turnYawDeg",
                    "keys": [[0.0, 0.0], [2.0, 180.0], [3.0, 180.0], [5.0, 900.0]]
                }]
            }
        }],
        "timeline": [{ "t": [0.0, 5.0], "actor": "hero", "base": "idle" }]
    }))
    .unwrap();
    measure_world_foot_drift_30fps(t3_spec, "t3_double_spin_k7");

    // Straight walk baseline via qa.rs
    let walk_spec: RigFilmSpec = serde_json::from_value(json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{ "t": [0.0, 3.0], "actor": "hero", "base": "walk", "moveTo": [0.0, 0.0, 2.2] }]
    }))
    .unwrap();
    let walk_scene = RigScene::new(walk_spec, None).unwrap();
    let walk_qa = evaluate_rig_motion_qa(&walk_scene, Some(30));
    println!(
        "H4_WALK_BASELINE: status={}, footDrift={:.2} mm, contralateralWalkOk={}",
        walk_qa.status,
        walk_qa.actors[0].ik_foot_drift_max_m * 1000.0,
        walk_qa.actors[0].contralateral_walk_ok
    );
}

fn check_h5_spring() {
    println!("\n=== M0(b) H5: VRM Spring Preview (Random 32) vs Sequential (30fps) ===");
    let nodes = vec![
        GltfNode {
            name: "Head".into(),
            parent: None,
            rest_t: Vec3::new(0.0, 1.5, 0.0),
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        },
        GltfNode {
            name: "Hair1".into(),
            parent: Some(0),
            rest_t: Vec3::new(0.0, -0.05, -0.10),
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        },
        GltfNode {
            name: "Hair2".into(),
            parent: Some(1),
            rest_t: Vec3::new(0.0, -0.14, 0.0),
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        },
        GltfNode {
            name: "HairEnd".into(),
            parent: Some(2),
            rest_t: Vec3::new(0.0, -0.14, 0.0),
            rest_r: Quat::IDENTITY,
            rest_s: Vec3::ONE,
            mesh_idx: None,
            skin_idx: None,
        },
    ];
    let chains = vec![VrmSpringChain {
        name: "hair".into(),
        joints: vec![
            VrmSpringJoint {
                node_idx: 1,
                stiffness: 0.45,
                gravity_power: 0.35,
                gravity_dir: Vec3::NEG_Y,
                drag_force: 0.35,
                hit_radius: 0.02,
                bone_length: 0.14,
                rest_local_dir: Vec3::NEG_Y,
            },
            VrmSpringJoint {
                node_idx: 2,
                stiffness: 0.45,
                gravity_power: 0.35,
                gravity_dir: Vec3::NEG_Y,
                drag_force: 0.35,
                hit_radius: 0.02,
                bone_length: 0.14,
                rest_local_dir: Vec3::NEG_Y,
            },
        ],
        colliders: Vec::new(),
    }];

    let tip_pos = |t: f32, rt: Option<&mut VrmSpringRuntime>| -> Vec3 {
        let mut r = vec![Quat::IDENTITY; nodes.len()];
        let mut t_vecs = nodes.iter().map(|n| n.rest_t).collect::<Vec<_>>();
        // Simulate actor horizontal acceleration bump around t=0.8..1.6s
        let vx = if (0.5..=2.0).contains(&t) {
            (t * 4.5).sin() * 1.4
        } else {
            0.0
        };
        let vel = Vec3::new(vx, 0.0, 0.0);
        t_vecs[0].x += (t * 2.0).sin() * 0.25;
        let (base_mats, _) = (world_mats_of(&nodes), ());
        apply_vrm_spring_bones_stateful(&chains, &nodes, &base_mats, vel, t, rt, &mut r);
        let mut posed = nodes.clone();
        for i in 0..posed.len() {
            posed[i].rest_r = r[i];
            posed[i].rest_t = t_vecs[i];
        }
        let wmats = world_mats_of(&posed);
        wmats[3].w_axis.truncate()
    };

    // Sequential 30 fps with persistent VrmSpringRuntime
    let mut seq_rt = VrmSpringRuntime::default();
    let mut seq_tips = Vec::new();
    for i in 0..=90 {
        let t = i as f32 / 30.0;
        seq_tips.push((t, tip_pos(t, Some(&mut seq_rt))));
    }

    // Random 32 timestamps (same subset quantized to 30fps steps for apples-to-apples comparison)
    let mut rng: u64 = 20261203;
    let mut max_diff_mm = 0.0f32;
    let mut sum_diff_mm = 0.0f32;
    for _ in 0..32 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let idx = (rng as usize) % seq_tips.len();
        let (t, seq_p) = seq_tips[idx];
        let mut r = vec![Quat::IDENTITY; nodes.len()];
        let vx = if (0.5..=2.0).contains(&t) {
            (t * 4.5).sin() * 1.4
        } else {
            0.0
        };
        let base_mats = world_mats_of(&nodes);
        apply_vrm_spring_bones(
            &chains,
            &nodes,
            &base_mats,
            Vec3::new(vx, 0.0, 0.0),
            t,
            &mut r,
        );
        let mut posed = nodes.clone();
        for i in 0..posed.len() {
            posed[i].rest_r = r[i];
            if i == 0 {
                posed[i].rest_t.x += (t * 2.0).sin() * 0.25;
            }
        }
        let wmats = world_mats_of(&posed);
        let stat_p = wmats[3].w_axis.truncate();
        let diff_mm = seq_p.distance(stat_p) * 1000.0;
        max_diff_mm = max_diff_mm.max(diff_mm);
        sum_diff_mm += diff_mm;
    }
    println!(
        "H5_SPRING: synthetic_chain random32_stateless_vs_seq30fps max_diff={max_diff_mm:.2} mm, mean_diff={:.2} mm",
        sum_diff_mm / 32.0
    );
}

fn check_h6_semantics() {
    println!("\n=== M0(c) H6: Semantic Targets Boundary Jump & `both` Gap ===");
    let spec: RigFilmSpec = serde_json::from_value(json!({
        "stage": {
            "props": [{ "id": "box", "kind": "box", "pos": [0.45, 0.0, 0.40], "seatHeight": 0.65 }]
        },
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [
            { "t": [0.0, 1.0], "actor": "hero", "base": "idle" },
            { "t": [1.0, 2.5], "actor": "hero", "base": "idle", "focusTarget": "box", "reachProp": "box", "reachHand": "both" },
            { "t": [2.5, 3.5], "actor": "hero", "base": "idle" }
        ]
    }))
    .unwrap();
    let scene = RigScene::new(spec, None).unwrap();
    let actor = &scene.spec.actors[0];
    let pmap = prop_map_of(&scene.spec);
    let props = scene.actor_props(actor);

    let mut prev_head_rot = None::<Quat>;
    let mut prev_hand_r = None::<Vec3>;
    let mut max_head_jump_deg = 0.0f32;
    let mut max_hand_jump_m = 0.0f32;
    let mut both_min_sep_m = f32::INFINITY;

    for i in 0..=105 {
        let t = i as f32 / 30.0;
        let (_, pose) = scene.eval_actor_pose_public(actor, &pmap, t);
        let skel = WorldSkeleton::solve(&pose, props, actor.scale);
        let hr = skel.bone_rot(BoneId::Head);
        let hp = skel.bone_pos(BoneId::HandR);
        if let Some(phr) = prev_head_rot {
            max_head_jump_deg = max_head_jump_deg.max(phr.angle_between(hr).to_degrees());
        }
        if let Some(php) = prev_hand_r {
            max_hand_jump_m = max_hand_jump_m.max(php.distance(hp));
        }
        if let (Some(hl), Some(hr_ik)) = (pose.hand_ik_l, pose.hand_ik_r) {
            both_min_sep_m = both_min_sep_m.min(hl.world_pos.distance(hr_ik.world_pos));
        }
        prev_head_rot = Some(hr);
        prev_hand_r = Some(hp);
    }
    println!(
        "H6_SEMANTIC: max_head_jump={max_head_jump_deg:.2} deg/frame, max_hand_jump={max_hand_jump_m:.4} m/frame, reach_both_target_separation={both_min_sep_m:.4} m"
    );
}

fn check_h7_joy_dance() {
    println!("\n=== M0(d) H7: joy_dance Current MotionClipDef vs 856c8ee Procedural ===");
    let clip = MotionClipDef::load_embedded_joy_dance().expect("embedded joy_dance");
    let props = RigProportions::anime_hero();
    let mut data_len = [0.0f32; 5]; // Head, HandL, HandR, FootL, FootR
    let mut prev = None::<[Vec3; 5]>;
    let tracked = [
        BoneId::Head,
        BoneId::HandL,
        BoneId::HandR,
        BoneId::FootL,
        BoneId::FootR,
    ];
    for i in 0..=180 {
        let t = i as f32 / 30.0;
        let pose = clip.sample_pose(t, Vec3::ZERO, 0.0, props, 1.0);
        let sk = WorldSkeleton::solve(&pose, props, 1.0);
        let cur = [
            sk.bone_pos(tracked[0]),
            sk.bone_pos(tracked[1]),
            sk.bone_pos(tracked[2]),
            sk.bone_pos(tracked[3]),
            sk.bone_pos(tracked[4]),
        ];
        if let Some(p) = prev {
            for k in 0..5 {
                data_len[k] += cur[k].distance(p[k]);
            }
        }
        prev = Some(cur);
    }

    // Also measure approximate 856c8ee sinusoidal joy_dance beat 1+2 oscillations on Head/Arms/Pelvis
    // Beat 1 (`u=(t-0.95)/1.20`) had bounce=(u*TAU*2).sin() + wag=(t*7.4).sin(); Beat 2 had pump=(u*TAU*2).sin() + k_l/k_r.
    let mut proc_len = [0.0f32; 5];
    let mut prev_p = None::<[Vec3; 5]>;
    for i in 0..=180 {
        let t = i as f32 / 30.0;
        let mut pose = SkeletonPose::default();
        if (0.95..2.15).contains(&t) {
            let u = (t - 0.95) / 1.20;
            let bounce = (u * std::f32::consts::TAU * 2.0).sin();
            let wag = (t * 7.4).sin();
            let wag_f = (t * 7.4 - 0.58).sin();
            let wag_h = (t * 7.4 - 1.05).sin();
            pose.pelvis_offset = Vec3::new(
                -0.042 + 0.024 * bounce,
                -0.065 * (-bounce).max(0.0) - 0.020,
                0.008,
            );
            pose.set_rot(
                BoneId::Head,
                Quat::from_euler(
                    glam::EulerRot::YXZ,
                    0.08 * (u * PI).sin(),
                    -0.04 + 0.06 * bounce,
                    wag * 0.05,
                ),
            );
            pose.set_rot(
                BoneId::UpperArmL,
                Quat::from_euler(
                    glam::EulerRot::XYZ,
                    -1.26 - 0.12 * bounce.max(0.0),
                    0.34,
                    -0.52 - wag * 0.15,
                ),
            );
            pose.set_rot(
                BoneId::ForeArmL,
                Quat::from_euler(glam::EulerRot::XYZ, -0.96, 0.0, -0.28 - wag_f * 0.38),
            );
            pose.set_rot(
                BoneId::HandL,
                Quat::from_euler(glam::EulerRot::XYZ, -0.12, 0.0, -wag_h * 0.42),
            );
            pose.set_rot(
                BoneId::UpperArmR,
                Quat::from_euler(
                    glam::EulerRot::XYZ,
                    0.08 + 0.28 * bounce,
                    -0.12,
                    0.56 + 0.24 * bounce.max(0.0),
                ),
            );
        } else if (2.15..=3.75).contains(&t) {
            let u = (t - 2.15) / 1.60;
            let pump = (u * std::f32::consts::TAU * 2.0).sin();
            pose.pelvis_offset = Vec3::new(0.0, -0.035 - 0.030 * (-pump).max(0.0), 0.0);
            pose.set_rot(
                BoneId::Head,
                Quat::from_euler(glam::EulerRot::XYZ, -0.04 + 0.08 * pump, 0.0, 0.0),
            );
            pose.set_rot(
                BoneId::UpperArmL,
                Quat::from_euler(
                    glam::EulerRot::XYZ,
                    -0.98 - 0.36 * pump.max(0.0),
                    0.34,
                    -0.44 - 0.24 * pump.max(0.0),
                ),
            );
            pose.set_rot(
                BoneId::UpperArmR,
                Quat::from_euler(
                    glam::EulerRot::XYZ,
                    -0.30 + 0.48 * pump,
                    -0.16,
                    0.68 + 0.32 * pump.max(0.0),
                ),
            );
        }
        let sk = WorldSkeleton::solve(&pose, props, 1.0);
        let cur = [
            sk.bone_pos(tracked[0]),
            sk.bone_pos(tracked[1]),
            sk.bone_pos(tracked[2]),
            sk.bone_pos(tracked[3]),
            sk.bone_pos(tracked[4]),
        ];
        if let Some(p) = prev_p {
            for k in 0..5 {
                proc_len[k] += cur[k].distance(p[k]);
            }
        }
        prev_p = Some(cur);
    }

    let sum_data: f32 = data_len.iter().sum();
    let sum_proc: f32 = proc_len.iter().sum();
    println!(
        "H7_JOY_DANCE: keys_count={}, data_path_total={sum_data:.3} m (Head={:.2}, HandL={:.2}, HandR={:.2}, FootL={:.2}, FootR={:.2}), osc_channels_in_data=0",
        clip.keys.len(), data_len[0], data_len[1], data_len[2], data_len[3], data_len[4]
    );
    println!(
        "H7_JOY_DANCE_856c8ee_PARTIAL_BEATS_1_2: proc_path={sum_proc:.3} m (Beat 1+2 only subset; oscillating signals in 856c8ee: bounce, r_tap, wag/wag_f/wag_h, pump, k_l/k_r)"
    );
}

fn main() {
    check_unknown_keys();
    check_h4_turns();
    check_h5_spring();
    check_h6_semantics();
    check_h7_joy_dance();
}
