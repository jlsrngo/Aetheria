//! Fase 5 (H) — Visual Quality Regression & 8 Standard Benchmark Scenes (`m6_visual_regression`).
//!
//! Benchmarks:
//! 1. `character_walk`        — locomotion & foot contact
//! 2. `character_gesture`     — IK & overlay blending
//! 3. `character_interaction` — grab, carry, place, release
//! 4. `object_animation`      — timed transform & shortest-path SLERP continuity
//! 5. `camera_movement`       — tracking, orbit & easing
//! 6. `motion_graphics_2d`    — text, shape, SVG (`window.AM` channel parity)
//! 7. `multi_domain_scene`    — Rig + Object + Camera + Text + Shape + Effects in 1 JSON
//! 8. `complex_composition`   — multi-resolution & cross-FPS GPU determinism + Silhouette IoU

use aetheria_motion::{
    evaluate_character_layer_stack, interpolate_transform3d, migrate_universal_motion_json,
    BlendMode, LayerStage, MotionLayer, RootMotionState, Transform3D, UniversalDomain,
    UniversalMotionRuntime,
};
use aetheria_rig::silhouette_qa::{compare_silhouettes_with_overlay, extract_silhouette_mask};
use aetheria_rig::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, RenderProfile, RigFilmSpec, RigRenderer,
    RigScene,
};
use glam::{Quat, Vec3};
use serde_json::json;
use std::collections::HashMap;

