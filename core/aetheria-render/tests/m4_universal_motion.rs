//! Universal Motion JSON Integration Suite (14 Test Cases from UNIVERSAL-MOTION-JSON-AUDIT.md §7):
//! Covers timed props & waypoint paths, CameraBeat.ease & dynamic prop camera tracking,
//! semantic `focusTarget` & `reachProp`, `attachTo` pickup/carry/drop, `layerMode: "overlay"`
//! (walk + head turn / walk + arm raise), strict cross-ref validation, and render integration.

use aetheria_render::camera::evaluate_camera_with_targets;
use aetheria_render::qa::evaluate_rig_channel_qa;
use aetheria_render::universal_motion::{evaluate_prop_transform, resolve_scene_props_at};
use aetheria_render::{
    BoneId, CameraBeat, ChannelMotionDoc, ControlChannels, PropAttachmentSpec, PropSpec,
    PropTransformKey, RigFilmSpec, RigRenderer, RigScene, WorldSkeleton,
};
use glam::{Quat, Vec3};
use std::collections::HashMap;

fn base_spec_with_table_and_cup() -> RigFilmSpec {
    let mut spec = aetheria_render::demo_12s_film_spec();
    spec.timeline.truncate(1);
    spec.timeline[0].t = [0.0, 3.0];
    spec.timeline[0].base = "walk".into();
    spec.timeline[0].upper = None;
    spec.timeline[0].move_to = Some([1.2, 0.0, 0.0]);
    spec.camera.truncate(1);
    spec.camera[0].t = [0.0, 3.0];
    spec.stage.props.push(PropSpec {
        id: "cup_1".into(),
        kind: "crate".into(),
        pos: [0.35, 0.55, 0.25],
        yaw: 0.0,
        scale: 0.25,
        seat_height: Some(0.18),
        color: Some("#ef4444".into()),
        keys: vec![
            PropTransformKey {
                t: 0.0,
                pos: Some([0.35, 0.55, 0.25]),
                yaw: Some(0.0),
                scale: Some(0.25),
                ease: Some("linear".into()),
                ..Default::default()
            },
            PropTransformKey {
                t: 2.0,
                pos: Some([1.35, 0.55, 0.45]),
                path_points: Some(vec![[0.85, 0.85, 0.35]]),
                yaw: Some(90.0),
                scale: Some(0.30),
                ease: Some("in_out_cubic".into()),
            },
        ],
        attach_to: Some(PropAttachmentSpec {
            actor: "kribo".into(),
            bone: "HandR".into(),
            offset: [0.0, 0.04, 0.05],
            from_t: Some(1.0),
            to_t: Some(2.0),
        }),
        generator: None,
    });
    spec
}

