//! Prompt 25 M0 — Baseline Reproduction of Facts #3-#10 on HEAD `1828cae`.
//! Purely a new test file; zero changes to existing engine/rig code.

use aetheria_engine::session::agent_turn::plan::IntentDomain;
use aetheria_engine::studio::feature_selector::{
    select_motion_features, SceneActorIntent, SceneMotionIntent, ScenePropIntent,
};
use aetheria_engine::studio::motion_orchestrator::{orchestrate_motion, OrchestrateMotionRequest};
use aetheria_engine::studio::motion_registry::{discover_motion_engines, MotionCapabilityId};
use aetheria_engine::studio::visual_eval::{evaluate_preview_payload, CorrectionPolicy, EvalVerdict};
use aetheria_rig::motion_adapter::universal_motion_to_rig_film;
use aetheria_rig::{RenderProfile, RigFilmSpec, RigRenderer, RigScene};
use serde_json::json;

#[test]
fn m0_repro_fact_3_4_feature_selector_substring_false_positives_and_silent_misses() {
    let reg = discover_motion_engines();

    let make_intent = |summary: &str| SceneMotionIntent {
        summary: summary.to_string(),
        ..Default::default()
    };

    // 1. "A calm landscape with a small island" -> "land" triggers Run/Jump/Ballistic/RigidBody!
    let p_land = select_motion_features(&make_intent("A calm landscape with a small island"), &reg)
        .expect("select");
    assert!(p_land.selected_capabilities.contains(&MotionCapabilityId::Locomotion));
    assert!(p_land.selected_capabilities.contains(&MotionCapabilityId::BallisticTrajectory));
    assert!(p_land.selected_capabilities.contains(&MotionCapabilityId::RigidBodyPhysics));

    // 2. "Anak panik melihat kupu-kupu" -> "pan" triggers CameraTracking!
    let p_panik = select_motion_features(&make_intent("Anak panik melihat kupu-kupu"), &reg).expect("select");
    assert!(p_panik.selected_capabilities.contains(&MotionCapabilityId::CameraTracking));

    // 3. "Uap naik dari panci di atas meja" -> "pan" triggers CameraTracking!
    let p_panci = select_motion_features(&make_intent("Uap naik dari panci di atas meja"), &reg).expect("select");
    assert!(p_panci.selected_capabilities.contains(&MotionCapabilityId::CameraTracking));

    // 4. "Mobil melaju di jalan raya yang sepi" -> "jalan" triggers Locomotion!
    let p_jalan = select_motion_features(&make_intent("Mobil melaju di jalan raya yang sepi"), &reg).expect("select");
    assert!(p_jalan.selected_capabilities.contains(&MotionCapabilityId::Locomotion));

    // 5. "Prune old branches before autumn waterfall" -> "run" + "fall" trigger Locomotion + Ballistic + RigidBody!
    let p_prune = select_motion_features(&make_intent("Prune old branches before autumn waterfall"), &reg).expect("select");
    assert!(p_prune.selected_capabilities.contains(&MotionCapabilityId::Locomotion));
    assert!(p_prune.selected_capabilities.contains(&MotionCapabilityId::RigidBodyPhysics));

    // 6-8. Free verbs outside closed keyword list -> silently 0 capabilities selected!
    for silent_brief in [
        "Naga terbang melintasi langit",
        "Dua penari menari balet",
        "Air terjun mengalir deras",
    ] {
        let p = select_motion_features(&make_intent(silent_brief), &reg).expect("select");
        assert!(
            p.selected_capabilities.is_empty(),
            "Expected silent 0 caps for '{}', got {:?}",
            silent_brief,
            p.selected_capabilities
        );
    }
    println!("M0_REPRO_3_4: 5 false-positive substring triggers + 3 silent 0-capability misses reproduced.");
}