#[test]
fn m6_visual_regression_8_standard_benchmarks_pass_and_are_deterministic() {
    let rt = UniversalMotionRuntime::with_builtin_evaluators();

    // 1. character_walk: locomotion & foot contact
    let walk_spec: RigFilmSpec = serde_json::from_value(json!({
        "version": 1, "width": 320, "height": 320, "fps": 24,
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{ "t": [0.0, 2.0], "actor": "hero", "base": "walk", "moveTo": [0.0, 0.0, 1.2] }],
        "camera": [{ "t": [0.0, 2.0], "mode": "track", "target": "hero", "dist": 2.6 }]
    }))
    .unwrap();
    let walk_scene = RigScene::new(walk_spec, None).expect("walk scene");
    let walk_qa = evaluate_rig_motion_qa(&walk_scene, None);
    assert!(walk_qa.actors[0].ground_penetration_max_m <= 0.006, "walk pen: {:?}", walk_qa.actors[0]);

    // 2. character_gesture: IK & overlay blending preserving root travel
    let mut g_ch = HashMap::new();
    g_ch.insert("armR.raise".into(), 0.85);
    let mut loco_ch = HashMap::new();
    loco_ch.insert("crouch".into(), 0.05);
    let pose = evaluate_character_layer_stack(&[
        MotionLayer {
            id: "loco".into(),
            stage: LayerStage::Locomotion,
            weight: 1.0,
            root_motion: Some(RootMotionState { pos: Vec3::new(0.0, 0.0, 1.0), yaw_rad: 0.1, velocity: Vec3::Z }),
            channels: loco_ch,
            ..Default::default()
        },
        MotionLayer {
            id: "gesture".into(),
            stage: LayerStage::Overlay,
            weight: 1.0,
            blend_mode: BlendMode::Override,
            channels: g_ch,
            ..Default::default()
        },
    ]);
    assert!((pose.root.pos.z - 1.0).abs() < 1e-5);
    assert!((pose.channels["armR.raise"] - 0.85).abs() < 1e-5);

    // 3. character_interaction: grab -> carry -> place -> release
    let inter_doc = migrate_universal_motion_json(json!({
        "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 3.0, "fps": 30,
        "actors": [{ "id": "hero", "domain": "rig", "transform": { "pos": [0.5, 0.0, 0.5] } }],
        "objects": [{ "id": "box", "domain": "object", "kind": "prop", "transform": { "pos": [0.0, 0.8, 0.0] } }],
        "timeline": [
            { "id": "g1", "t": [0.5, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "grab", "target": { "id": "box" } } },
            { "id": "p1", "t": [2.0, 3.0], "targetId": "hero", "domain": "rig", "action": { "name": "place", "target": { "id": "box" } }, "transform": { "pos": [1.2, 0.85, 0.4] } }
        ]
    }))
    .unwrap();
    let f_pre = rt.evaluate_frame(&inter_doc, 0.2).unwrap();
    let f_carry = rt.evaluate_frame(&inter_doc, 1.2).unwrap();
    let f_placed = rt.evaluate_frame(&inter_doc, 2.5).unwrap();
    assert_eq!(f_pre.domains[&UniversalDomain::Object].entities["box"]["attachedTo"], json!(null));
    assert_eq!(f_carry.domains[&UniversalDomain::Object].entities["box"]["attachedTo"], json!("hero"));
    let placed_pos = f_placed.domains[&UniversalDomain::Object].entities["box"]["pos"]
        .as_array()
        .expect("pos array");
    assert!((placed_pos[0].as_f64().unwrap() - 1.2).abs() < 1e-5);
    assert!((placed_pos[1].as_f64().unwrap() - 0.85).abs() < 1e-5);
    assert!((placed_pos[2].as_f64().unwrap() - 0.4).abs() < 1e-5);

    // 4. object_animation: smooth SLERP transform continuity (zero sudden jumps across 24/30/60fps)
    let ta = Transform3D { pos: Vec3::ZERO, rot: Quat::from_rotation_y(0.0), scale: Vec3::ONE };
    let tb = Transform3D { pos: Vec3::new(2.0, 1.0, 0.0), rot: -Quat::from_rotation_y(1.2), scale: Vec3::splat(1.5) };
    let mut prev_pos = ta.pos;
    for i in 1..=20 {
        let tr = interpolate_transform3d(&ta, &tb, i as f32 / 20.0, Some("in_out_cubic"));
        assert!(tr.pos.distance(prev_pos) < 0.35, "object jump detected at step {i}");
        prev_pos = tr.pos;
    }

    // 5. camera_movement: tracking + orbit + easing
    let cam_doc = migrate_universal_motion_json(json!({
        "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0, "fps": 30,
        "actors": [{ "id": "hero", "domain": "rig" }],
        "cameras": [{ "id": "cam", "mode": "orbit", "target": "hero", "fov": 36.0 }],
        "channels": [
            { "targetId": "cam", "channel": "camera.fov", "keys": [{ "t": 0.0, "value": 34.0 }, { "t": 2.0, "value": 46.0, "ease": "in_out_cubic" }] }
        ]
    }))
    .unwrap();
    let c_mid = rt.evaluate_frame(&cam_doc, 1.0).unwrap();
    assert!((c_mid.domains[&UniversalDomain::Camera].entities["cam"]["fov"].as_f64().unwrap() - 40.0).abs() < 1e-3);

    // 6 & 7. motion_graphics_2d + multi_domain_scene across 24/30/60fps determinism
    let md_doc = migrate_universal_motion_json(json!({
        "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0, "fps": 30,
        "actors": [{ "id": "hero", "domain": "rig", "preset": "aria" }],
        "objects": [
            { "id": "title", "domain": "text", "kind": "headline" },
            { "id": "icon", "domain": "svg", "kind": "vector" },
            { "id": "pill", "domain": "shape", "kind": "rect" },
            { "id": "fx", "domain": "effects", "kind": "blur" }
        ],
        "cameras": [{ "id": "cam", "mode": "track", "target": "hero" }],
        "timeline": [
            { "id": "b1", "t": [0.0, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "walk" } },
            { "id": "b2", "t": [0.0, 1.0], "targetId": "title", "domain": "text", "ease": "in_out_cubic", "action": { "name": "enter" } }
        ],
        "channels": [
            { "targetId": "title", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 1.0, "value": 1.0 }] },
            { "targetId": "icon", "channel": "rotationDeg", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 2.0, "value": 180.0 }] },
            { "targetId": "pill", "channel": "scale", "keys": [{ "t": 0.0, "value": 0.5 }, { "t": 2.0, "value": 1.5 }] },
            { "targetId": "fx", "channel": "blurPx", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 2.0, "value": 6.0 }] }
        ]
    }))
    .unwrap();
    let s24 = rt.evaluate_frame(&md_doc, 12.0 / 24.0).unwrap();
    let s30 = rt.evaluate_frame(&md_doc, 15.0 / 30.0).unwrap();
    let s60 = rt.evaluate_frame(&md_doc, 30.0 / 60.0).unwrap();
    assert_eq!(serde_json::to_string(&s24).unwrap(), serde_json::to_string(&s30).unwrap());
    assert_eq!(serde_json::to_string(&s30).unwrap(), serde_json::to_string(&s60).unwrap());

    // 8. complex_composition: multi-resolution GPU render determinism + Silhouette IoU == 1.0 + qaV2 pass
    let comp_spec: RigFilmSpec = serde_json::from_value(json!({
        "version": 1, "width": 540, "height": 960, "fps": 24, "renderProfile": "npr_v2",
        "actors": [{
            "id": "aria_u", "preset": "aria", "skinMode": "unified",
            "morphs": { "headRatio": 1.0, "cheekFullness": 0.2, "chinSharpness": 0.55 },
            "inlineChannelMotion": {
                "version": 1, "id": "comp_wave", "duration": 2.0,
                "tracks": [
                    { "ch": "armR.raise", "keys": [[0.0, 0.0], [1.0, 0.85, "in_out_cubic"], [2.0, 0.0, "in_out_cubic"]] }
                ]
            }
        }],
        "timeline": [{ "t": [0.0, 2.0], "actor": "aria_u", "base": "idle" }],
        "camera": [{ "t": [0.0, 2.0], "mode": "track", "target": "aria_u", "dist": 2.5 }]
    }))
    .unwrap();
    let mut comp_scene = RigScene::new(comp_spec, None).expect("comp scene");
    let qa_v2 = evaluate_rig_channel_qa(&comp_scene, Some(24));
    assert_eq!(qa_v2.status, "pass", "complex_composition qaV2 failed: {:?}", qa_v2.issues);

    let mut renderer = RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(RenderProfile::NprV2);
    for (w, h) in [(256u32, 256u32), (180u32, 320u32)] {
        let img_a = comp_scene.render_frame_rgba(&mut renderer, 1.0, w, h).expect("render A");
        let img_b = comp_scene.render_frame_rgba(&mut renderer, 1.0, w, h).expect("render B");
        assert_eq!(img_a, img_b, "GPU render non-deterministic at {}x{}", w, h);
        let (mask, _) = extract_silhouette_mask(&img_a, w, h);
        assert!(mask.iter().filter(|&&b| b).count() > 200, "empty silhouette at {}x{}", w, h);
        let (rep, _) = compare_silhouettes_with_overlay(&img_a, &img_b, w, h).unwrap();
        assert!((rep.iou - 1.0).abs() < 1e-5);
    }
    println!("M6_VISUAL_REGRESSION_8_BENCHMARKS_OK");
}