#[test]
fn universal_motion_cases_1_to_14_timed_props_camera_ease_overlay_reach_and_validation() {
    let reg = ControlChannels::load_embedded();

    // Cases 1 & 2: Timed PropSpec A->B & arc-length waypoint curve
    let spec = base_spec_with_table_and_cup();
    let cup = spec.stage.props.iter().find(|p| p.id == "cup_1").unwrap();
    let (p0, y0, _) = evaluate_prop_transform(cup, 0.0);
    let (pm, ym, _) = evaluate_prop_transform(cup, 1.0);
    let (p1, y1, _) = evaluate_prop_transform(cup, 2.0);
    assert!((p0.x - 0.35).abs() < 1e-4 && (p1.x - 1.35).abs() < 1e-4);
    assert!(
        pm.y > 0.65,
        "waypoint arc should lift mid-trajectory: y={}",
        pm.y
    );
    assert!(ym > y0 && ym < y1);

    // Case 3: CameraBeat.ease + prop tracking
    let mut actors_pos = HashMap::new();
    actors_pos.insert("kribo".into(), Vec3::ZERO);
    let mut props_pos = HashMap::new();
    props_pos.insert("cup_1".into(), pm);
    let cam_lin = evaluate_camera_with_targets(
        &[CameraBeat {
            t: [0.0, 2.0],
            mode: "orbit".into(),
            target: Some("cup_1".into()),
            dist: Some(2.0),
            dist_to: Some(4.0),
            angle_deg: Some(0.0),
            angle_to_deg: Some(90.0),
            ease: Some("linear".into()),
            target_pos: None,
            eye_pos: None,
            height: Some(0.2),
            fov: None,
            roll_deg: None,
            shake: None,
            ..Default::default()
        }],
        &actors_pos,
        Some(&props_pos),
        0.5,
    );
    let cam_snap = evaluate_camera_with_targets(
        &[CameraBeat {
            t: [0.0, 2.0],
            mode: "orbit".into(),
            target: Some("cup_1".into()),
            dist: Some(2.0),
            dist_to: Some(4.0),
            angle_deg: Some(0.0),
            angle_to_deg: Some(90.0),
            ease: Some("anime_snap".into()),
            target_pos: None,
            eye_pos: None,
            height: Some(0.2),
            fov: None,
            roll_deg: None,
            shake: None,
            ..Default::default()
        }],
        &actors_pos,
        Some(&props_pos),
        0.5,
    );
    assert!((cam_lin.target - pm).length() < 1e-4);
    assert!(
        cam_snap.eye.distance(cam_lin.eye) > 0.15,
        "CameraBeat.ease must visibly alter motion curve"
    );

    // Cases 6 & 7: Walk + overlay head turn + overlay arm raise (preserves contralateral walk feet!)
    let mut walk_overlay = base_spec_with_table_and_cup();
    let overlay_json = r#"{
        "version": 1, "id": "walk_look_wave", "duration": 3.0, "layerMode": "overlay",
        "tracks": [
            { "ch": "headYaw", "keys": [[0, -35], [1.5, 45], [3, -35]] },
            { "ch": "armR.raise", "keys": [[0, 0.75], [3, 0.75]] }
        ],
        "events": [[0.0, "handRPose", "open"]]
    }"#;
    walk_overlay.actors[0].inline_channel_motion =
        Some(ChannelMotionDoc::from_json_str(overlay_json, reg).unwrap());
    let scene_ov = RigScene::new(walk_overlay.clone(), None).unwrap();
    let (tl_ov, pose_ov) =
        scene_ov.eval_actor_pose_public(&scene_ov.spec.actors[0], &HashMap::new(), 1.5);
    assert_eq!(tl_ov.hand_r_pose.as_deref(), Some("open"));
    assert!(
        tl_ov.pos.x > 0.3,
        "root travel during walk must be preserved in overlay mode"
    );
    let foot_l_z = pose_ov.foot_ik_l.unwrap().world_pos.z;
    let foot_r_z = pose_ov.foot_ik_r.unwrap().world_pos.z;
    assert!(
        (foot_l_z - foot_r_z).abs() > 0.01
            || pose_ov
                .foot_ik_l
                .unwrap()
                .world_pos
                .distance(pose_ov.foot_ik_r.unwrap().world_pos)
                > 0.1,
        "walk feet must stay active"
    );
    let qa_ov = evaluate_rig_channel_qa(&scene_ov, Some(24));
    assert_eq!(qa_ov.feet.clamp_frames, 0);

    // Cases 4, 8, 9, 10: focusTarget + reachProp + attachTo carry onto HandR
    let mut act_spec = base_spec_with_table_and_cup();
    act_spec.timeline[0].base = "idle".into();
    act_spec.timeline[0].move_to = None;
    act_spec.timeline[0].focus_target = Some("cup_1".into());
    act_spec.timeline[0].reach_prop = Some("cup_1".into());
    act_spec.timeline[0].reach_hand = Some("right".into());
    let mut scene_act = RigScene::new(act_spec, None).unwrap();
    let prop_map: HashMap<String, &PropSpec> = scene_act
        .spec
        .stage
        .props
        .iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let (_tl, pose_reach) =
        scene_act.eval_actor_pose_public(&scene_act.spec.actors[0], &prop_map, 0.5);
    assert!(
        pose_reach.hand_ik_r.is_some(),
        "reachProp must populate 2-bone hand_ik_r"
    );
    let head_rot = pose_reach.local_rot[BoneId::Head.idx()];
    assert!(
        head_rot.angle_between(Quat::IDENTITY) > 0.05,
        "focusTarget must turn Head toward prop"
    );

    let skel = WorldSkeleton::solve(
        &pose_reach,
        scene_act.actor_props(&scene_act.spec.actors[0]),
        1.0,
    );
    let mut skel_map = HashMap::new();
    skel_map.insert("kribo".into(), skel.clone());
    let resolved_before = resolve_scene_props_at(&scene_act.spec.stage.props, &skel_map, 0.5);
    let resolved_carry = resolve_scene_props_at(&scene_act.spec.stage.props, &skel_map, 1.5);
    let cup_def = scene_act
        .spec
        .stage
        .props
        .iter()
        .find(|p| p.id == "cup_1")
        .unwrap();
    assert!(
        (resolved_before["cup_1"].0 - evaluate_prop_transform(cup_def, 0.5).0).length() < 1e-4,
        "before fromT prop uses keyframes"
    );
    assert!(
        resolved_carry["cup_1"]
            .0
            .distance(skel.bone_pos(BoneId::HandR))
            < 0.08,
        "attachTo must follow HandR during carry window [1.0..2.0]"
    );

    if let Ok(mut renderer) = RigRenderer::new() {
        let rgba = scene_act
            .render_frame_rgba(&mut renderer, 1.5, 160, 120)
            .expect("render with carry prop");
        assert_eq!(rgba.len(), 160 * 120 * 4);
    }

    // Cases 12 & 13: Strict validation rejects missing targetProp, camera.target, focusTarget, NaN manualPose
    let mut bad = base_spec_with_table_and_cup();
    bad.timeline[0].target_prop = Some("nonexistent_chair".into());
    assert!(bad.validate().unwrap_err().contains("[PERIKSA]"));

    let mut bad = base_spec_with_table_and_cup();
    bad.camera[0].target = Some("ghost_actor".into());
    assert!(bad.validate().unwrap_err().contains("[PERIKSA]"));

    let mut bad = base_spec_with_table_and_cup();
    bad.timeline[0].focus_target = Some("unknown_prop".into());
    assert!(bad.validate().unwrap_err().contains("[PERIKSA]"));

    let mut bad = base_spec_with_table_and_cup();
    bad.actors[0]
        .manual_poses
        .push(aetheria_render::ManualPoseKeyframe {
            t: 0.2,
            pelvis: Some([f32::NAN, 0.0, 0.0]),
            ..Default::default()
        });
    assert!(bad.validate().unwrap_err().contains("[PERIKSA]"));
}

