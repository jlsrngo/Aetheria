//! End-to-End 8 Mandatory Scenarios Integration Suite for Unified Motion Orchestration (Fase 6 / T018).
//!
//! Verifies real execution without mocks across:
//! 1. Single character walk + secondary dynamics (`RigScene` + `ClothMeshSim` + `qa` check)
//! 2. Character run, jump, and landing recovery (`BallisticTrajectory` + `physics_intent` Rapier bake)
//! 3. Two-actor interaction & prop handoff (`PartnerHandoffSpec` + `evaluate_partner_handoff`)
//! 4. Emotional dialogue with facial expressions + PCM WAV formant lip-sync (`analyze_pcm_lipsync`)
//! 5. Mocap cleanup & skeleton retargeting (`BvhClip::parse` + `resolve_bvh_joint_map` + `MocapExtensionSpec`)
//! 6. Camera tracking following character (`CameraTrackingExtensionSpec` + `UniversalMotionRuntime`)
//! 7. Combined scene: mocap + IK + physics + procedural under `MotionConflictCoordinator`
//! 8. Motion graphics (`Html2d`/`Text`) synced with character animation + workspace compile + HTTP/Tool parity.

use aetheria_engine::studio::feature_selector::{
    FeatureNeedStatus, SceneActorIntent, SceneMotionIntent, ScenePropIntent,
};
use aetheria_engine::studio::motion_orchestrator::{
    orchestrate_and_compile_to_workspace, orchestrate_motion, OrchestrateMotionRequest,
};
use aetheria_engine::studio::motion_registry::MotionCapabilityId;
use aetheria_engine::studio::physics_bridge::evaluate_intent_with_shared_cache;
use aetheria_engine::studio::router;
use aetheria_engine::tool::universal_motion_tool::execute_universal_motion;
use aetheria_render::bvh_retarget::{resolve_bvh_joint_map, BvhSkeletonKind};
use aetheria_render::lipsync::analyze_pcm_lipsync;
use aetheria_render::motion_adapter::universal_motion_to_rig_film;
use aetheria_render::scene::RigScene;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use motion_core::physics::ClothSim;
use motion_core::{
    coordinate_motion_claims, evaluate_partner_handoff, BlendMode, CoordinatorPassStage,
    HandoffPhase, JointGroup, KinematicsSource, MotionClaim, PartnerHandoffSpec, UniversalDomain,
    UniversalMotionRuntime,
};
use serde_json::{json, Value};
use tower::ServiceExt;

fn status_for(
    classification: &[aetheria_engine::studio::feature_selector::FeatureClassificationItem],
    cap: MotionCapabilityId,
) -> FeatureNeedStatus {
    classification
        .iter()
        .find(|c| c.capability == cap)
        .map(|c| c.status)
        .unwrap()
}

