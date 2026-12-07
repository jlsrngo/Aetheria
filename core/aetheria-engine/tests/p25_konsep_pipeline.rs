//! Prompt 25 M1–M4 Verification Suite (Gates U2–U9).

use aetheria_engine::session::agent_turn::plan::IntentDomain;
use aetheria_engine::studio::feature_selector::SceneMotionIntent;
use aetheria_engine::studio::motion_orchestrator::{orchestrate_motion, OrchestrateMotionRequest};
use aetheria_engine::studio::scene_plan::{
    extract_scene_plan_from_doc, ScenePlanActor, ScenePlanBeat, ScenePlanCamera, ScenePlanProp,
    ScenePlanSpec,
};
use aetheria_engine::studio::visual_eval::{
    evaluate_preview_payload, CorrectionPolicy, EvalVerdict,
};
use aetheria_engine::tool::rig_studio::execute_rig_studio;
use aetheria_render::intent_feedback::{apply_rfc6902_patch, Rfc6902Op};
use aetheria_render::motion_adapter::universal_motion_to_rig_film;
use aetheria_render::oklab::srgb_u8_to_oklab;
use aetheria_render::world_catalog::PropCatalog;
use aetheria_render::{RigFilmSpec, RigRenderer, RigScene};
use serde_json::json;

#[test]
fn u3_20_scene_plans_lossless_roundtrip_and_zero_hardcoded_orchestrator_defaults() {
    // 1. Check zero hardcoded "aria" / "[0.0, 1.45, 3.6]" / "38.0" in non-test motion_orchestrator.rs
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/studio/motion_orchestrator.rs"
    ))
    .expect("read motion_orchestrator.rs");
    let non_test = src.split("#[cfg(test)]").next().unwrap_or(&src);
    assert!(
        !non_test.contains("\"aria\""),
        "U3 violation: hardcoded aria in orchestrator"
    );
    assert!(
        !non_test.contains("1.45"),
        "U3 violation: hardcoded camera pos in orchestrator"
    );
    assert!(
        !non_test.contains("38.0"),
        "U3 violation: hardcoded fov in orchestrator"
    );

    // 2. Test >= 20 diverse scene plans (>= 3 beats, >= 6 two-actor, >= 5 physics) for 0-diff round-trip
    for i in 0..20 {
        let two_actors = i < 7;
        let with_phys = (7..13).contains(&i);
        let mut actors = vec![ScenePlanActor {
            id: format!("hero_{i}"),
            preset: Some(if i % 2 == 0 {
                "aria".into()
            } else {
                "kazu".into()
            }),
            pos: Some([i as f32 * 0.1, 0.0, 0.0]),
            yaw: Some(15.0),
            ..Default::default()
        }];
        if two_actors {
            actors.push(ScenePlanActor {
                id: format!("partner_{i}"),
                preset: Some("hana".into()),
                pos: Some([1.2, 0.0, 0.2]),
                yaw: Some(-165.0),
                ..Default::default()
            });
        }
        let beats = vec![
            ScenePlanBeat {
                id: format!("b1_{i}"),
                t: [0.0, 1.5],
                actor: actors[0].id.clone(),
                base: Some("walk".into()),
                move_to: Some([0.8, 0.0, 0.0]),
                expression: Some("senang".into()),
                ..Default::default()
            },
            ScenePlanBeat {
                id: format!("b2_{i}"),
                t: [1.5, 3.0],
                actor: actors[0].id.clone(),
                base: Some("idle".into()),
                intent: vec![
                    json!({ "recipe": "wave", "params": { "side": "right", "intensity": 0.7 } }),
                ],
                expression: Some("semangat".into()),
                ..Default::default()
            },
            ScenePlanBeat {
                id: format!("b3_{i}"),
                t: [3.0, 4.5],
                actor: if two_actors {
                    actors[1].id.clone()
                } else {
                    actors[0].id.clone()
                },
                base: Some("idle".into()),
                yaw_to: Some(90.0),
                ..Default::default()
            },
        ];
        let plan = ScenePlanSpec {
            actors,
            props: if with_phys {
                vec![ScenePlanProp { id: "ball_1".into(), kind: "sphere".into(), pos: Some([0.0, 2.0, 0.0]), ..Default::default() }]
            } else {
                vec![ScenePlanProp { id: "sofa_1".into(), kind: "sofa".into(), pos: Some([1.5, 0.0, -0.5]), ..Default::default() }]
            },
            beats,
            camera: Some(ScenePlanCamera {
                mode: "track".into(),
                target: Some(format!("hero_{i}")),
                eye_pos: Some([0.0, 1.2, 3.1]),
                fov: Some(34.0),
                ..Default::default()
            }),
            physics: with_phys.then(|| json!({
                "intent": "drop",
                "durationSec": 4.5,
                "objects": [{ "id": "ball_1", "massKg": 1.0, "restitution": 0.7, "initial": { "pos": [0.0, 2.0, 0.0] } }]
            })),
            stage_preset: Some("studio_putih".into()),
            style: None,
        };
        let req = OrchestrateMotionRequest {
            intent: SceneMotionIntent {
                summary: format!("plan {i}"),
                capabilities: if with_phys {
                    vec![
                        "locomotion".into(),
                        "rigid_body_physics".into(),
                        "camera_tracking".into(),
                    ]
                } else {
                    vec!["locomotion".into(), "camera_tracking".into()]
                },
                scene_plan: Some(plan.clone()),
                ..Default::default()
            },
            duration_sec: Some(4.5),
            fps: Some(24),
            sample_t: Some(1.0),
            override_doc: None,
        };
        let out = orchestrate_motion(req).expect("orchestrate plan");
        let extracted = extract_scene_plan_from_doc(&out.doc);
        assert_eq!(extracted.actors, plan.actors, "actor roundtrip diff at {i}");
        assert_eq!(extracted.beats, plan.beats, "beat roundtrip diff at {i}");
        assert_eq!(extracted.props, plan.props, "prop roundtrip diff at {i}");
        assert_eq!(
            extracted.physics, plan.physics,
            "physics roundtrip diff at {i}"
        );

        // Also ensure universal_motion_to_rig_film preserves beats + recipes + physics
        let film = universal_motion_to_rig_film(&out.doc, 320, 320).expect("adapt film");
        assert_eq!(film.timeline.len(), 3);
        assert_eq!(film.timeline[1].intent.len(), 1);
        assert_eq!(film.timeline[1].intent[0].recipe, "wave");
        if with_phys {
            assert!(film.physics.is_some());
        }
    }
}

