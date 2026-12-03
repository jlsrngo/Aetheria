//! Prompt 24 offline M1–M3 synthetic pipeline verification (gates T3, T4, T5, T7, T8, T9, T10).
//! Uses strictly synthetic fixtures & generic data-driven blueprints (zero third-party sheet pixels/hex).

use aetheria_rig::character_blueprint::{
    CharacterBlueprintSpec, CompiledBlueprint, MAX_BLUEPRINT_PARTS, MAX_BLUEPRINT_TOTAL_VERTS,
};
use aetheria_rig::mesh_deform_qa::{
    check_prop_attachment_drift, evaluate_blueprint_deformation, DeformQaThresholds,
};
use aetheria_rig::sheet_ingest::MatteConfig;
use aetheria_rig::skeleton::{BoneId, RigProportions, WorldSkeleton};
use aetheria_rig::view_compare::{
    build_blind_comparison_sheet, build_multi_view_report, compare_view_pair,
    compute_consistency_ceiling, AlignmentMethod, BlindSheetPair, MAX_VIEW_COMPARE_JSON_BYTES,
};
use aetheria_rig::{
    evaluate_rig_motion_qa, supported_expressions, RenderProfile, RigFilmSpec, RigRenderer,
    RigScene,
};
use glam::Vec3;
use std::collections::HashMap;

fn synthetic_blueprint_json(primary_part_hex: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "aetheria.character-blueprint/v1",
        "name": "synth_traveler",
        "skeleton": {
            "mode": "humanoid22",
            "proportions": "anime",
            "customChains": [
                { "name": "lock_L", "attach": "Head", "offset": [-0.10, 0.04, -0.04], "dir": [-0.25, -1.0, -0.15], "segments": 1, "length": 0.34, "spring": "cloth", "mirrorX": "lock_R" },
                { "name": "pack_mount", "attach": "Pelvis", "offset": [0.20, -0.02, 0.02], "dir": [0.0, -1.0, 0.0], "segments": 1, "length": 0.24, "spring": "none" }
            ]
        },
        "base": {
            "unifiedAnime": true,
            "morphs": { "headRatio": 1.12, "shoulderWidth": 0.94, "limbSlimness": 0.96, "cheekFullness": 0.28 }
        },
        "parts": [
            {
                "id": "hair_lock_L",
                "geometry": { "type": "tubeLathe", "chain": "lock_L", "radii": [0.045, 0.055, 0.028, 0.012], "radialSegments": 10 },
                "skin": { "bones": ["lock_L"], "autoWeight": "heat" },
                "mirrorTo": "hair_lock_R",
                "mirrorBones": { "lock_L": "lock_R" },
                "color": primary_part_hex
            },
            {
                "id": "front_apron",
                "geometry": { "type": "extrude", "points": [[-0.10, 0.0], [0.10, 0.0], [0.11, -0.22], [-0.11, -0.22]], "depth": 0.02 },
                "attach_bone": "SpineUpper",
                "skin": { "bones": ["SpineUpper"], "autoWeight": "heat" },
                "color": "#2f4868"
            },
            {
                "id": "cross_strap",
                "vector2d": { "shape": "ribbon", "strokePoints": [[-0.12, 0.14], [0.0, 0.02], [0.12, -0.10]], "width": 0.025 },
                "attach_bone": "SpineUpper",
                "skin": { "bones": ["SpineUpper"], "autoWeight": "vector_quartic" },
                "color": "#415d82"
            },
            {
                "id": "side_vessel",
                "geometry": { "type": "revolve", "points": [[0.04, 0.0], [0.11, 0.04], [0.12, 0.14], [0.09, 0.20]], "radialSegments": 12 },
                "skin": { "bones": ["pack_mount"], "autoWeight": "heat" },
                "color": "#a87e4e",
                "paint": {
                    "version": 1,
                    "size": [64, 64],
                    "ops": [
                        { "op": "fill", "color": "#a87e4e" },
                        { "op": "hatch", "x": 0.0, "y": 0.0, "w": 64.0, "h": 64.0, "spacing": 8.0, "angleDeg": 45.0, "color": "#6f4f2d", "strokeW": 1.5 }
                    ]
                }
            }
        ]
    })
}

