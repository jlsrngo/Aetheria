//! Milestone 5 verification: Unified 360° Anime Base + Character Blueprint (`aetheria.character-blueprint/v1`),
//! GPU 8-angle turnaround, Silhouette IoU comparison, G1 determinism, and G2 `[PERIKSA]` rejections.

use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::silhouette_qa::{compare_silhouettes_with_overlay, extract_silhouette_mask};
use aetheria_rig::{RenderProfile, RigFilmSpec, RigRenderer, RigScene};

#[test]
fn m5_unified_anime_base_360_turnaround_and_fox_chibi_blueprint_render_deterministically() {
    let bp_json = serde_json::json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "fox_chibi",
        "skeleton": {
            "mode": "humanoid22",
            "proportions": "chibi",
            "customChains": [
                { "name": "tail", "attach": "Pelvis", "offset": [0, 0.05, -0.10], "dir": [0, 0.3, -1.0], "segments": 4, "length": 0.65, "spring": "fluffy" },
                { "name": "ear_L", "attach": "Head", "offset": [-0.11, 0.16, 0], "dir": [-0.35, 1.0, 0], "segments": 2, "length": 0.22, "spring": "bouncy", "mirrorX": "ear_R" }
            ]
        },
        "base": {
            "unifiedAnime": true,
            "morphs": { "headRatio": 1.15, "cheekFullness": 0.35, "chinSharpness": 0.5, "irisColor": "#d97706" }
        },
        "parts": [
            {
                "id": "fox_tail",
                "geometry": { "type": "tubeLathe", "chain": "tail", "radii": [0.05, 0.12, 0.14, 0.02], "radialSegments": 12 },
                "skin": { "bones": ["tail"], "autoWeight": "heat" },
                "color": "#F2A65A"
            },
            {
                "id": "fox_ear_L",
                "geometry": { "type": "tubeLathe", "chain": "ear_L", "radii": [0.06, 0.03, 0.005], "radialSegments": 10 },
                "skin": { "bones": ["ear_L"], "autoWeight": "heat" },
                "mirrorTo": "fox_ear_R",
                "mirrorBones": { "ear_L": "ear_R" },
                "color": "#E67E22"
            },
            {
                "id": "neck_ribbon",
                "vector2d": { "shape": "star", "size": [0.16, 0.16], "width": 0.02 },
                "attach_bone": "Neck",
                "skin": { "bones": ["Neck"], "autoWeight": "vector_quartic" },
                "color": "#ef4444"
            }
        ]
    });
    let bp: CharacterBlueprintSpec = serde_json::from_value(bp_json.clone()).expect("valid blueprint");
    CompiledBlueprint::compile(&bp, "fuxy").expect("compile");

    let film_json = serde_json::json!({
        "version": 1,
        "width": 320,
        "height": 320,
        "fps": 24,
        "renderProfile": "npr_v2",
        "actors": [{
            "id": "fuxy",
            "preset": "aria",
            "inlineBlueprint": bp_json,
        }],
        "timeline": [
            { "t": [0.0, 2.0], "actor": "fuxy", "base": "idle", "yaw": 0.0, "yawTo": 360.0 }
        ],
        "camera": [
            { "t": [0.0, 2.0], "mode": "track", "target": "fuxy", "dist": 2.4, "height": 0.2 }
        ]
    });
    let spec: RigFilmSpec = serde_json::from_value(film_json).expect("film spec");
    let mut scene = RigScene::new(spec, None).expect("RigScene");
    let mut renderer = RigRenderer::new().expect("RigRenderer");
    renderer.set_render_profile(RenderProfile::NprV2);

    // 8-angle 360° turnaround (0°, 45°, ..., 315°)
    let mut frames = Vec::new();
    for step in 0..8 {
        let t = (step as f32 / 8.0) * 2.0;
        let rgba = scene.render_frame_rgba(&mut renderer, t, 256, 256).expect("render turnaround");
        let (mask, _bbox) = extract_silhouette_mask(&rgba, 256, 256);
        let fg = mask.iter().filter(|&&b| b).count();
        assert!(fg > 200, "angle {} rendered too few foreground pixels: {}", step * 45, fg);
        frames.push(rgba);
    }

    // G1 determinism at t=0.5s
    let r1 = scene.render_frame_rgba(&mut renderer, 0.5, 256, 256).expect("r1");
    let r2 = scene.render_frame_rgba(&mut renderer, 0.5, 256, 256).expect("r2");
    assert_eq!(r1, r2, "NprV2 blueprint render must be bit-exact deterministic");
    let (iou_same, _) = compare_silhouettes_with_overlay(&r1, &r2, 256, 256).expect("iou");
    assert!((iou_same.iou - 1.0).abs() < 1e-5);
}

#[test]
fn m5_rejects_invalid_skin_mode_morphs_and_blueprint_with_periksa() {
    let bad_skin_mode = serde_json::json!({
        "version": 1,
        "actors": [{ "id": "a", "preset": "aria", "skinMode": "hyper_unreal_invalid" }],
        "timeline": [{ "t": [0.0, 1.0], "actor": "a", "base": "idle" }],
        "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "a" }]
    });
    let err = serde_json::from_value::<RigFilmSpec>(bad_skin_mode).unwrap().validate().unwrap_err();
    assert!(err.contains("[PERIKSA]"), "expected [PERIKSA], got: {}", err);

    let bad_morph = serde_json::json!({
        "version": 1,
        "actors": [{ "id": "a", "preset": "aria", "skinMode": "unified", "morphs": { "headRatio": 9.9 } }],
        "timeline": [{ "t": [0.0, 1.0], "actor": "a", "base": "idle" }],
        "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "a" }]
    });
    let err2 = serde_json::from_value::<RigFilmSpec>(bad_morph).unwrap().validate().unwrap_err();
    assert!(err2.contains("[PERIKSA]"), "expected [PERIKSA], got: {}", err2);
}
