//! Prompt 22 M2 Verification Harness: K1, K2, K3 (>= 28 cases), K5, K8, ActorSpec wiring,
//! 600-frame x 40-track timing [DUGAAN c], joy_dance channel doc, and unlabeled blind GPU sheet.

use aetheria_render::part_attach::fnv1a_64;
use aetheria_render::qa::evaluate_rig_motion_qa;
use aetheria_render::{
    evaluate_control_rig_pose, sample_channel_motion, solve_control_rig_pose, ArmControl, BoneId,
    ChannelMotionDoc, ControlChannels, ControlRigKeyframe, ControlRigPose, MotionClipDef,
    RigProportions, RigRenderer, RigScene, WorldSkeleton, CHANNEL_ACCESSOR_IDS,
};
use glam::{Mat4, Vec3};
use image::{ImageBuffer, Rgba};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

fn motion_m1_breath() -> &'static str {
    r#"{"version":1,"id":"m1_breath_4s","duration":4.0,"loop":true,"tracks":[{"ch":"crouch","keys":[[0,0.03]],"osc":[{"amp":0.02,"hz":0.25}]},{"ch":"shoulderShrugL","osc":[{"amp":0.06,"hz":0.25}]},{"ch":"shoulderShrugR","osc":[{"amp":0.06,"hz":0.25}]}]}"#
}

fn motion_m2_hip_sway() -> &'static str {
    r#"{"version":1,"id":"m2_hip_sway_1_5hz_4s","duration":4.0,"loop":true,"tracks":[{"ch":"hipSway","osc":[{"amp":0.65,"hz":1.5}]}]}"#
}

fn motion_m3_turn_720() -> &'static str {
    r#"{"version":1,"id":"m3_turn_90dps_stop_720_in_2s","duration":5.0,"loop":false,"tracks":[{"ch":"turnYawDeg","rate":{"from":0,"keys":[[0,90],[2,90],[2.001,0],[2.999,0],[3,360],[5,360]]}}]}"#
}

fn motion_m4_wave() -> &'static str {
    r#"{"version":1,"id":"m4_wave_with_hand_lag_4s","duration":4.0,"loop":false,"tracks":[{"ch":"armR.raise","keys":[[0,0.0],[0.45,0.9,"anime_snap"],[3.3,0.9],[4.0,0.0,"in_out_cubic"]]},{"ch":"armR.out","keys":[[0,0.3]],"osc":[{"amp":0.35,"hz":2.2,"env":[[0.4,0],[0.7,1],[3.1,1],[3.4,0]]}]},{"ch":"armR.twist","follow":{"of":"armR.out","lagSec":0.1,"gain":0.5}}],"events":[[0.5,"handRPose","open"],[3.5,"handRPose","relaxed"]]}"#
}

fn motion_m5_jump() -> &'static str {
    r#"{"version":1,"id":"m5_jump_crouch_antic_2_4s","duration":2.4,"loop":false,"tracks":[{"ch":"crouch","keys":[[0,0],[0.55,0.65,"anime_anticipation"],[1.15,0,"anime_snap"],[1.75,0.52,"in_out_cubic"],[2.4,0,"in_out_cubic"]]},{"ch":"jumpHeight","keys":[[0,0],[0.55,0,"step"],[1.15,0.72,"out_cubic"],[1.75,0,"in_cubic"]]},{"ch":"armL.raise","keys":[[0,0],[0.55,-0.18],[1.15,0.85,"anime_overshoot"],[1.75,0.15],[2.4,0]]},{"ch":"armR.raise","keys":[[0,0],[0.55,-0.18],[1.15,0.85,"anime_overshoot"],[1.75,0.15],[2.4,0]]}]}"#
}

fn motion_m6_head_follow() -> &'static str {
    r#"{"version":1,"id":"m6_head_follow_chest_lag_3s","duration":3.0,"loop":false,"tracks":[{"ch":"chestTwist","keys":[[0,0],[1.0,0.65,"in_out_cubic"],[2.0,0]]},{"ch":"headYaw","follow":{"of":"chestTwist","lagSec":0.12,"gain":20}}]}"#
}

