//! Prompt 22 M3 K6 & K8 Verification Harness:
//! - 8 injected biomechanical/channel defects detected with 0 false negatives
//! - 3 clean control motions verified as `status == "pass"` with 0 false positives
//! - Channel QA JSON <= 4096 bytes & byte-for-byte deterministic across repeated calls

use aetheria_render::{
    evaluate_rig_channel_qa, ChannelMotionDoc, ControlChannels, ControlRigKeyframe, ControlRigPose,
    LegControl, RigScene,
};

fn build_scene_with_channel_json(raw: &str) -> RigScene {
    let reg = ControlChannels::load_embedded();
    let doc = ChannelMotionDoc::from_json_str(raw, reg).expect("valid ChannelMotionDoc JSON");
    let mut spec = aetheria_render::demo_12s_film_spec();
    spec.fps = 24;
    spec.timeline.truncate(1);
    spec.timeline[0].t = [0.0, doc.duration];
    spec.timeline[0].upper = None;
    spec.camera.truncate(1);
    spec.camera[0].t = [0.0, doc.duration];
    spec.actors[0].inline_channel_motion = Some(doc);
    RigScene::new(spec, None).expect("RigScene::new")
}

#[test]
fn k6_detects_all_8_injected_defects_and_passes_3_clean_controls_under_4kib() {
    // 3 clean controls -> status == "pass" (0 false positives)
    let clean_breath = r#"{"version":1,"id":"m1_breath","duration":4.0,"loop":true,"tracks":[{"ch":"crouch","keys":[[0,0.03]],"osc":[{"amp":0.02,"hz":0.25}]},{"ch":"shoulderShrugL","osc":[{"amp":0.06,"hz":0.25}]},{"ch":"shoulderShrugR","osc":[{"amp":0.06,"hz":0.25}]}]}"#;
    let clean_wave = r#"{"version":1,"id":"m4_wave","duration":4.0,"loop":false,"tracks":[{"ch":"armR.raise","keys":[[0,0.0],[0.6,0.9,"in_out_cubic"],[3.2,0.9],[4.0,0.0,"in_out_cubic"]]},{"ch":"armR.out","keys":[[0,0.3]],"osc":[{"amp":0.28,"hz":1.8,"env":[[0.6,0],[0.9,1],[3.0,1],[3.3,0]]}]},{"ch":"armR.twist","follow":{"of":"armR.out","lagSec":0.1,"gain":0.5}}],"events":[[0.5,"handRPose","open"],[3.5,"handRPose","relaxed"]]}"#;
    let clean_follow = r#"{"version":1,"id":"m6_follow","duration":3.0,"loop":false,"tracks":[{"ch":"chestTwist","keys":[[0,0],[1.0,0.65,"in_out_cubic"],[2.0,0]]},{"ch":"headYaw","follow":{"of":"chestTwist","lagSec":0.12,"gain":20}}]}"#;

    for raw in [clean_breath, clean_wave, clean_follow] {
        let sc = build_scene_with_channel_json(raw);
        let qa_a = evaluate_rig_channel_qa(&sc, Some(24));
        let qa_b = evaluate_rig_channel_qa(&sc, Some(24));
        let json_a = serde_json::to_string(&qa_a).unwrap();
        let json_b = serde_json::to_string(&qa_b).unwrap();
        assert_eq!(json_a, json_b, "K8 byte-for-byte determinism failed");
        assert!(json_a.len() <= 4096, "K6 JSON > 4 KiB: {}", json_a.len());
        assert_eq!(
            qa_a.status,
            "pass",
            "False positive on clean control {}: {:?}",
            qa_a.issues.len(),
            qa_a.issues
        );
    }

    // Defect 1: Saturation >= 25% of time (headYaw follows chestTwist with gain=120 -> hits +-65 deg!)
    let d1 = r#"{"version":1,"id":"d1_sat","duration":2.0,"tracks":[{"ch":"chestTwist","keys":[[0,0],[0.3,1.0],[1.7,1.0],[2.0,0]]},{"ch":"headYaw","follow":{"of":"chestTwist","lagSec":0.05,"gain":120}}]}"#;
    let r1 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d1), Some(24));
    assert_ne!(r1.status, "pass");
    assert!(
        r1.channels
            .iter()
            .any(|c| c.ch == "headYaw" && c.sat_pct >= 25.0),
        "r1: {:?}",
        r1
    );
    assert!(r1
        .issues
        .iter()
        .any(|i| i.contains("headYaw") && i.contains("saturated")));

    // Defect 2: Rate windup (crouch rate integrates past [0, 1] and clamps)
    let d2 = r#"{"version":1,"id":"d2_windup","duration":4.0,"tracks":[{"ch":"crouch","rate":{"from":0.0,"keys":[[0,1.2],[4,1.2]]}}]}"#;
    let r2 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d2), Some(24));
    assert_ne!(r2.status, "pass");
    assert!(
        r2.issues
            .iter()
            .any(|i| i.contains("rate_windup") && i.contains("crouch")),
        "r2: {:?}",
        r2.issues
    );

    // Defect 3: Seam jump (loop boundary mismatch)
    let d3 = r#"{"version":1,"id":"d3_seam","duration":2.0,"loop":true,"tracks":[{"ch":"armR.raise","keys":[[0,0.0,"linear"],[2.0,1.0,"linear"]]}]}"#;
    let r3 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d3), Some(24));
    assert_ne!(r3.status, "pass");
    assert!(
        r3.seam.jump_ratio > 6.5,
        "expected seam jump > 6.5, got {}",
        r3.seam.jump_ratio
    );
    assert!(r3.issues.iter().any(|i| i.contains("seam_jump")));

    // Defect 4: Aliasing (hz = 7.5 Hz sampled at fps = 10 Hz -> Nyquist 5.0 Hz)
    let d4 = r#"{"version":1,"id":"d4_alias","duration":2.0,"tracks":[{"ch":"hipSway","osc":[{"amp":0.4,"hz":7.5}]}]}"#;
    let r4 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d4), Some(10));
    assert_ne!(r4.status, "pass");
    assert!(!r4.alias_risk.is_empty(), "expected aliasRisk non-empty");
    assert!(r4.issues.iter().any(|i| i.contains("Nyquist")));

    // Defect 5: Planted foot drift > 8mm/frame WITHOUT walk beat (base == "idle"!)
    let mut sp5 = aetheria_render::demo_12s_film_spec();
    sp5.fps = 24;
    sp5.timeline.truncate(1);
    sp5.timeline[0].t = [0.0, 1.0];
    sp5.timeline[0].base = "idle".into();
    sp5.timeline[0].upper = None;
    sp5.camera.truncate(1);
    sp5.camera[0].t = [0.0, 1.0];
    sp5.actors[0].control_rig_keys = vec![
        ControlRigKeyframe {
            t: 0.0,
            ease: Some("linear".into()),
            pose: ControlRigPose {
                leg_l: LegControl {
                    out: 0.0,
                    lift: 0.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
        ControlRigKeyframe {
            t: 1.0,
            ease: Some("linear".into()),
            pose: ControlRigPose {
                leg_l: LegControl {
                    out: 0.9,
                    lift: 0.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    let r5 = evaluate_rig_channel_qa(&RigScene::new(sp5, None).unwrap(), Some(24));
    assert_ne!(r5.status, "pass");
    assert!(
        r5.feet.planted_drift_max_m > 0.008,
        "expected drift > 8mm on idle, got {}",
        r5.feet.planted_drift_max_m
    );
    assert!(r5.issues.iter().any(|i| i.contains("ik_foot_drift")));

    // Defect 6: Ground penetration > 5mm (actor root sunk -4cm below y=0 floor plane)
    let mut sp6 = aetheria_render::demo_12s_film_spec();
    sp6.fps = 24;
    sp6.timeline.truncate(1);
    sp6.timeline[0].t = [0.0, 1.0];
    sp6.timeline[0].upper = None;
    sp6.camera.truncate(1);
    sp6.camera[0].t = [0.0, 1.0];
    sp6.actors[0].start_pos = [0.0, -0.04, 0.0];
    let r6 = evaluate_rig_channel_qa(&RigScene::new(sp6, None).unwrap(), Some(24));
    assert_eq!(r6.status, "fail");
    assert!(
        r6.feet.ground_pen_max_m > 0.005,
        "expected pen > 5mm, got {}",
        r6.feet.ground_pen_max_m
    );
    assert!(r6.issues.iter().any(|i| i.contains("ground_penetration")));

    // Defect 7: Peak angular velocity >= 720 deg/s (instant step/whip snap on armR.raise)
    let d7 = r#"{"version":1,"id":"d7_angvel","duration":2.0,"tracks":[{"ch":"armR.raise","keys":[[0,0.0],[0.98,0.0],[1.0,1.0,"step"],[2.0,1.0]]}]}"#;
    let r7 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d7), Some(24));
    assert_ne!(r7.status, "pass");
    assert!(
        r7.joints.iter().any(|j| j.peak_ang_vel_deg_s >= 720.0),
        "r7 joints: {:?}",
        r7.joints
    );
    assert!(r7.issues.iter().any(|i| i.contains("joint_ang_vel")));

    // Defect 8: Dead track (animated keys with variance ~= 0)
    let d8 = r#"{"version":1,"id":"d8_dead","duration":2.0,"tracks":[{"ch":"hipSway","keys":[[0,0.25],[1.0,0.25],[2.0,0.25]]}]}"#;
    let r8 = evaluate_rig_channel_qa(&build_scene_with_channel_json(d8), Some(24));
    assert_ne!(r8.status, "pass");
    assert!(r8
        .issues
        .iter()
        .any(|i| i.contains("dead_track") && i.contains("hipSway")));

    for r in [&r1, &r2, &r3, &r4, &r5, &r6, &r7, &r8] {
        assert!(serde_json::to_string(r).unwrap().len() <= 4096);
    }

    // Tier 2 custom bone channels also feed qaV2 saturation & channel metrics
    let t2_sat = r#"{"version":1,"id":"t2_sat","duration":2.0,"customChannels":[{"id":"wristRollR","bone":"HandR","axis":"roll","min":-20,"max":20}],"tracks":[{"ch":"wristRollR","osc":[{"amp":20.0,"hz":2.0}],"keys":[[0,15.0]]}]}"#;
    let r_t2 = evaluate_rig_channel_qa(&build_scene_with_channel_json(t2_sat), Some(24));
    assert_ne!(r_t2.status, "pass");
    assert!(
        r_t2.channels
            .iter()
            .any(|c| c.ch == "wristRollR" && c.sat_pct >= 25.0),
        "r_t2: {:?}",
        r_t2
    );
}

#[test]
fn k7_t3_double_spin_passes_without_false_positive_drift_or_seam_jump() {
    // Smooth 5s turn motion: 90 deg/s (0..2s), hold (2..3s), 360 deg/s double spin (3..5s)
    let double_spin = r#"{"version":1,"id":"t3_double_spin","duration":5.0,"loop":false,"tracks":[{"ch":"turnYawDeg","rate":{"from":0,"keys":[[0,90],[1.8,90],[2.0,0],[3.0,0],[3.2,360],[4.8,360],[5.0,0]]}}]}"#;
    let qa = evaluate_rig_channel_qa(&build_scene_with_channel_json(double_spin), Some(24));
    assert_eq!(
        qa.status, "pass",
        "t3_double_spin should pass cleanly without false positive: {:?}",
        qa.issues
    );
    assert!(
        qa.feet.planted_drift_max_m < 0.008,
        "drift too high: {}",
        qa.feet.planted_drift_max_m
    );
    assert!(
        qa.seam.jump_ratio <= 6.5,
        "seam jump too high: {}",
        qa.seam.jump_ratio
    );
}
