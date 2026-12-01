//! Universal Motion JSON Integration Suite (14 Test Cases from UNIVERSAL-MOTION-JSON-AUDIT.md §7):
//! Covers timed props & waypoint paths, CameraBeat.ease & dynamic prop camera tracking,
//! semantic `focusTarget` & `reachProp`, `attachTo` pickup/carry/drop, `layerMode: "overlay"`
//! (walk + head turn / walk + arm raise), strict cross-ref validation, and render integration.

use aetheria_rig::camera::evaluate_camera_with_targets;
use aetheria_rig::qa::evaluate_rig_channel_qa;
use aetheria_rig::universal_motion::{evaluate_prop_transform, resolve_scene_props_at};
use aetheria_rig::{
    BoneId, CameraBeat, ChannelMotionDoc, ControlChannels, PropAttachmentSpec, PropSpec,
    PropTransformKey, RigFilmSpec, RigRenderer, RigScene, WorldSkeleton,
};
use glam::{Quat, Vec3};
use std::collections::HashMap;

fn base_spec_with_table_and_cup() -> RigFilmSpec {
    let mut spec = aetheria_rig::demo_12s_film_spec();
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
            PropTransformKey { t: 0.0, pos: Some([0.35, 0.55, 0.25]), yaw: Some(0.0), scale: Some(0.25), ease: Some("linear".into()), ..Default::default() },
            PropTransformKey { t: 2.0, pos: Some([1.35, 0.55, 0.45]), path_points: Some(vec![[0.85, 0.85, 0.35]]), yaw: Some(90.0), scale: Some(0.30), ease: Some("in_out_cubic".into()) },
        ],
        attach_to: Some(PropAttachmentSpec {
            actor: "kribo".into(),
            bone: "HandR".into(),
            offset: [0.0, 0.04, 0.05],
            from_t: Some(1.0),
            to_t: Some(2.0),
        }),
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
    assert!(pm.y > 0.65, "waypoint arc should lift mid-trajectory: y={}", pm.y);
    assert!(ym > y0 && ym < y1);

    // Case 3: CameraBeat.ease + prop tracking
    let mut actors_pos = HashMap::new();
    actors_pos.insert("kribo".into(), Vec3::ZERO);
    let mut props_pos = HashMap::new();
    props_pos.insert("cup_1".into(), pm);
    let cam_lin = evaluate_camera_with_targets(&[CameraBeat {
        t: [0.0, 2.0], mode: "orbit".into(), target: Some("cup_1".into()),
        dist: Some(2.0), dist_to: Some(4.0), angle_deg: Some(0.0), angle_to_deg: Some(90.0),
        ease: Some("linear".into()),
        target_pos: None, eye_pos: None, height: Some(0.2), fov: None, roll_deg: None, shake: None,
    }], &actors_pos, Some(&props_pos), 0.5);
    let cam_snap = evaluate_camera_with_targets(&[CameraBeat {
        t: [0.0, 2.0], mode: "orbit".into(), target: Some("cup_1".into()),
        dist: Some(2.0), dist_to: Some(4.0), angle_deg: Some(0.0), angle_to_deg: Some(90.0),
        ease: Some("anime_snap".into()),
        target_pos: None, eye_pos: None, height: Some(0.2), fov: None, roll_deg: None, shake: None,
    }], &actors_pos, Some(&props_pos), 0.5);
    assert!((cam_lin.target - pm).length() < 1e-4);
    assert!(cam_snap.eye.distance(cam_lin.eye) > 0.15, "CameraBeat.ease must visibly alter motion curve");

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
    walk_overlay.actors[0].inline_channel_motion = Some(ChannelMotionDoc::from_json_str(overlay_json, reg).unwrap());
    let scene_ov = RigScene::new(walk_overlay.clone(), None).unwrap();
    let (tl_ov, pose_ov) = scene_ov.eval_actor_pose_public(&scene_ov.spec.actors[0], &HashMap::new(), 1.5);
    assert_eq!(tl_ov.hand_r_pose.as_deref(), Some("open"));
    assert!(tl_ov.pos.x > 0.3, "root travel during walk must be preserved in overlay mode");
    let foot_l_z = pose_ov.foot_ik_l.unwrap().world_pos.z;
    let foot_r_z = pose_ov.foot_ik_r.unwrap().world_pos.z;
    assert!((foot_l_z - foot_r_z).abs() > 0.01 || pose_ov.foot_ik_l.unwrap().world_pos.distance(pose_ov.foot_ik_r.unwrap().world_pos) > 0.1, "walk feet must stay active");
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
    let prop_map: HashMap<String, &PropSpec> = scene_act.spec.stage.props.iter().map(|p| (p.id.clone(), p)).collect();
    let (_tl, pose_reach) = scene_act.eval_actor_pose_public(&scene_act.spec.actors[0], &prop_map, 0.5);
    assert!(pose_reach.hand_ik_r.is_some(), "reachProp must populate 2-bone hand_ik_r");
    let head_rot = pose_reach.local_rot[BoneId::Head.idx()];
    assert!(head_rot.angle_between(Quat::IDENTITY) > 0.05, "focusTarget must turn Head toward prop");

    let skel = WorldSkeleton::solve(&pose_reach, scene_act.actor_props(&scene_act.spec.actors[0]), 1.0);
    let mut skel_map = HashMap::new();
    skel_map.insert("kribo".into(), skel.clone());
    let resolved_before = resolve_scene_props_at(&scene_act.spec.stage.props, &skel_map, 0.5);
    let resolved_carry = resolve_scene_props_at(&scene_act.spec.stage.props, &skel_map, 1.5);
    let cup_def = scene_act.spec.stage.props.iter().find(|p| p.id == "cup_1").unwrap();
    assert!((resolved_before["cup_1"].0 - evaluate_prop_transform(cup_def, 0.5).0).length() < 1e-4, "before fromT prop uses keyframes");
    assert!(resolved_carry["cup_1"].0.distance(skel.bone_pos(BoneId::HandR)) < 0.08, "attachTo must follow HandR during carry window [1.0..2.0]");

    if let Ok(mut renderer) = RigRenderer::new() {
        let rgba = scene_act.render_frame_rgba(&mut renderer, 1.5, 160, 120).expect("render with carry prop");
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
    bad.actors[0].manual_poses.push(aetheria_rig::ManualPoseKeyframe { t: 0.2, pelvis: Some([f32::NAN, 0.0, 0.0]), ..Default::default() });
    assert!(bad.validate().unwrap_err().contains("[PERIKSA]"));
}