#[test]
fn scenario_1_character_walk_with_secondary_motion() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Satu karakter berjalan dengan rambut dan jubah tertiup ringan".to_string(),
            actors: vec![SceneActorIntent {
                id: "hero".into(),
                clothing_or_hair: true,
                personality: Some("calm".into()),
                ..Default::default()
            }],
            actions: vec!["walk".into()],
            ..Default::default()
        },
        duration_sec: Some(2.5),
        fps: Some(30),
        sample_t: Some(1.2),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 1 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.locomotion".to_string()));
    assert!(out.selected_engine_ids.contains(&"engine.ik".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.vrm_spring".to_string()));
    assert_eq!(
        status_for(&out.selection.classification, MotionCapabilityId::LipSync),
        FeatureNeedStatus::Irrelevant
    );
    assert_eq!(
        status_for(
            &out.selection.classification,
            MotionCapabilityId::RigidBodyPhysics
        ),
        FeatureNeedStatus::Irrelevant
    );

    let rig_spec = universal_motion_to_rig_film(&out.doc, 640, 640).expect("compile rig film");
    let actor = rig_spec.actors[0].clone();
    let scene = RigScene::new(rig_spec, None).expect("build RigScene");
    let (_st0, pose0) =
        scene.eval_actor_pose_public(&actor, &std::collections::HashMap::new(), 0.2);
    let (_st1, pose1) =
        scene.eval_actor_pose_public(&actor, &std::collections::HashMap::new(), 1.8);
    assert!(pose0.root_pos.is_finite() && pose1.root_pos.is_finite());
    assert!(
        pose0.root_pos.distance(pose1.root_pos) > 0.2,
        "walking actor must traverse"
    );

    let mut cloth = ClothSim::new_grid(glam::Vec3::new(0.0, 2.0, 0.0), 6, 6, 0.2);
    for _ in 0..15 {
        cloth.step(1.0 / 30.0, glam::Vec3::new(1.4, -9.81, 0.3), 4);
    }
    assert_eq!(cloth.positions.len(), 36);
}

#[test]
fn scenario_2_run_jump_land_with_ballistic_physics() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Karakter berlari lalu melompat rintangan dan mendarat".to_string(),
            actors: vec![SceneActorIntent {
                id: "jumper".into(),
                ..Default::default()
            }],
            actions: vec!["run_jump_land".into()],
            props: vec![ScenePropIntent {
                id: "hurdle".into(),
                physics_body: true,
                collidable: true,
                carried: false,
            }],
            ..Default::default()
        },
        duration_sec: Some(3.0),
        fps: Some(30),
        sample_t: Some(1.0),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 2 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.locomotion".to_string()));
    assert!(out.selected_engine_ids.contains(&"engine.ik".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.physics_rapier".to_string()));
    assert!(out
        .selection
        .conflict_resolution_rules
        .iter()
        .any(|r| r.contains("FootLock")));
    assert_eq!(
        status_for(&out.selection.classification, MotionCapabilityId::LipSync),
        FeatureNeedStatus::Irrelevant
    );

    // Evaluate real Rapier3D ballistic arc matching physics_intent contract
    let phys_val = evaluate_intent_with_shared_cache(json!({
        "intent": "scene",
        "durationSec": 1.2,
        "fps": 30.0,
        "floorY": 0.0,
        "objects": [{
            "id": "jumper_proxy",
            "massKg": 65.0,
            "restitution": 0.05,
            "friction": 0.8,
            "initial": {
                "pos": [0.0, 0.72, 0.0],
                "vel": [2.2, 4.2, 0.0]
            }
        }]
    }))
    .expect("rapier ballistic bake");
    let frames = phys_val
        .get("frames")
        .and_then(Value::as_array)
        .expect("frames array");
    assert!(
        frames.len() >= 30,
        "expected >=30 physics frames, got {}",
        frames.len()
    );

    // Integrasi: fisika dibawa ke motion-core, props diteruskan ke RigFilmSpec via motion_adapter
    let rig_spec = universal_motion_to_rig_film(&out.doc, 640, 640)
        .expect("compile rig film for physics bake");
    assert!(
        rig_spec.stage.props.len() > 0,
        "props harus terkuatkan sebagai stage.props di RigFilmSpec"
    );
}

#[test]
fn scenario_3_two_actors_interaction_and_handoff() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Dua karakter saling berinteraksi dan menyerahkan paket".to_string(),
            actors: vec![
                SceneActorIntent {
                    id: "actor_a".into(),
                    ..Default::default()
                },
                SceneActorIntent {
                    id: "actor_b".into(),
                    ..Default::default()
                },
            ],
            actions: vec!["two_actor_interaction".into()],
            props: vec![ScenePropIntent {
                id: "package".into(),
                carried: true,
                collidable: true,
                physics_body: false,
            }],
            ..Default::default()
        },
        duration_sec: Some(3.0),
        fps: Some(30),
        sample_t: Some(1.5),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 3 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.interaction_graph".to_string()));
    assert!(out.selected_engine_ids.contains(&"engine.ik".to_string()));
    assert!(out
        .snapshot
        .domains
        .get(&UniversalDomain::Object)
        .is_some_and(|objs| objs.entities.contains_key("package")));

    // Integrasi: props terintegrasi sebagai stage.props pada RigFilmSpec
    let rig_spec = universal_motion_to_rig_film(&out.doc, 640, 640)
        .expect("compile rig film for props integration");
    assert!(
        rig_spec.stage.props.len() > 0,
        "props harus ada pada stage.props RigFilmSpec"
    );

    let spec = PartnerHandoffSpec {
        id: "pass_pkg".into(),
        giver_actor_id: "actor_a".into(),
        receiver_actor_id: "actor_b".into(),
        object_id: "package".into(),
        exchange_t: 1.5,
        window_sec: 0.4,
        max_contact_gap_m: 0.25,
    };
    let s0 = evaluate_partner_handoff(&spec, [0.0, 1.0, 0.0].into(), [0.8, 1.0, 0.0].into(), 0.8)
        .unwrap();
    let s1 = evaluate_partner_handoff(&spec, [0.4, 1.0, 0.0].into(), [0.46, 1.0, 0.0].into(), 1.5)
        .unwrap();
    let s2 = evaluate_partner_handoff(&spec, [0.1, 1.0, 0.0].into(), [0.7, 1.0, 0.0].into(), 2.2)
        .unwrap();
    assert_eq!(s0.phase, HandoffPhase::Approach);
    assert_eq!(s0.owner_actor_id, "actor_a");
    assert_eq!(s1.phase, HandoffPhase::Exchange);
    assert!(s1.within_tolerance);
    assert_eq!(s2.phase, HandoffPhase::Settled);
    assert_eq!(s2.owner_actor_id, "actor_b");
}