#[test]
fn u4_physics_connected_moves_prop_deterministically_and_rejects_forbidden_fields() {
    let plan = ScenePlanSpec {
        actors: vec![ScenePlanActor {
            id: "h".into(),
            preset: Some("aria".into()),
            ..Default::default()
        }],
        props: vec![ScenePlanProp {
            id: "drop_ball".into(),
            kind: "sphere".into(),
            pos: Some([0.0, 2.5, 0.0]),
            ..Default::default()
        }],
        beats: vec![ScenePlanBeat {
            id: "b1".into(),
            t: [0.0, 2.0],
            actor: "h".into(),
            base: Some("idle".into()),
            ..Default::default()
        }],
        physics: Some(json!({
            "intent": "drop",
            "durationSec": 2.0,
            "objects": [{ "id": "drop_ball", "massKg": 1.0, "restitution": 0.6, "initial": { "pos": [0.0, 2.5, 0.0] } }]
        })),
        ..Default::default()
    };
    let req = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "ball drop".into(),
            capabilities: vec!["rigid_body_physics".into()],
            scene_plan: Some(plan),
            ..Default::default()
        },
        duration_sec: Some(2.0),
        fps: Some(24),
        sample_t: Some(0.5),
        override_doc: None,
    };
    let out1 = orchestrate_motion(req.clone()).expect("orchestrate 1");
    let out2 = orchestrate_motion(req).expect("orchestrate 2");
    let film1 = universal_motion_to_rig_film(&out1.doc, 128, 128).expect("film1");
    let film2 = universal_motion_to_rig_film(&out2.doc, 128, 128).expect("film2");
    assert_eq!(
        serde_json::to_vec(&film1).unwrap(),
        serde_json::to_vec(&film2).unwrap(),
        "film adaptation deterministic 2x"
    );
    // Physics simulation is now evaluated via `motion-core::physics` through `physics_bridge`
    let phys_out = aetheria_engine::studio::physics_bridge::evaluate_intent_with_shared_cache(
        serde_json::json!({"intent": "drop", "height": 2.0, "durationSec": 0.6, "fps": 30.0}),
    )
    .expect("motion-core physics drop");
    let frames = phys_out["frames"].as_array().expect("frames array");
    let y0 = frames.first().unwrap()["pos"][1].as_f64().unwrap();
    let y1 = frames.last().unwrap()["pos"][1].as_f64().unwrap();
    assert!(
        (y0 - y1).abs() > 0.2,
        "ball must fall under gravity: {y0} -> {y1}"
    );

    // Forbidden fields rejected
    let bad = OrchestrateMotionRequest {
        intent: SceneMotionIntent {
            summary: "bad".into(),
            capabilities: vec!["locomotion".into()],
            scene_plan: Some(ScenePlanSpec {
                beats: vec![ScenePlanBeat {
                    id: "b".into(),
                    t: [0.0, 1.0],
                    actor: "h".into(),
                    intent: vec![json!({ "recipe": "wave", "frames": [1, 2, 3] })],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        },
        duration_sec: None,
        fps: None,
        sample_t: None,
        override_doc: None,
    };
    assert!(orchestrate_motion(bad).unwrap_err().contains("[PERIKSA]"));
}

#[test]
fn u5_and_u6_data_props_reject_unknown_and_3_styles_produce_distinct_renders() {
    // U5: >= 8 data props + PropCatalog::from_json_str + unknown kind -> [PERIKSA] + distinct sofa vs rocket render
    let cat = PropCatalog::load_embedded();
    assert!(cat.props.len() >= 12);
    let alt = PropCatalog::from_json_str(r##"{"version":1,"props":[{"kind":"custom_totem","parts":[{"shape":"cone","pos":[0,0.5,0],"size":[0.3,1.0,0.3],"defaultColor":"#ff0000"}]}]}"##).unwrap();
    assert!(alt.find("custom_totem").is_some());

    let mut renderer = RigRenderer::new().expect("RigRenderer GPU");
    let mk_prop_render = |kind: &str, ren: &mut RigRenderer| -> Result<Vec<u8>, String> {
        let spec: RigFilmSpec = serde_json::from_value(json!({
            "version": 1, "width": 128, "height": 128, "fps": 24,
            "stage": { "preset": "studio_putih", "props": [{ "id": "p1", "kind": kind, "pos": [0.0, 0.0, 0.0] }] },
            "actors": [{ "id": "a", "preset": "aria" }],
            "timeline": [{ "t": [0.0, 1.0], "actor": "a", "base": "idle" }],
            "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "a", "dist": 2.8 }]
        })).unwrap();
        let mut sc = RigScene::new(spec, None)?;
        sc.render_frame_rgba(ren, 0.0, 128, 128)
    };
    let sofa = mk_prop_render("sofa", &mut renderer).expect("sofa");
    let rocket = mk_prop_render("rocket", &mut renderer).expect("rocket");
    assert_ne!(
        sofa, rocket,
        "sofa and rocket must render distinct geometry"
    );
    let err_unknown = mk_prop_render("unicorn_magic", &mut renderer).unwrap_err();
    assert!(
        err_unknown.contains("[PERIKSA]"),
        "unknown prop must fail with [PERIKSA]: {err_unknown}"
    );

    // U6: 3 style packs on the exact same plan (changing ONLY style field) produce >= 15% pixel diff & >= 0.08 OKLab diff
    let render_style = |style_id: &str, ren: &mut RigRenderer| -> Vec<u8> {
        let spec: RigFilmSpec = serde_json::from_value(json!({
            "version": 1, "width": 160, "height": 160, "fps": 24,
            "style": style_id,
            "actors": [{ "id": "hero", "preset": "aria" }],
            "timeline": [{ "t": [0.0, 1.0], "actor": "hero", "base": "idle" }],
            "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "hero", "dist": 2.4 }]
        }))
        .unwrap();
        let mut sc = RigScene::new(spec, None).expect("style scene");
        sc.render_frame_rgba(ren, 0.0, 160, 160)
            .expect("render style")
    };
    let s1 = render_style("cel_bold", &mut renderer);
    let s2 = render_style("watercolor_soft", &mut renderer);
    let s3 = render_style("flat_graphic", &mut renderer);

    for (name, a, b) in [
        ("cel vs watercolor", &s1, &s2),
        ("cel vs flat", &s1, &s3),
        ("watercolor vs flat", &s2, &s3),
    ] {
        let px_cnt = a.len() / 4;
        let mut diff_px = 0usize;
        let mut sum_de = 0.0f64;
        for i in 0..px_cnt {
            let pa = [a[i * 4], a[i * 4 + 1], a[i * 4 + 2]];
            let pb = [b[i * 4], b[i * 4 + 1], b[i * 4 + 2]];
            let la = srgb_u8_to_oklab(pa);
            let lb = srgb_u8_to_oklab(pb);
            let de = ((la.l - lb.l).powi(2) + (la.a - lb.a).powi(2) + (la.b - lb.b).powi(2)).sqrt()
                as f64;
            sum_de += de;
            if de > 0.03 {
                diff_px += 1;
            }
        }
        let ratio = diff_px as f64 / px_cnt as f64;
        let mean_de = sum_de / px_cnt as f64;
        println!("U6_STYLE {name}: diff_ratio={ratio:.3}, mean_oklab_dE={mean_de:.3}");
        assert!(ratio >= 0.15, "U6 {name} diff ratio {ratio:.3} < 0.15");
        assert!(
            mean_de >= 0.08,
            "U6 {name} mean OKLab dE {mean_de:.3} < 0.08"
        );
    }
}

#[tokio::test]
async fn u7_u8_u9_honest_judge_plan_patches_and_compact_describe() {
    let pol = CorrectionPolicy::default();

    // U7.1: unmeasured criteria NEVER return Pass even when vision_available=true
    let unmeasured = evaluate_preview_payload(
        "t",
        "n",
        1,
        &json!({ "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a.png", "b.png"], "allFramesIdentical": false }),
        &[IntentDomain::Character, IntentDomain::Camera],
        &pol,
        true,
    );
    assert_eq!(unmeasured.verdict, EvalVerdict::Uncertain);

    // U7.2 & U8: >= 10 injected defects detected & fixed mechanically via returned RFC 6902 patch; >= 10 clean pass
    let mut plan_doc = json!({
        "scenePlan": {
            "props": [{ "pos": [0.0, 0.0, 0.0] }],
            "beats": [{ "id": "b0", "t": [0.0, 1.0], "base": "walk" }],
            "camera": { "fov": 18.0 }
        }
    });
    for i in 0..10 {
        let defect = match i % 4 {
            0 => {
                json!({ "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a", "b"], "allFramesIdentical": false, "metrics": { "footDriftM": 0.08, "seamJumpRatio": 1.2, "subjectNdcBounds": [-0.5, 0.5, -0.8, 0.8] } })
            }
            1 => {
                json!({ "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a", "b"], "allFramesIdentical": false, "metrics": { "footDriftM": 0.002, "seamJumpRatio": 8.5, "subjectNdcBounds": [-0.5, 0.5, -0.8, 0.8] } })
            }
            2 => {
                json!({ "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a", "b"], "allFramesIdentical": false, "metrics": { "footDriftM": 0.002, "seamJumpRatio": 1.2, "subjectNdcBounds": [-1.2, 0.5, -0.8, 0.8] } })
            }
            _ => {
                json!({ "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a", "b"], "allFramesIdentical": false, "metrics": { "propCollisionDepthM": 0.12 } })
            }
        };
        let ev = evaluate_preview_payload(
            "t",
            "n",
            1,
            &defect,
            &[
                IntentDomain::Character,
                IntentDomain::Camera,
                IntentDomain::Object,
            ],
            &pol,
            true,
        );
        assert_eq!(ev.verdict, EvalVerdict::Fail, "defect {i} must fail");
        assert!(
            !ev.patches.is_empty(),
            "defect {i} must emit RFC 6902 patch"
        );
        let ops: Vec<Rfc6902Op> = ev
            .patches
            .iter()
            .map(|p| serde_json::from_value(p.clone()).unwrap())
            .collect();
        apply_rfc6902_patch(&mut plan_doc, &ops).expect("apply RFC 6902 patch to scenePlan");

        // Clean counterpart must pass
        let clean = json!({
            "ok": true, "runtimeErrorsCount": 0, "savedFiles": ["a", "b"], "allFramesIdentical": false,
            "metrics": { "footDriftM": 0.002, "seamJumpRatio": 1.4, "subjectNdcBounds": [-0.4, 0.4, -0.7, 0.7], "propCollisionDepthM": 0.0 },
            "visionScores": { "object.attachment": 1.0 }
        });
        let ev_clean = evaluate_preview_payload(
            "t",
            "n",
            1,
            &clean,
            &[
                IntentDomain::Character,
                IntentDomain::Camera,
                IntentDomain::Object,
            ],
            &pol,
            true,
        );
        assert_eq!(
            ev_clean.verdict,
            EvalVerdict::Pass,
            "clean fixture {i} must pass"
        );
    }

    // U9: compact describe topics <= 2 KiB
    for topic in [
        "capabilities",
        "styles",
        "props",
        "plan",
        "recipes",
        "channels",
        "semantics",
        "errors",
    ] {
        let resp = execute_rig_studio(".", &json!({ "action": "describe", "topic": topic })).await;
        assert_eq!(resp["ok"], true, "describe {topic}: {resp}");
        assert!(
            resp.to_string().len() <= 2048,
            "describe {topic} exceeded 2 KiB"
        );
    }
}