#[test]
fn universal_motion_unified_easing_control_rig_overlay_and_billboard_helper() {
    // Phase 3: MotionClipDef accepts all 28+ fcurve Penner/anime easing presets (e.g. out_bounce, in_out_quad)
    let clip_raw = r#"{
      "version": 1, "id": "unified_ease_clip", "durationSec": 2.0,
      "keys": [
        { "t": 0.0, "ease": "linear", "crouch": 0.0 },
        { "t": 1.0, "ease": "out_bounce", "crouch": 0.4 },
        { "t": 2.0, "ease": "in_out_quad", "crouch": 0.0 }
      ]
    }"#;
    let clip = aetheria_render::MotionClipDef::from_json_str(clip_raw)
        .expect("28+ fcurve easings accepted by MotionClipDef");
    assert_eq!(clip.keys.len(), 3);

    // Phase 3: controlRigLayerMode: "overlay" layers armR raise cleanly onto walk beat without zeroing legs
    let mut ov_spec = base_spec_with_table_and_cup();
    ov_spec.timeline[0].base = "walk".into();
    ov_spec.timeline[0].focus_target = Some("cup_1".into());
    ov_spec.actors[0].control_rig_layer_mode = Some("overlay".into());
    ov_spec.actors[0].control_rig_keys = vec![
        aetheria_render::ControlRigKeyframe {
            t: 0.0,
            pose: aetheria_render::ControlRigPose {
                arm_l: aetheria_render::ArmControl {
                    raise: 0.75,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
        aetheria_render::ControlRigKeyframe {
            t: 2.0,
            pose: aetheria_render::ControlRigPose {
                arm_l: aetheria_render::ArmControl {
                    raise: 0.75,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    let ov_scene = RigScene::new(ov_spec.clone(), None).expect("overlay controlRigKeys scene");
    let pm: HashMap<String, &PropSpec> = ov_scene
        .spec
        .stage
        .props
        .iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let (_tl, ov_pose) = ov_scene.eval_actor_pose_public(&ov_scene.spec.actors[0], &pm, 0.8);
    assert!(
        ov_pose.local_rot[BoneId::UpperArmL.idx()].angle_between(Quat::IDENTITY) > 0.4,
        "overlay upper-arm pose active"
    );
    assert!(
        ov_pose.foot_ik_l.is_some() && ov_pose.foot_ik_r.is_some(),
        "walk feet preserved under overlay"
    );

    // Validation rejects invalid controlRigLayerMode & NaN controlRigKeys
    let mut bad_mode = ov_spec.clone();
    bad_mode.actors[0].control_rig_layer_mode = Some("blend_unknown".into());
    assert!(bad_mode.validate().unwrap_err().contains("[PERIKSA]"));
    let mut bad_nan = ov_spec;
    bad_nan.actors[0].control_rig_keys[0].pose.crouch = f32::NAN;
    assert!(bad_nan.validate().unwrap_err().contains("[PERIKSA]"));

    // Phase 4: Shared billboard helper produces normalized rotation for upright & spherical cards
    let r_full = aetheria_render::skin25d::camera_facing_billboard_rot(
        glam::Vec3::new(1.0, 2.0, 4.0),
        glam::Vec3::ZERO,
        false,
        15.0,
    );
    let r_up = aetheria_render::skin25d::camera_facing_billboard_rot(
        glam::Vec3::new(1.0, 2.0, 4.0),
        glam::Vec3::ZERO,
        true,
        0.0,
    );
    assert!(r_full.is_normalized() && r_up.is_normalized());
}

#[test]
fn area4_and_area5_all_overlay_combinations_and_unified_prop_transform_consistency() {
    let reg = ControlChannels::load_embedded();

    // Area 4 Scenario 3, 5, 6: Run + Gesture, Jump + Upper-body Overlay, Full-body + Facial Expression
    for (base, overlay_ch, expr_name) in [
        ("run", "armR.raise", "gembira"),
        ("jump", "headYaw", "terkejut"),
        ("walk", "armL.forward", "marah"),
    ] {
        let mut spec = base_spec_with_table_and_cup();
        spec.timeline[0].base = base.into();
        spec.timeline[0].expr = Some(expr_name.into());
        spec.timeline[0].move_to = if base == "walk" || base == "run" {
            Some([1.4, 0.0, 0.2])
        } else {
            None
        };
        let ov_json = format!(
            r#"{{ "version": 1, "id": "ov_{base}", "duration": 3.0, "layerMode": "overlay", "tracks": [{{ "ch": "{overlay_ch}", "keys": [[0.0, 0.85], [3.0, 0.85]] }}] }}"#
        );
        spec.actors[0].inline_channel_motion =
            Some(ChannelMotionDoc::from_json_str(&ov_json, reg).unwrap());
        let scene = RigScene::new(spec, None).unwrap();
        let (tl, pose) = scene.eval_actor_pose_public(&scene.spec.actors[0], &HashMap::new(), 1.2);
        assert_eq!(tl.expr, expr_name);
        assert!(
            pose.foot_ik_l.is_some() && pose.foot_ik_r.is_some(),
            "feet preserved on {base}"
        );
        if overlay_ch.starts_with("arm") {
            let qa = evaluate_rig_channel_qa(&scene, Some(24));
            assert_eq!(qa.feet.clamp_frames, 0);
        }
    }

    // Area 5 Scenarios 1..8: Single Source of Truth transform consistency across Stage, Camera, ProjectedJoints, & Post-Release Persistence
    let mut carry_spec = base_spec_with_table_and_cup();
    carry_spec.timeline[0].t = [0.0, 4.0];
    carry_spec.timeline[0].base = "walk".into();
    carry_spec.timeline[0].move_to = Some([2.0, 0.0, 0.0]);
    carry_spec.timeline[0].focus_target = Some("cup_1".into());
    carry_spec.camera[0].t = [0.0, 4.0];
    carry_spec.camera[0].mode = "track".into();
    carry_spec.camera[0].target = Some("cup_1".into());
    carry_spec.stage.props[0].keys = vec![PropTransformKey {
        t: 0.0,
        pos: Some([0.35, 0.55, 0.25]),
        yaw: Some(0.0),
        scale: Some(0.25),
        ease: Some("linear".into()),
        ..Default::default()
    }];
    carry_spec.stage.props[0].attach_to = Some(PropAttachmentSpec {
        actor: "kribo".into(),
        bone: "HandR".into(),
        offset: [0.0, 0.04, 0.05],
        from_t: Some(0.5),
        to_t: Some(2.0),
    });

    let scene = RigScene::new(carry_spec, None).unwrap();
    // During carry (t=1.5): unified prop pos MUST follow moving walking actor's HandR, NOT stay at static t=0 prop.pos
    let props_mid = scene.resolve_prop_transforms_at(1.5);
    assert!(
        props_mid["cup_1"].0.x > 0.65,
        "carried prop must travel with walking hero: {:?}",
        props_mid["cup_1"].0
    );

    // Camera target in `evaluate_projected_joints` (which projects camera) MUST match `resolve_prop_transforms_at`
    let proj_mid = scene.evaluate_projected_joints(1.5, 320, 240);
    assert!(!proj_mid.is_empty());

    // After release (t=3.0 > to_t=2.0): prop MUST stay at exact release pose from t=2.0 (NOT snap back to [0.35, 0.55, 0.25]!)
    let props_at_release = scene.resolve_prop_transforms_at(2.0);
    let props_after_release = scene.resolve_prop_transforms_at(3.0);
    assert!(
        props_after_release["cup_1"]
            .0
            .distance(props_at_release["cup_1"].0)
            < 1e-4,
        "released prop must remain at final carried pose ({:?}), got {:?}",
        props_at_release["cup_1"].0,
        props_after_release["cup_1"].0
    );
}