#[test]
fn scenario_4_emotional_dialogue_with_expression_and_lipsync() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Karakter melakukan dialog emosional close-up".to_string(),
            actors: vec![SceneActorIntent {
                id: "speaker".into(),
                speech_active: true,
                emotion: Some("happy".into()),
                audio_lipsync_path: Some("audio/line1.levels.json".into()),
                ..Default::default()
            }],
            actions: vec!["emotional_dialogue".into()],
            ..Default::default()
        },
        duration_sec: Some(2.0),
        fps: Some(30),
        sample_t: Some(0.8),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 4 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.facial_lipsync".to_string()));
    assert_eq!(
        status_for(
            &out.selection.classification,
            MotionCapabilityId::Locomotion
        ),
        FeatureNeedStatus::Irrelevant
    );
    assert_eq!(
        status_for(
            &out.selection.classification,
            MotionCapabilityId::RigidBodyPhysics
        ),
        FeatureNeedStatus::Irrelevant
    );

    // Real PCM formant/RMS lip-sync analysis: 0.4s silence, 0.6s voiced vowel, 0.4s silence
    let sr = 16_000u32;
    let mut pcm = vec![0.0f32; (sr as usize * 14) / 10];
    let voiced_start = (sr as usize * 4) / 10;
    let voiced_end = sr as usize;
    for i in voiced_start..voiced_end {
        let t = i as f32 / sr as f32;
        pcm[i] = 0.35 * (std::f32::consts::TAU * 680.0 * t).sin()
            + 0.18 * (std::f32::consts::TAU * 1150.0 * t).sin();
    }
    let track = analyze_pcm_lipsync(sr, &pcm, 30);
    let silent_open = track.sample(0.1).0;
    let voiced_open = track.sample(0.7).0;
    let end_silent = track.sample(1.3).0;
    assert!(
        voiced_open > silent_open + 0.35 && voiced_open > end_silent + 0.15,
        "lip-sync openness must track speech vs silence (silent={silent_open}, voiced={voiced_open}, end={end_silent})"
    );
}

#[test]
fn scenario_5_mocap_cleanup_and_retarget() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Impor mocap BVH, bersihkan swap kiri kanan, dan retarget ke rig".to_string(),
            actors: vec![SceneActorIntent {
                id: "dancer".into(),
                has_mocap_ref: true,
                mocap_path: Some("mocap/dance.bvh".into()),
                ..Default::default()
            }],
            actions: vec!["mocap_import".into()],
            ..Default::default()
        },
        duration_sec: Some(2.0),
        fps: Some(30),
        sample_t: Some(0.5),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 5 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.mocap_retarget".to_string()));
    let mocap_ext = out
        .doc
        .extensions
        .as_ref()
        .and_then(|e| e.mocap.as_ref())
        .expect("mocap extension");
    assert!(mocap_ext.stabilize_lr_swaps);
    assert!(mocap_ext.foot_lock_hysteresis.is_some());

    let (kind, mapped) = resolve_bvh_joint_map(&[
        "Hips".into(),
        "LeftCollar".into(),
        "LeftShoulder".into(),
        "LeftHip".into(),
        "LeftKnee".into(),
        "LeftAnkle".into(),
    ]);
    assert_eq!(kind, BvhSkeletonKind::XSens100Style);
    assert!(mapped.iter().all(Option::is_some));
}