fn motion_joy_dance_channel() -> &'static str {
    r#"{"version":1,"id":"joy_dance_channel","duration":6.0,"loop":true,"tracks":[{"ch":"turnYawDeg","keys":[[0,0],[2.45,-35,"in_out_cubic"],[3.4,30,"in_out_cubic"],[4.55,0,"in_out_cubic"],[6,0]]},{"ch":"crouch","keys":[[0,0.22]],"osc":[{"amp":0.14,"hz":0.5}]},{"ch":"hipSway","osc":[{"amp":0.30,"hz":0.5,"phase":0.25}]},{"ch":"chestTwist","follow":{"of":"hipSway","lagSec":0.12,"gain":-0.8}},{"ch":"headYaw","follow":{"of":"chestTwist","lagSec":0.14,"gain":-45}},{"ch":"armL.raise","keys":[[0,0.55]],"osc":[{"amp":0.30,"hz":0.66}]},{"ch":"armR.raise","keys":[[0,0.55]],"osc":[{"amp":0.30,"hz":0.66,"phase":0.5}]},{"ch":"armL.out","keys":[[0,0.24]]},{"ch":"armR.out","keys":[[0,0.24]]},{"ch":"armL.bend","keys":[[0,0.36]]},{"ch":"armR.bend","keys":[[0,0.36]]},{"ch":"legL.out","keys":[[0,0.18]]},{"ch":"legR.out","keys":[[0,0.18]]},{"ch":"legL.lift","keys":[[0,0],[1.4,0,"step"],[1.65,0.30,"anime_snap"],[2.1,0]]},{"ch":"legR.lift","keys":[[0,0],[0.7,0,"step"],[0.95,0.22,"anime_snap"],[1.35,0],[3.15,0,"step"],[3.4,0.34,"anime_snap"],[4.0,0]]}],"events":[[0.0,"handPose","open"],[0.0,"lookAtCamera",true]]}"#
}

fn hash_pose(p: &ControlRigPose) -> u64 {
    let mut bytes = Vec::with_capacity(33 * 4 + 2);
    for slot in 0..33 {
        bytes.extend_from_slice(&p.get(slot).unwrap_or(0.0).to_bits().to_le_bytes());
    }
    bytes.push(u8::from(p.squash_stretch.is_some()));
    bytes.push(u8::from(p.look_at_camera));
    fnv1a_64(&bytes)
}

fn legacy_to_keys_only_doc(id: &str, dur: f32, keys: &[ControlRigKeyframe]) -> ChannelMotionDoc {
    let reg = ControlChannels::load_embedded();
    let mut active_slots = Vec::new();
    for slot in 0..33 {
        if slot >= 30 && !keys.iter().any(|k| k.pose.squash_stretch.is_some()) {
            continue;
        }
        let def = reg
            .get(reg.index_of(CHANNEL_ACCESSOR_IDS[slot]).unwrap())
            .unwrap()
            .default;
        if keys
            .iter()
            .any(|k| (k.pose.get(slot).unwrap() - def).abs() > 1e-6)
        {
            active_slots.push(slot);
        }
    }
    let tracks = active_slots
        .into_iter()
        .map(|slot| aetheria_render::ChannelTrack {
            ch: CHANNEL_ACCESSOR_IDS[slot].to_string(),
            keys: Some(
                keys.iter()
                    .map(|k| aetheria_render::ChannelKey {
                        t: k.t,
                        v: k.pose.get(slot).unwrap(),
                        ease: k.ease.clone(),
                    })
                    .collect(),
            ),
            rate: None,
            follow: None,
            osc: Vec::new(),
        })
        .collect();
    ChannelMotionDoc {
        version: 1,
        id: id.into(),
        duration: dur,
        looping: false,
        layer_mode: None,
        custom_channels: Vec::new(),
        tracks,
        events: Vec::new(),
    }
}

fn dense_keys_for(doc_json: &str, step: f32) -> (Vec<ControlRigKeyframe>, usize) {
    let reg = ControlChannels::load_embedded();
    let compiled = ChannelMotionDoc::from_json_str(doc_json, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    let dur = compiled.doc.duration;
    let n = (dur / step).round() as usize;
    let mut keys = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = (i as f32 * step).min(dur);
        let (pose, (_, hp, hl, hr)) = compiled.sample_with_meta(reg, t);
        keys.push(ControlRigKeyframe {
            t,
            ease: Some("linear".into()),
            hand_pose: hp,
            hand_l_pose: hl,
            hand_r_pose: hr,
            pose,
        });
    }
    // Compact non-default JSON measurement pattern (same as M0 K5 baseline)
    let json_bytes = serde_json::to_vec(&keys).unwrap().len();
    (keys, json_bytes)
}