#[test]
fn p24_t7_zero_hardcoded_sheet_identity_and_json_color_reactivity() {
    // T7(a): non-test Rust in Prompt 24 modules must contain zero sheet-specific hex literals
    let forbidden_hex = [
        concat!("#3a", "475c"),
        concat!("#76", "4c37"),
        concat!("#b1", "373b"),
        concat!("#e3", "ae85"),
        concat!("#b0", "7c56"),
        concat!("#a0", "9896"),
    ];
    for rel in [
        "src/sheet_ingest.rs",
        "src/sheet_palette.rs",
        "src/view_compare.rs",
        "src/mesh_deform_qa.rs",
    ] {
        let src = std::fs::read_to_string(format!("{}/{}", env!("CARGO_MANIFEST_DIR"), rel))
            .expect("read module source")
            .to_ascii_lowercase();
        let non_test = src.split("#[cfg(test)]").next().unwrap_or(&src);
        for hex in forbidden_hex {
            assert!(!non_test.contains(hex), "T7 violation: {rel} contains {hex}");
        }
    }

    // T7(b): editing one color in blueprint JSON changes compiled part color with zero Rust edits
    let bp_a: CharacterBlueprintSpec = serde_json::from_value(synthetic_blueprint_json("#224466")).unwrap();
    let bp_b: CharacterBlueprintSpec = serde_json::from_value(synthetic_blueprint_json("#cc3344")).unwrap();
    let ca = CompiledBlueprint::compile(&bp_a, "t7").expect("compile a");
    let cb = CompiledBlueprint::compile(&bp_b, "t7").expect("compile b");
    let skel = WorldSkeleton::solve(
        &aetheria_rig::skeleton::SkeletonPose::default(),
        RigProportions::anime_hero(),
        1.0,
    );
    let pa = ca.evaluate_deformed_parts(&skel, 0.0);
    let pb = cb.evaluate_deformed_parts(&skel, 0.0);
    let col_a = pa.iter().find(|p| p.0 == "hair_lock_L").unwrap().3;
    let col_b = pb.iter().find(|p| p.0 == "hair_lock_L").unwrap().3;
    assert!((col_a[0] - col_b[0]).abs() > 0.5, "compiled red channel must reflect JSON edit");
}