#[test]
fn m0_repro_fact_5_6_orchestrator_fabricates_and_physics_is_never_simulated() {
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "Budi dan Siti berjalan dan melempar bola fisika".to_string(),
            actors: vec![
                SceneActorIntent {
                    id: "budi".to_string(),
                    ..Default::default()
                },
                SceneActorIntent {
                    id: "siti".to_string(),
                    ..Default::default()
                },
            ],
            actions: vec!["walk".to_string()],
            props: vec![ScenePropIntent {
                id: "bola".to_string(),
                physics_body: true,
                ..Default::default()
            }],
            camera_goal: Some("track budi".to_string()),
            ..Default::default()
        },
        duration_sec: Some(4.0),
        fps: Some(24),
        sample_t: Some(1.0),
        override_doc: None,
    };

    let out = orchestrate_motion(req).expect("orchestrate");

    // Fact #5: fabricates preset="aria", hardcoded pos/yaw, camera [0,1.45,3.6] fov=38, single 0..duration action
    assert_eq!(out.doc.actors[0].preset.as_deref(), Some("aria"));
    assert_eq!(out.doc.actors[1].preset.as_deref(), Some("aria"));
    assert_eq!(out.doc.actors[0].transform.pos, Some([-0.5, 0.0, 0.0]));
    assert_eq!(out.doc.actors[1].transform.pos, Some([0.9, 0.0, 0.0]));
    assert_eq!(out.doc.cameras[0].fov, 38.0);
    assert_eq!(out.doc.cameras[0].transform.pos, Some([0.0, 1.45, 3.6]));
    assert_eq!(out.doc.timeline[0].t, [0.0, 4.0]);
    assert_eq!(out.doc.timeline[0].action.as_ref().unwrap().name, "walk");

    // Fact #6: RigidBodyPhysics was "selected" and extensions.physics populated,
    // yet converting to RigFilmSpec leaves physics=None and physics_bake=None!
    assert!(out.selection.selected_capabilities.contains(&MotionCapabilityId::RigidBodyPhysics));
    assert!(out.doc.extensions.as_ref().and_then(|e| e.physics.as_ref()).is_some());

    let film_spec = universal_motion_to_rig_film(&out.doc, 640, 360).expect("adapt");
    assert!(film_spec.physics.is_none(), "Fact #6: RigFilmSpec.physics is None!");
    assert!(film_spec.physics_bake.is_none(), "Fact #6: RigFilmSpec.physics_bake is None!");

    let scene = RigScene::new(film_spec, None).expect("RigScene");
    assert!(scene.spec.physics.is_none() && scene.spec.physics_bake.is_none(), "Fact #6: physics selected but NEVER simulated in RigScene!");
    println!("M0_REPRO_5_6: preset=aria, camera=[0,1.45,3.6]/38, single beat [0,4], physics_bake=None confirmed.");
}

#[test]
fn m0_repro_fact_8_unknown_prop_kind_silently_renders_identical_brown_crate() {
    let make_prop_scene = |kind: &str| {
        let spec: RigFilmSpec = serde_json::from_value(json!({
            "version": 1,
            "width": 128,
            "height": 128,
            "fps": 24,
            "stage": {
                "preset": "studio_putih",
                "props": [{ "id": "obj_1", "kind": kind, "pos": [0.0, 0.0, 0.0] }]
            },
            "actors": [{ "id": "a", "preset": "aria" }],
            "timeline": [{ "t": [0.0, 1.0], "actor": "a", "base": "idle" }],
            "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "a", "dist": 2.4 }]
        }))
        .expect("valid spec");
        RigScene::new(spec, None).expect("RigScene")
    };

    let mut sofa_scene = make_prop_scene("sofa");
    let mut roket_scene = make_prop_scene("roket");
    let mut renderer = RigRenderer::new().expect("RigRenderer GPU");
    renderer.set_render_profile(RenderProfile::NprV2);

    let img_sofa = sofa_scene.render_frame_rgba(&mut renderer, 0.0, 128, 128).expect("render sofa");
    let img_roket = roket_scene.render_frame_rgba(&mut renderer, 0.0, 128, 128).expect("render roket");
    assert_eq!(
        img_sofa, img_roket,
        "Fact #8: 'sofa' and 'roket' silently render pixel-identical fallback brown crate!"
    );
    println!("M0_REPRO_8: kind='sofa' and kind='roket' produced bit-exact identical 128x128 RGBA renders.");
}

#[test]
fn m0_repro_fact_10_visual_eval_passes_with_unmeasured_criteria_when_vision_available() {
    let raw = json!({
        "ok": true,
        "runtimeErrorsCount": 0,
        "savedFiles": ["frame_0.png", "frame_1.png"],
        "allFramesIdentical": false
    });
    let domains = vec![IntentDomain::Character, IntentDomain::Camera];
    let eval = evaluate_preview_payload(
        "turn_1",
        "node_1",
        1,
        &raw,
        &domains,
        &CorrectionPolicy::default(),
        true,
    );

    let unmeasured: Vec<&str> = eval
        .criteria
        .iter()
        .filter(|c| c.score.is_none() && c.passed.is_none())
        .map(|c| c.id.as_str())
        .collect();
    assert!(!unmeasured.is_empty(), "Expected unmeasured criteria");
    assert_eq!(
        eval.verdict,
        EvalVerdict::Pass,
        "Fact #10: verdict is Pass despite unmeasured criteria {:?}",
        unmeasured
    );
    println!(
        "M0_REPRO_10: verdict={:?}, overall={:.2}, unmeasured={:?}",
        eval.verdict, eval.overall, unmeasured
    );
}