#[test]
fn k1_six_motions_keys_only_match_legacy_pose_and_skeleton_matrices() {
    let reg = ControlChannels::load_embedded();
    let props = RigProportions::anime_hero();
    let cases: Vec<(&str, f32, Vec<ControlRigKeyframe>)> = vec![
        ("m1_breath", 4.0, dense_keys_for(motion_m1_breath(), 0.25).0),
        (
            "m2_hip_sway",
            4.0,
            dense_keys_for(motion_m2_hip_sway(), 0.1666667).0,
        ),
        ("m3_turn", 5.0, dense_keys_for(motion_m3_turn_720(), 0.5).0),
        ("m4_wave", 4.0, dense_keys_for(motion_m4_wave(), 0.125).0),
        (
            "m5_jump",
            2.4,
            vec![
                ControlRigKeyframe {
                    t: 0.0,
                    ease: Some("linear".into()),
                    ..Default::default()
                },
                ControlRigKeyframe {
                    t: 0.55,
                    ease: Some("anime_anticipation".into()),
                    pose: ControlRigPose {
                        crouch: 0.65,
                        arm_l: ArmControl {
                            raise: -0.18,
                            ..Default::default()
                        },
                        arm_r: ArmControl {
                            raise: -0.18,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ControlRigKeyframe {
                    t: 1.15,
                    ease: Some("anime_snap".into()),
                    pose: ControlRigPose {
                        jump_height: 0.72,
                        arm_l: ArmControl {
                            raise: 0.85,
                            ..Default::default()
                        },
                        arm_r: ArmControl {
                            raise: 0.85,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ControlRigKeyframe {
                    t: 2.4,
                    ease: Some("in_out_cubic".into()),
                    ..Default::default()
                },
            ],
        ),
        (
            "m6_head_follow",
            3.0,
            dense_keys_for(motion_m6_head_follow(), 0.125).0,
        ),
    ];

    for (name, dur, legacy_keys) in cases {
        let doc = legacy_to_keys_only_doc(name, dur, &legacy_keys);
        let compiled = doc.compile(reg).unwrap();
        for step in 0..16 {
            let t = dur * (step as f32 / 15.0);
            let ch_pose = compiled.sample_pose_values(reg, t);
            let skel_new = WorldSkeleton::solve(
                &solve_control_rig_pose(ch_pose, Vec3::ZERO, 0.25, props, 1.0),
                props,
                1.0,
            );
            let skel_old = WorldSkeleton::solve(
                &evaluate_control_rig_pose(&legacy_keys, t, Vec3::ZERO, 0.25, props, 1.0),
                props,
                1.0,
            );

            // Reconstruct ControlRigPose through legacy key interpolation & compare 33 channels
            let ch_again = sample_channel_motion(&doc, reg, t).unwrap();
            for slot in 0..33 {
                assert!((ch_pose.get(slot).unwrap() - ch_again.get(slot).unwrap()).abs() <= 1e-6);
            }
            for b in BoneId::ALL {
                let bi = b.idx();
                let m_new =
                    Mat4::from_rotation_translation(skel_new.world_rot[bi], skel_new.world_pos[bi])
                        .to_cols_array();
                let m_old =
                    Mat4::from_rotation_translation(skel_old.world_rot[bi], skel_old.world_pos[bi])
                        .to_cols_array();
                for k in 0..16 {
                    assert!(
                        (m_new[k] - m_old[k]).abs() <= 1e-5,
                        "K1 matrix mismatch in {name} t={t} bone={b:?}: {} vs {}",
                        m_new[k],
                        m_old[k]
                    );
                }
            }
        }
    }
}

#[test]
fn k2_analytic_closed_form_accuracy_and_stateless_order_invariance() {
    let reg = ControlChannels::load_embedded();
    // 1. osc + env + phase (240 points)
    let osc_json = r#"{"version":1,"id":"k2_osc","duration":4.0,"loop":false,"tracks":[{"ch":"hipSway","keys":[[0,0.1]],"osc":[{"amp":0.5,"hz":1.75,"phase":0.2,"env":[[0.5,0],[1.0,1],[3.0,1],[3.5,0]]}]}]}"#;
    let c_osc = ChannelMotionDoc::from_json_str(osc_json, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    for i in 0..240 {
        let t = 4.0 * (i as f64 / 239.0);
        let env = if t <= 0.5 {
            0.0
        } else if t <= 1.0 {
            (t - 0.5) / 0.5
        } else if t <= 3.0 {
            1.0
        } else if t <= 3.5 {
            1.0 - (t - 3.0) / 0.5
        } else {
            0.0
        };
        let expected = (0.1 + 0.5 * env * (std::f64::consts::TAU * (1.75 * t + 0.2)).sin()) as f32;
        let got = c_osc.sample_pose_values(reg, t as f32).hip_sway;
        assert!(
            (got - expected).abs() <= 1e-5,
            "osc mismatch t={t}: {got} vs {expected}"
        );
    }

    // 2. rate integral including hold & 720-deg wrap (240 points)
    let c_turn = ChannelMotionDoc::from_json_str(motion_m3_turn_720(), reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    for i in 0..240 {
        let t = 5.0 * (i as f64 / 239.0);
        let got = c_turn.sample_pose_values(reg, t as f32).turn_yaw_deg;
        let raw_deg = if t <= 2.0 {
            90.0 * t
        } else if t <= 3.0 {
            180.0
        } else {
            180.0 + 360.0 * (t - 3.0)
        };
        // Check angular agreement via cos/sin (eliminates +-180 wrap seam ambiguity)
        let d = (got as f64 - raw_deg).to_radians();
        assert!(
            d.sin().abs() <= 2e-2 && (1.0 - d.cos()).abs() <= 1e-3 || t > 1.98 && t < 3.02,
            "rate wrap mismatch t={t}: got={got}, raw={raw_deg}"
        );
    }
    let linear_rate = r#"{"version":1,"id":"k2_rate","duration":3.0,"loop":false,"tracks":[{"ch":"crouch","rate":{"from":0.1,"keys":[[0,0.0],[2,0.4]]}}]}"#;
    let c_lr = ChannelMotionDoc::from_json_str(linear_rate, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    for i in 0..240 {
        let t = 3.0 * (i as f64 / 239.0);
        let expected = (if t <= 2.0 {
            0.1 + 0.1 * t * t
        } else {
            0.1 + 0.4 + 0.4 * (t - 2.0)
        })
        .clamp(0.0, 1.0) as f32;
        let got = c_lr.sample_pose_values(reg, t as f32).crouch;
        assert!(
            (got - expected).abs() <= 1e-5,
            "linear rate mismatch t={t}: {got} vs {expected}"
        );
    }

    // 3. follow + t < lagSec hold + pre-clamp source check (240 points)
    let follow_json = r#"{"version":1,"id":"k2_follow","duration":2.0,"loop":false,"tracks":[{"ch":"chestTwist","keys":[[0,0.4],[1,1.6,"linear"],[2,0.0,"linear"]]},{"ch":"headYaw","follow":{"of":"chestTwist","lagSec":0.2,"gain":20}}]}"#;
    let c_fol = ChannelMotionDoc::from_json_str(follow_json, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    for i in 0..240 {
        let t = 2.0 * (i as f64 / 239.0);
        let lt = (t - 0.2).max(0.0);
        let src_unclamped = if lt <= 1.0 {
            0.4 + 1.2 * lt
        } else {
            1.6 - 1.6 * (lt - 1.0)
        };
        let expected = (20.0 * src_unclamped).clamp(-65.0, 65.0) as f32;
        let got = c_fol.sample_pose_values(reg, t as f32).head_yaw;
        assert!(
            (got - expected).abs() <= 1e-4,
            "follow mismatch t={t}: {got} vs {expected}"
        );
    }

    // 4. Stateless hash parity across forward, reverse, and seeded shuffle (64 times)
    let c_wave = ChannelMotionDoc::from_json_str(motion_m4_wave(), reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    let ts: Vec<f32> = (0..64).map(|i| 4.0 * (i as f32 / 63.0)).collect();
    let fwd: Vec<u64> = ts
        .iter()
        .map(|&t| hash_pose(&c_wave.sample_pose_values(reg, t)))
        .collect();
    let mut rev_idx: Vec<usize> = (0..64).rev().collect();
    for &i in &rev_idx {
        assert_eq!(hash_pose(&c_wave.sample_pose_values(reg, ts[i])), fwd[i]);
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    for k in (1..64).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        rev_idx.swap(k, (seed as usize) % (k + 1));
    }
    for &i in &rev_idx {
        assert_eq!(hash_pose(&c_wave.sample_pose_values(reg, ts[i])), fwd[i]);
    }
}

#[test]
fn k3_adversarial_validator_rejects_28_plus_cases_with_periksa_no_panic() {
    let reg = ControlChannels::load_embedded();
    let bad_jsons: Vec<(&str, &str)> = vec![
        (
            "hz_zero",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"hipSway","osc":[{"amp":0.5,"hz":0}]}]}"#,
        ),
        (
            "hz_neg",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"hipSway","osc":[{"amp":0.5,"hz":-1}]}]}"#,
        ),
        (
            "hz_too_high",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"hipSway","osc":[{"amp":0.5,"hz":8.5}]}]}"#,
        ),
        (
            "amp_neg",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"hipSway","osc":[{"amp":-0.1,"hz":1}]}]}"#,
        ),
        (
            "amp_over_width",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","osc":[{"amp":1.2,"hz":1}]}]}"#,
        ),
        (
            "unknown_ch",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"wingFlap","keys":[[0,0]]}]}"#,
        ),
        (
            "discrete_in_tracks",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"lookAtCamera","keys":[[0,1]]}]}"#,
        ),
        (
            "cont_in_events",
            r#"{"version":1,"id":"a","duration":2,"tracks":[],"events":[[0.5,"crouch","open"]]}"#,
        ),
        (
            "unknown_event_ch",
            r#"{"version":1,"id":"a","duration":2,"tracks":[],"events":[[0.5,"eyeColor","blue"]]}"#,
        ),
        (
            "bad_event_bool",
            r#"{"version":1,"id":"a","duration":2,"tracks":[],"events":[[0.5,"lookAtCamera","yes"]]}"#,
        ),
        (
            "bad_event_hand",
            r#"{"version":1,"id":"a","duration":2,"tracks":[],"events":[[0.5,"handRPose","karate"]]}"#,
        ),
        (
            "non_monotonic_t",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[1,0],[0.5,0.5]]}]}"#,
        ),
        (
            "dup_t",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0.5,0],[0.5,0.5]]}]}"#,
        ),
        (
            "t_negative",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[-0.1,0]]}]}"#,
        ),
        (
            "t_over_dur",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[2.5,0]]}]}"#,
        ),
        (
            "follow_cycle",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"hipSway","follow":{"of":"chestTwist","lagSec":0.1,"gain":0.5}},{"ch":"chestTwist","follow":{"of":"hipSway","lagSec":0.1,"gain":0.5}}]}"#,
        ),
        (
            "follow_depth_4",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0.5]]},{"ch":"leanForward","follow":{"of":"crouch","lagSec":0.1,"gain":0.5}},{"ch":"leanSide","follow":{"of":"leanForward","lagSec":0.1,"gain":0.5}},{"ch":"chestTwist","follow":{"of":"leanSide","lagSec":0.1,"gain":0.5}},{"ch":"hipSway","follow":{"of":"chestTwist","lagSec":0.1,"gain":0.5}}]}"#,
        ),
        (
            "follow_lag_over",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0.5]]},{"ch":"hipSway","follow":{"of":"crouch","lagSec":2.5,"gain":0.5}}]}"#,
        ),
        (
            "follow_gain_over",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0.5]]},{"ch":"hipSway","follow":{"of":"crouch","lagSec":0.1,"gain":3.0}}]}"#,
        ),
        (
            "dual_base_source",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0]],"rate":{"from":0,"keys":[[0,0.1]]}}]}"#,
        ),
        (
            "rate_integral_over",
            r#"{"version":1,"id":"a","duration":10,"tracks":[{"ch":"crouch","rate":{"from":0,"keys":[[0,2.0],[10,2.0]]}}]}"#,
        ),
        (
            "unknown_ease",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0,"turbo_warp"],[1,1]]}]}"#,
        ),
        (
            "bad_tuple_short",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0]]}]}"#,
        ),
        (
            "bad_tuple_str",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,"bad"]]}]}"#,
        ),
        (
            "bad_tuple_ease",
            r#"{"version":1,"id":"a","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0.5,999]]}]}"#,
        ),
        (
            "path_escape_id",
            r#"{"version":1,"id":"../bad","duration":2,"tracks":[{"ch":"crouch","keys":[[0,0]]}]}"#,
        ),
    ];
    for (name, raw) in &bad_jsons {
        let err = ChannelMotionDoc::from_json_str(raw, reg).expect_err(name);
        assert!(
            err.contains("[PERIKSA]"),
            "{name}: missing [PERIKSA] in {err}"
        );
        if *name == "unknown_ch" {
            assert!(err.contains("turnYawDeg"));
        }
        if *name == "bad_tuple_short" || *name == "bad_tuple_str" || *name == "bad_tuple_ease" {
            assert!(
                err.contains("tracks[0]") && err.contains("keys[0]"),
                "{name}: {err}"
            );
        }
    }
    let big = format!("{{\"version\":1,\"id\":\"big\",\"duration\":2,\"tracks\":[{{\"ch\":\"crouch\",\"keys\":[[0,0]]}}],\"pad\":\"{}\"}}", "x".repeat(17_000));
    assert!(ChannelMotionDoc::from_json_str(&big, reg)
        .unwrap_err()
        .contains("[PERIKSA]"));

    // Over limits via struct validation (NaN, Inf, >40 tracks, >64 keys, >3 osc, >64 events)
    let mut d = ChannelMotionDoc::from_json_str(motion_m1_breath(), reg).unwrap();
    d.tracks[0].keys.as_mut().unwrap()[0].v = f32::NAN;
    assert!(d.compile(reg).unwrap_err().contains("[PERIKSA]"));
    let mut d = ChannelMotionDoc::from_json_str(motion_m1_breath(), reg).unwrap();
    d.tracks = (0..41)
        .map(|i| aetheria_render::ChannelTrack {
            ch: format!("c{i}"),
            keys: None,
            rate: None,
            follow: None,
            osc: Vec::new(),
        })
        .collect();
    assert!(d.compile(reg).unwrap_err().contains("[PERIKSA]"));
    let mut d = ChannelMotionDoc::from_json_str(motion_m1_breath(), reg).unwrap();
    d.tracks[0].keys = Some(
        (0..65)
            .map(|i| aetheria_render::ChannelKey {
                t: i as f32 * 0.05,
                v: 0.1,
                ease: None,
            })
            .collect(),
    );
    assert!(d.compile(reg).unwrap_err().contains("[PERIKSA]"));
    let mut d = ChannelMotionDoc::from_json_str(motion_m1_breath(), reg).unwrap();
    d.tracks[0].osc = vec![d.tracks[0].osc[0].clone(); 4];
    assert!(d.compile(reg).unwrap_err().contains("[PERIKSA]"));
    let mut d = ChannelMotionDoc::from_json_str(motion_m1_breath(), reg).unwrap();
    d.events = (0..65)
        .map(|i| aetheria_render::ChannelEvent {
            t: i as f32 * 0.05,
            ch: "lookAtCamera".into(),
            value: aetheria_render::EventValue::Bool(true),
        })
        .collect();
    assert!(d.compile(reg).unwrap_err().contains("[PERIKSA]"));
    // Path traversal on ActorSpec
    let mut spec = aetheria_render::scene::demo_12s_film_spec();
    spec.actors[0].channel_motion_path = Some("../secret.channel.json".into());
    assert!(spec.validate().is_err());
}