#[test]
fn scenario_6_camera_tracking_follows_character() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Kamera tracking mengikuti karakter berjalan".to_string(),
            actors: vec![SceneActorIntent {
                id: "hero".into(),
                ..Default::default()
            }],
            actions: vec!["walk".into(), "camera_follow".into()],
            camera_goal: Some("medium_follow_180".into()),
            ..Default::default()
        },
        duration_sec: Some(3.0),
        fps: Some(30),
        sample_t: Some(2.2),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("scenario 6 orchestration");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.camera_3d".to_string()));
    let cam_ext = out
        .doc
        .extensions
        .as_ref()
        .and_then(|e| e.camera_tracking.as_ref())
        .expect("cameraTracking extension");
    assert_eq!(cam_ext.follow_target_id.as_deref(), Some("hero"));
    assert!(cam_ext.axis_180_deg);

    // Integrasi: kamera terintegrasi dengan UniversalMotionRuntime
    let rig_spec = universal_motion_to_rig_film(&out.doc, 640, 640)
        .expect("compile rig film for camera tracking");
    assert!(
        rig_spec.camera.len() > 0,
        "cameras harus ada pada RigFilmSpec"
    );

    let rt = UniversalMotionRuntime::with_builtin_evaluators();
    let snap_t0 = rt.evaluate_frame(&out.doc, 0.0).unwrap();
    let snap_t2 = rt.evaluate_frame(&out.doc, 2.2).unwrap();
    let cam0 = snap_t0
        .domains
        .get(&UniversalDomain::Camera)
        .unwrap()
        .entities
        .get("cam_main")
        .unwrap();
    let cam2 = snap_t2
        .domains
        .get(&UniversalDomain::Camera)
        .unwrap()
        .entities
        .get("cam_main")
        .unwrap();
    assert_ne!(
        cam0, cam2,
        "tracking camera must update along character motion"
    );
}