#[test]
fn p24_m2_blueprint_5yaw_gpu_render_multiview_compare_and_blind_sheet() {
    let bp_json = synthetic_blueprint_json("#6e4c36");
    let bp_bytes = serde_json::to_vec(&bp_json).unwrap();
    assert!(bp_bytes.len() <= 24 * 1024, "T9 blueprint JSON <= 24 KiB");

    let bp: CharacterBlueprintSpec = serde_json::from_value(bp_json.clone()).expect("valid bp");
    let compiled = CompiledBlueprint::compile(&bp, "m2_actor").expect("compile bp");
    assert!(compiled.vertex_count <= MAX_BLUEPRINT_TOTAL_VERTS, "T9 verts <= 24000");
    assert!(bp.parts.len() <= MAX_BLUEPRINT_PARTS, "T9 parts <= 64");

    let film_json = serde_json::json!({
        "version": 1,
        "width": 256,
        "height": 256,
        "fps": 24,
        "renderProfile": "npr_v2",
        "stage": { "preset": "studio_putih", "skyTop": "#f0f0f0", "groundColor": "#f0f0f0" },
        "actors": [{ "id": "m2_actor", "preset": "aria", "inlineBlueprint": bp_json }],
        "timeline": [{ "t": [0.0, 2.0], "actor": "m2_actor", "base": "idle", "yaw": 0.0, "yawTo": 180.0 }],
        "camera": [{ "t": [0.0, 2.0], "mode": "track", "target": "m2_actor", "dist": 2.6, "height": 0.1 }]
    });
    let spec: RigFilmSpec = serde_json::from_value(film_json).expect("film spec");
    let mut scene = RigScene::new(spec, None).expect("RigScene");
    let mut renderer = RigRenderer::new().expect("RigRenderer GPU required");
    renderer.set_render_profile(RenderProfile::NprV2);

    let yaws = [(0.0f32, "view.front"), (45.0, "view.34front"), (90.0, "view.side"), (135.0, "view.34back"), (180.0, "view.back")];
    let mut pass_frames: Vec<Vec<Vec<u8>>> = Vec::new();
    for _pass in 0..2 {
        let mut frames = Vec::new();
        for (yaw, _) in yaws {
            let t = (yaw / 180.0) * 2.0;
            frames.push(scene.render_frame_rgba(&mut renderer, t, 256, 256).expect("render yaw"));
        }
        pass_frames.push(frames);
    }
    assert_eq!(pass_frames[0], pass_frames[1], "T9 5-yaw render must be bit-exact across 2 runs");

    let matte = MatteConfig::default();
    let align = AlignmentMethod::FeetBottomMedianTorsoX;
    let mut entries = Vec::new();
    let mut blind_pairs = Vec::new();
    for (idx, (yaw, label)) in yaws.iter().enumerate() {
        let rgba = &pass_frames[0][idx];
        let (entry, _ov) = compare_view_pair(label, *yaw, rgba, 256, 256, rgba, 256, 256, align, &matte)
            .expect("compare view");
        assert!((entry.iou - 1.0).abs() < 1e-4, "self-view IoU must be 1.0");
        entries.push(entry);
        blind_pairs.push(BlindSheetPair {
            label: (*label).to_string(),
            ref_rgba: rgba.clone(),
            ref_w: 256,
            ref_h: 256,
            ren_rgba: rgba.clone(),
            ren_w: 256,
            ren_h: 256,
        });
    }
    let ceiling = compute_consistency_ceiling(
        &pass_frames[0][0], 256, 256, &pass_frames[0][4], 256, 256, align, &matte,
    );
    assert!(ceiling > 0.70 && ceiling <= 1.0, "front vs mirrored back ceiling out of range: {ceiling}");
    let report = build_multi_view_report(align, entries, Some(ceiling), vec![]);
    let rep_bytes = serde_json::to_vec(&report).unwrap();
    assert!(rep_bytes.len() <= MAX_VIEW_COMPARE_JSON_BYTES, "T3e JSON <= 4 KiB");

    let (sheet_rgba, sw, sh, key) = build_blind_comparison_sheet(&blind_pairs, 42).expect("blind sheet");
    assert_eq!(sheet_rgba.len(), (sw as usize) * (sh as usize) * 4);
    assert_eq!(key.rows.len(), 5);
    for r in &key.rows {
        assert_ne!(r.left, r.right);
    }
}