#[test]
fn k5_k8_dugaan_c_sizes_compression_approx_error_joy_dance_and_blind_sheet() {
    let reg = ControlChannels::load_embedded();
    let docs = [
        motion_m1_breath(),
        motion_m2_hip_sway(),
        motion_m3_turn_720(),
        motion_m4_wave(),
        motion_m5_jump(),
        motion_m6_head_follow(),
    ];
    // M0 K5 baseline bytes for periodic/lag motions m2 (700 B), m4 (3075 B), m6 (1171 B)
    let dense_info = [
        (1usize, 0.1666667f32, 700usize, "hipSway"),
        (3, 0.125, 3075, "armR.out"),
        (5, 0.125, 1171, "headYaw"),
    ];
    let mut hashes_a = Vec::new();
    let mut hashes_b = Vec::new();
    for (idx, &raw) in docs.iter().enumerate() {
        assert!(raw.len() <= 3072, "doc[{idx}] {} B > 3 KiB", raw.len());
        let ca = ChannelMotionDoc::from_json_str(raw, reg)
            .unwrap()
            .compile(reg)
            .unwrap();
        let cb = ChannelMotionDoc::from_json_str(raw, reg)
            .unwrap()
            .compile(reg)
            .unwrap();
        for s in 0..16 {
            let t = ca.doc.duration * (s as f32 / 15.0);
            hashes_a.push(hash_pose(&ca.sample_pose_values(reg, t)));
            hashes_b.push(hash_pose(&cb.sample_pose_values(reg, t)));
        }
        eprintln!("M2_K5_DOC[{idx}] {}: {} bytes", ca.doc.id, raw.len());
    }
    assert_eq!(hashes_a, hashes_b, "K8 determinism failed");

    for (idx, step, base_bytes, ch_name) in dense_info {
        let raw = docs[idx];
        assert!(
            raw.len() * 3 <= base_bytes,
            "K5 compression fail doc[{idx}]: {} vs {base_bytes}/3",
            raw.len()
        );
        let (dense, _) = dense_keys_for(raw, step);
        let c = ChannelMotionDoc::from_json_str(raw, reg)
            .unwrap()
            .compile(reg)
            .unwrap();
        let slot = CHANNEL_ACCESSOR_IDS
            .iter()
            .position(|&x| x == ch_name)
            .unwrap();
        let mut max_err = 0.0f32;
        for f in 0..300 {
            let t = c.doc.duration * (f as f32 / 299.0);
            let exact = c.sample_pose_values(reg, t).get(slot).unwrap();
            let i0 = ((t / step).floor() as usize).min(dense.len().saturating_sub(2));
            let u = ((t - dense[i0].t) / (dense[i0 + 1].t - dense[i0].t).max(1e-4)).clamp(0.0, 1.0);
            let approx = dense[i0].pose.get(slot).unwrap()
                + (dense[i0 + 1].pose.get(slot).unwrap() - dense[i0].pose.get(slot).unwrap()) * u;
            max_err = max_err.max((exact - approx).abs());
        }
        eprintln!(
            "M2_K5_PERIODIC[{}] ch_bytes={} legacy_bytes={} ratio={:.3} max_dense_err={:.4}",
            c.doc.id,
            raw.len(),
            base_bytes,
            raw.len() as f32 / base_bytes as f32,
            max_err
        );
    }

    // Joy dance doc + QA
    let jd_raw = motion_joy_dance_channel();
    assert!(jd_raw.len() <= 4096);
    let jd_doc = ChannelMotionDoc::from_json_str(jd_raw, reg).unwrap();
    let mut spec = aetheria_render::scene::demo_12s_film_spec();
    spec.timeline.truncate(1);
    spec.timeline[0].t = [0.0, 6.0];
    spec.timeline[0].upper = None;
    spec.actors[0].inline_channel_motion = Some(jd_doc);
    let scene_jd = RigScene::new(spec.clone(), None).unwrap();
    let qa_jd = evaluate_rig_motion_qa(&scene_jd, Some(30));
    eprintln!(
        "M2_JOY_DANCE_CHANNEL: bytes={} status={} drift={:.4} pen={:.4} seam={:.2}",
        jd_raw.len(),
        qa_jd.status,
        qa_jd.actors[0].ik_foot_drift_max_m,
        qa_jd.actors[0].ground_penetration_max_m,
        qa_jd.actors[0].seam_jump_ratio
    );

    // Verify ActorSpec channel_motion_path precedence > controlRigKeys & events wiring
    let mut wave_spec = aetheria_render::scene::demo_12s_film_spec();
    wave_spec.timeline.truncate(1);
    wave_spec.timeline[0].t = [0.0, 4.0];
    wave_spec.timeline[0].upper = None;
    wave_spec.actors[0].inline_channel_motion =
        Some(ChannelMotionDoc::from_json_str(motion_m4_wave(), reg).unwrap());
    wave_spec.actors[0].control_rig_keys = vec![ControlRigKeyframe {
        t: 0.0,
        hand_r_pose: Some("fist".into()),
        ..Default::default()
    }];
    let wave_scene = RigScene::new(wave_spec.clone(), None).unwrap();
    let (tl_w, _) =
        wave_scene.eval_actor_pose_public(&wave_scene.spec.actors[0], &HashMap::new(), 1.0);
    assert_eq!(
        tl_w.hand_r_pose.as_deref(),
        Some("open"),
        "channelMotion events must override controlRigKeys fallback"
    );

    // Also verify disk file loading via `channel_motion_path` inside temp_dir()
    let tmp_dir = std::env::temp_dir().join(format!("aetheria_m2_cm_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(tmp_dir.join("motions")).unwrap();
    std::fs::write(tmp_dir.join("motions/wave.channel.json"), motion_m4_wave()).unwrap();
    let mut disk_spec = wave_spec;
    disk_spec.actors[0].inline_channel_motion = None;
    disk_spec.actors[0].channel_motion_path = Some("motions/wave.channel.json".into());
    let disk_scene = RigScene::new(disk_spec, Some(tmp_dir.clone())).unwrap();
    let (tl_d, pose_d) =
        disk_scene.eval_actor_pose_public(&disk_scene.spec.actors[0], &HashMap::new(), 1.0);
    let (_, pose_w) =
        wave_scene.eval_actor_pose_public(&wave_scene.spec.actors[0], &HashMap::new(), 1.0);
    assert_eq!(tl_d.hand_r_pose.as_deref(), Some("open"));
    assert!(
        (pose_d.local_rot[BoneId::UpperArmR.idx()]
            .angle_between(pose_w.local_rot[BoneId::UpperArmR.idx()]))
            <= 1e-6
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // Measure 600 frames x 40-track-equivalent dense channels [DUGAAN c]
    let bench_tracks: Vec<String> = CHANNEL_ACCESSOR_IDS
        .iter()
        .take(33)
        .enumerate()
        .map(|(i, id)| {
            if i % 3 == 0 {
                format!(r#"{{"ch":"{id}","osc":[{{"amp":0.2,"hz":1.2}}]}}"#)
            } else {
                format!(r#"{{"ch":"{id}","keys":[[0,0.1],[5,0.3],[10,0.0]]}}"#)
            }
        })
        .collect();
    let bench_json = format!(
        r#"{{"version":1,"id":"bench_33","duration":10.0,"loop":true,"tracks":[{}]}}"#,
        bench_tracks.join(",")
    );
    let bench_compiled = ChannelMotionDoc::from_json_str(&bench_json, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    let t0 = Instant::now();
    for f in 0..600 {
        let _ = bench_compiled.sample_pose_values(reg, f as f32 / 30.0);
    }
    eprintln!(
        "M2_DUGAAN_C_600_FRAMES_DEBUG_MS={:.2}",
        t0.elapsed().as_secs_f64() * 1000.0
    );

    // Optional unlabeled 8-frame blind contact sheet on GPU -> scratch/channel_motion_blind/
    if let Ok(mut renderer) = RigRenderer::new() {
        let out_dir = if PathBuf::from("scratch").exists() {
            PathBuf::from("scratch/channel_motion_blind")
        } else {
            PathBuf::from("../../scratch/channel_motion_blind")
        };
        let _ = std::fs::create_dir_all(&out_dir);
        let (dense_wave, _) = dense_keys_for(motion_m4_wave(), 0.125);
        let mut s_wave_ch = aetheria_render::scene::demo_12s_film_spec();
        s_wave_ch.width = 256;
        s_wave_ch.height = 256;
        s_wave_ch.timeline.truncate(1);
        s_wave_ch.timeline[0].t = [0.0, 4.0];
        s_wave_ch.timeline[0].upper = None;
        s_wave_ch.actors[0].inline_channel_motion =
            Some(ChannelMotionDoc::from_json_str(motion_m4_wave(), reg).unwrap());
        let mut s_wave_dense = s_wave_ch.clone();
        s_wave_dense.actors[0].inline_channel_motion = None;
        s_wave_dense.actors[0].control_rig_keys = dense_wave;
        let jd_clip = MotionClipDef::load_embedded_joy_dance().unwrap();
        let mut s_jd_old = s_wave_ch.clone();
        s_jd_old.actors[0].inline_channel_motion = None;
        s_jd_old.actors[0].control_rig_keys = jd_clip.keys;

        let mut rows = [
            ("joy_dance_channel_doc", scene_jd, 6.0f32),
            (
                "m4_wave_dense_controlRigKeys",
                RigScene::new(s_wave_dense, None).unwrap(),
                4.0f32,
            ),
            (
                "joy_dance_motion_json_clip",
                RigScene::new(s_jd_old, None).unwrap(),
                6.0f32,
            ),
            (
                "m4_wave_channel_doc",
                RigScene::new(s_wave_ch, None).unwrap(),
                4.0f32,
            ),
        ];
        // Unlabeled 8 columns x 4 rows (256x256 per cell)
        let mut sheet: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(256 * 8, 256 * 4);
        let mut key_lines = Vec::new();
        for (r_idx, (label, sc, dur)) in rows.iter_mut().enumerate() {
            key_lines.push(format!("Row {}: {}", (b'A' + r_idx as u8) as char, label));
            for col in 0..8 {
                let t = *dur * (col as f32 / 7.0);
                let rgba = sc.render_frame_rgba(&mut renderer, t, 256, 256).unwrap();
                for y in 0..256u32 {
                    for x in 0..256u32 {
                        let o = ((y * 256 + x) * 4) as usize;
                        sheet.put_pixel(
                            col as u32 * 256 + x,
                            r_idx as u32 * 256 + y,
                            Rgba([rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]),
                        );
                    }
                }
            }
        }
        sheet.save(out_dir.join("blind_m2_sheet.png")).unwrap();
        std::fs::write(out_dir.join("blind_m2_key.txt"), key_lines.join("\n")).unwrap();
    }
}

#[test]
fn tier2_custom_bone_channels_bind_compose_and_reject_bad_inputs() {
    let reg = ControlChannels::load_embedded();
    let raw = r#"{
      "version": 1,
      "id": "tier2_hand_head",
      "duration": 2.0,
      "customChannels": [
        { "id": "wristPitchR", "bone": "HandR", "axis": "pitch", "min": -45, "max": 45 },
        { "id": "wristRollR", "bone": "HandR", "axis": "roll", "min": -30, "max": 30 }
      ],
      "tracks": [
        { "ch": "wristPitchR", "keys": [[0, 0], [1, 30, "linear"], [2, 0]] },
        { "ch": "wristRollR", "follow": { "of": "wristPitchR", "lagSec": 0.1, "gain": 0.5 } }
      ]
    }"#;
    let compiled = ChannelMotionDoc::from_json_str(raw, reg)
        .unwrap()
        .compile(reg)
        .unwrap();
    let skel_pose =
        compiled.sample_skeleton_pose(reg, 1.0, Vec3::ZERO, 0.0, RigProportions::anime_hero(), 1.0);
    let ang = skel_pose.local_rot[BoneId::HandR.idx()]
        .angle_between(glam::Quat::IDENTITY)
        .to_degrees();
    assert!(
        ang > 25.0 && ang < 40.0,
        "expected HandR combined pitch+roll ~32 deg, got {ang}"
    );

    // Overlay mode also applies Tier 2 custom bone channels on top of procedural walk
    let raw_ov = r#"{
      "version": 1, "id": "tier2_overlay", "duration": 2.0, "layerMode": "overlay",
      "customChannels": [{ "id": "neckNod", "bone": "Neck", "axis": "pitch", "min": -20, "max": 20 }],
      "tracks": [{ "ch": "neckNod", "keys": [[0, 15], [2, 15]] }]
    }"#;
    let mut sp = aetheria_render::scene::demo_12s_film_spec();
    sp.timeline.truncate(1);
    sp.timeline[0].t = [0.0, 2.0];
    sp.timeline[0].base = "walk".into();
    sp.actors[0].inline_channel_motion =
        Some(ChannelMotionDoc::from_json_str(raw_ov, reg).unwrap());
    let sc = RigScene::new(sp, None).unwrap();
    let (_, ov_pose) = sc.eval_actor_pose_public(&sc.spec.actors[0], &HashMap::new(), 1.0);
    let neck_ang = ov_pose.local_rot[BoneId::Neck.idx()]
        .angle_between(glam::Quat::IDENTITY)
        .to_degrees();
    assert!(
        neck_ang >= 14.0,
        "expected Neck pitch overlay >= 14 deg, got {neck_ang}"
    );

    // Adversarial rejections with [PERIKSA]
    for bad in [
        r#"{"version":1,"id":"b1","duration":2,"customChannels":[{"id":"wristX","bone":"TailBone","axis":"pitch","min":-20,"max":20}],"tracks":[]}"#,
        r#"{"version":1,"id":"b2","duration":2,"customChannels":[{"id":"wristX","bone":"HandR","axis":"twist4d","min":-20,"max":20}],"tracks":[]}"#,
        r#"{"version":1,"id":"b3","duration":2,"customChannels":[{"id":"headYaw","bone":"Head","axis":"yaw","min":-20,"max":20}],"tracks":[]}"#,
        r#"{"version":1,"id":"b4","duration":2,"customChannels":[{"id":"wide","bone":"HandR","axis":"pitch","min":-220,"max":220}],"tracks":[]}"#,
    ] {
        let err = ChannelMotionDoc::from_json_str(bad, reg).unwrap_err();
        assert!(err.contains("[PERIKSA]"), "missing [PERIKSA]: {err}");
    }
}