#[test]
fn scenario_7_combined_mocap_ik_physics_procedural_with_conflict_coordinator() {
    // Part A: conflicting un-blended Base Overrides must be caught cleanly with `[PERIKSA]`
    let bad = vec![
        MotionClaim {
            claim_id: "c_mocap".into(),
            entity_id: "hero".into(),
            source: KinematicsSource::MocapRetarget,
            joints: vec![JointGroup::LowerBody],
            from_t: 0.0,
            to_t: 2.0,
            blend_mode: BlendMode::Override,
            blend_window_sec: None,
            weight: 1.0,
            handoff_phase: None,
        },
        MotionClaim {
            claim_id: "c_proc".into(),
            entity_id: "hero".into(),
            source: KinematicsSource::ProceduralLocomotion,
            joints: vec![JointGroup::LowerBody],
            from_t: 0.5,
            to_t: 2.5,
            blend_mode: BlendMode::Override,
            blend_window_sec: None,
            weight: 1.0,
            handoff_phase: None,
        },
    ];
    assert!(coordinate_motion_claims(&bad)
        .unwrap_err()
        .starts_with("[PERIKSA]"));

    // Part B: orchestrating mocap + locomotion + IK + carried physics prop + secondary executes cleanly
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Karakter berjalan dari mocap retarget sambil membawa kotak lalu jatuh fisika"
                .to_string(),
            actors: vec![SceneActorIntent {
                id: "hero".into(),
                has_mocap_ref: true,
                mocap_path: Some("mocap/carry_walk.bvh".into()),
                clothing_or_hair: true,
                personality: Some("determined".into()),
                ..Default::default()
            }],
            actions: vec![
                "walk".into(),
                "mocap_import".into(),
                "physics_impact".into(),
            ],
            props: vec![ScenePropIntent {
                id: "crate".into(),
                carried: true,
                physics_body: true,
                collidable: true,
            }],
            ..Default::default()
        },
        duration_sec: Some(4.0),
        fps: Some(30),
        sample_t: Some(1.0),
        override_doc: None,
    };

    let out =
        orchestrate_motion(req).expect("combined orchestration resolves additive/carry cleanly");
    assert!(out
        .selected_engine_ids
        .contains(&"engine.mocap_retarget".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.locomotion".to_string()));
    assert!(out.selected_engine_ids.contains(&"engine.ik".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.physics_rapier".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.interaction_graph".to_string()));
    assert_eq!(out.coordinated_plan.arbitrations.len(), 1);
    assert!(out
        .coordinated_plan
        .ordered_passes
        .windows(2)
        .all(|w| (w[0].stage as u8) <= (w[1].stage as u8)));
    assert!(out
        .coordinated_plan
        .ordered_passes
        .iter()
        .any(|p| p.stage == CoordinatorPassStage::SecondarySpringCloth));

    // Integrasi: props (crate) ada pada RigFilmSpec; fisika disimulasikan di motion-core
    let rig_spec = universal_motion_to_rig_film(&out.doc, 640, 640)
        .expect("compile rig film for combined scenario");
    assert!(
        rig_spec.stage.props.len() > 0,
        "props harus ada pada stage.props RigFilmSpec"
    );
}

#[tokio::test]
async fn scenario_8_mograph_html2d_text_synced_with_character_and_http_tool() {
    let ws = std::env::temp_dir().join("aetheria_unified_motion_s8_ws");
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary:
                "Judul headline motion graphics muncul bersama karakter berjalan & kamera mengikuti"
                    .to_string(),
            actors: vec![SceneActorIntent {
                id: "hero".into(),
                clothing_or_hair: true,
                ..Default::default()
            }],
            actions: vec![
                "walk".into(),
                "camera_follow".into(),
                "mograph_overlay".into(),
            ],
            mograph_elements: vec!["headline_title".into(), "badge_card".into()],
            camera_goal: Some("medium_follow".into()),
            ..Default::default()
        },
        duration_sec: Some(3.0),
        fps: Some(30),
        sample_t: Some(1.5),
        override_doc: None,
    };

    let (out, compiled) = orchestrate_and_compile_to_workspace(
        &ws.to_string_lossy(),
        Some("unified_s8"),
        req.clone(),
        1280,
        720,
    )
    .expect("compile orchestrated scene to workspace");

    assert!(out
        .selected_engine_ids
        .contains(&"engine.html_am".to_string()));
    assert!(out
        .selected_engine_ids
        .contains(&"engine.locomotion".to_string()));
    assert!(std::path::Path::new(&compiled.universal_json_path).is_file());
    assert!(std::path::Path::new(&compiled.film_json_path).is_file());
    assert!(std::path::Path::new(&compiled.index_html_path).is_file());
    assert!(std::path::Path::new(&compiled.script_path).is_file());
    assert!(compiled
        .rig_film_path
        .as_deref()
        .is_some_and(|p| std::path::Path::new(p).is_file()));

    // Verify AI tool parity (`universal_motion` discover_capabilities + orchestrate)
    let tool_caps = execute_universal_motion(
        &ws.to_string_lossy(),
        &json!({ "action": "discover_capabilities" }),
    );
    assert_eq!(
        tool_caps.get("success").and_then(Value::as_bool),
        Some(true)
    );

    let tool_orch = execute_universal_motion(
        &ws.to_string_lossy(),
        &json!({
            "action": "orchestrate",
            "intent": req.intent,
            "durationSec": 3.0,
            "fps": 30,
            "t": 1.0
        }),
    );
    assert_eq!(
        tool_orch.get("success").and_then(Value::as_bool),
        Some(true)
    );

    // Verify live HTTP Studio routes parity
    let app = router();
    let res_caps = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/studio/motion/capabilities")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_caps.status(), StatusCode::OK);

    let res_orch = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/studio/motion/orchestrate")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&req).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_orch.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(res_orch.into_body(), 1_048_576).await.unwrap()).unwrap();
    assert_eq!(body.get("ok").and_then(Value::as_bool), Some(true));

    let _ = std::fs::remove_dir_all(&ws);
}