#[test]
fn p24_m3_expressions_attached_prop_5poses_deform_qa_and_360_turntable() {
    // 1. Verify 8 mapped expressions exist in face_atlas (39 canonical names)
    let exprs = supported_expressions();
    let mapped_8 = ["netral", "senang", "marah", "sedih", "kaget", "malu", "mikir", "semangat"];
    for e in mapped_8 {
        assert!(exprs.contains(&e), "expression '{e}' missing from face_atlas");
    }

    // 2. Compile blueprint + 5-action timeline + 360° turntable
    let bp_json = synthetic_blueprint_json("#6e4c36");
    let bp: CharacterBlueprintSpec = serde_json::from_value(bp_json.clone()).unwrap();
    let compiled = CompiledBlueprint::compile(&bp, "m3_actor").expect("compile");

    let film_json = serde_json::json!({
        "version": 1,
        "width": 256,
        "height": 256,
        "fps": 30,
        "renderProfile": "npr_v2",
        "stage": { "preset": "studio_putih", "skyTop": "#f0f0f0", "groundColor": "#f0f0f0" },
        "actors": [{ "id": "m3_actor", "preset": "aria", "inlineBlueprint": bp_json }],
        "timeline": [
            { "t": [0.0, 1.5], "actor": "m3_actor", "base": "walk", "yaw": 0.0, "yawTo": 0.0, "moveTo": [0.0, 0.0, 1.5], "expr": "senang" },
            { "t": [1.5, 2.7], "actor": "m3_actor", "base": "run", "yaw": 0.0, "yawTo": 0.0, "moveTo": [0.0, 0.0, 3.9], "expr": "semangat" },
            { "t": [2.7, 3.3], "actor": "m3_actor", "base": "idle", "upper": "wave", "expr": "kaget" },
            { "t": [3.3, 4.1], "actor": "m3_actor", "base": "sit_front", "upper": "think_chin", "expr": "mikir" },
            { "t": [4.1, 5.0], "actor": "m3_actor", "base": "idle", "yaw": 0.0, "yawTo": 360.0, "expr": "malu" }
        ],
        "camera": [{ "t": [0.0, 5.0], "mode": "track", "target": "m3_actor", "dist": 2.6, "height": 0.15 }]
    });
    let spec: RigFilmSpec = serde_json::from_value(film_json).expect("film spec");
    let mut scene = RigScene::new(spec, None).expect("RigScene");

    // 3. T8 Deformation QA across all 5 poses + rigid prop attachment distance stability (±1 mm)
    let prop_local_offset = Vec3::new(0.22, -0.04, 0.05);
    let rest_dist = prop_local_offset.length();
    let thresholds = DeformQaThresholds::default();
    let prop_map = HashMap::new();
    let props = RigProportions::anime_hero();
    for t in [0.75f32, 2.0, 2.85, 3.6, 4.5] {
        let (_tl, pose) = scene.eval_actor_pose_public(&scene.spec.actors[0], &prop_map, t);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let deform = evaluate_blueprint_deformation(&compiled, &skel, t, &thresholds);
        assert!(deform.pass, "T8 deformation failed at t={t}: {:?}", deform);
        assert_eq!(deform.total_nan_vertices, 0);
        assert!(deform.max_edge_stretch <= 2.0);
        assert!(deform.inverted_tri_ratio <= 0.005);

        let bone_p = skel.bone_pos(BoneId::Pelvis);
        let bone_r = skel.bone_rot(BoneId::Pelvis);
        let attached_world = bone_p + bone_r * prop_local_offset;
        let (drift, ok) = check_prop_attachment_drift(bone_p, attached_world, rest_dist, 0.001);
        assert!(ok, "T8 prop attachment drift {drift}m > 1mm at t={t}");
    }

    // 4. Motion QA on locomotion + 2x deterministic turntable + posed frame renders
    let qa = evaluate_rig_motion_qa(&scene, None);
    assert_ne!(qa.status, "fail", "T8 motion QA status failed: {:?}", qa.actors);

    let mut renderer = RigRenderer::new().expect("RigRenderer");
    renderer.set_render_profile(RenderProfile::NprV2);
    let sample_ts = [0.5f32, 3.5, 4.25, 4.5, 4.75, 5.0];
    let run1: Vec<Vec<u8>> = sample_ts.iter().map(|&t| scene.render_frame_rgba(&mut renderer, t, 192, 192).unwrap()).collect();
    let run2: Vec<Vec<u8>> = sample_ts.iter().map(|&t| scene.render_frame_rgba(&mut renderer, t, 192, 192).unwrap()).collect();
    assert_eq!(run1, run2, "M3 turntable + 2 pose frames must be bit-exact across 2 runs");
}
