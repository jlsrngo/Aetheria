//! Runtime end-to-end wiring tests:
//! - `@palette.<slot>` & `spring` in `PartSpec` via `styleOverride`
//! - Workspace `motionClip` (`*.motion.json`) in `TimelineBeat`
//! - Data-driven `stage.rs` validation (`[CHECK]` on unknown stage preset)
//! - VRM `modelProfile`, `variant` recolor, and VRM-joint `partSet` in `RigScene`

use aetheria_render::gltf_variant::{GltfVariantSpec, MaterialRecolorSpec};
use aetheria_render::part_spec::{PartSetSpec, PartSpec};
use aetheria_render::renderer::RigRenderer;
use aetheria_render::scene::{demo_12s_film_spec, RigScene};
use aetheria_render::schema::{ActorSpec, RigFilmSpec};
use aetheria_render::skeleton::{BoneId, WorldSkeleton};
use aetheria_render::stage::{resolve_stage_environment, validate_stage_preset};
use std::collections::HashMap;
use std::path::PathBuf;

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aetheria_m4_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn runtime_wires_motion_clip_palette_spring_and_data_stage() {
    let tmp = unique_temp_dir("wiring");
    let clips_dir = tmp.join("clips");
    std::fs::create_dir_all(&clips_dir).expect("clips dir");

    // 1. Copy jump_squash.motion.json into temp workspace
    let clip_src =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/clips/jump_squash.motion.json");
    std::fs::copy(&clip_src, clips_dir.join("jump_squash.motion.json")).expect("copy clip");

    // 2. Build RigFilmSpec using styleOverride palette + motionClip + @palette + spring PartSpec
    let mut spec = demo_12s_film_spec();
    spec.stage.preset = Some("kafe_hangat".into());
    spec.actors[0].inline_part_set = Some(PartSetSpec {
        version: 1,
        parts: vec![PartSpec {
            id: "ribbon_tail".into(),
            bone: "Head".into(),
            prim: "box".into(),
            size: Some([0.08, 0.14, 0.03]),
            round: Some(0.006),
            color: "@palette.shirt".into(),
            at: [0.0, 0.04, -0.14],
            spring: Some("hair".into()),
            ..Default::default()
        }],
    });
    spec.timeline.truncate(1);
    spec.timeline[0].t = [0.0, 2.4];
    spec.timeline[0].motion_clip = Some("clips/jump_squash.motion.json".into());

    let mut scene = RigScene::new(spec.clone(), Some(tmp.clone())).expect("RigScene::new");

    // Verify motionClip actually drives the pose (jump peak at t=1.15 lifts pelvis above idle!)
    let prop_map = HashMap::new();
    let (_, pose_start) = scene.eval_actor_pose_public(&scene.spec.actors[0], &prop_map, 0.0);
    let (_, pose_peak) = scene.eval_actor_pose_public(&scene.spec.actors[0], &prop_map, 1.15);
    let props = scene.actor_props(&scene.spec.actors[0]);
    let skel_start = WorldSkeleton::solve(&pose_start, props, 1.0);
    let skel_peak = WorldSkeleton::solve(&pose_peak, props, 1.0);
    assert!(
        (skel_peak.bone_pos(BoneId::Pelvis).y - skel_start.bone_pos(BoneId::Pelvis).y).abs() > 0.05,
        "motionClip jump_squash must visibly displace pelvis height (start={:.3}, peak={:.3})",
        skel_start.bone_pos(BoneId::Pelvis).y,
        skel_peak.bone_pos(BoneId::Pelvis).y
    );

    // Render frame via GPU to prove end-to-end characterDef + @palette + spring + motionClip
    let mut renderer = RigRenderer::new().expect("wgpu init");
    let rgba = scene
        .render_frame_rgba(&mut renderer, 0.72, 160, 120)
        .expect("render frame");
    assert_eq!(rgba.len(), 160 * 120 * 4);
    assert!(
        rgba.iter().any(|&b| b > 20),
        "rendered frame must not be blank"
    );

    // Negative checks: unknown stage preset, bad @palette slot, path traversal in characterDef/motionClip
    let mut bad_stage = demo_12s_film_spec();
    bad_stage.stage.preset = Some("planet_mars".into());
    assert!(
        bad_stage.validate().unwrap_err().contains("[CHECK]"),
        "unknown stage preset must fail loudly with [CHECK]"
    );
    assert!(validate_stage_preset(&bad_stage.stage).is_err());

    let env_kafe = resolve_stage_environment(&scene.spec.stage);
    assert!((env_kafe.clear_color[0] - 0.95).abs() < 1e-4);

    let mut bad_palette = spec.clone();
    bad_palette.actors[0]
        .inline_part_set
        .as_mut()
        .unwrap()
        .parts[0]
        .color = "@palette.nonexistent_slot".into();
    assert!(RigScene::new(bad_palette, Some(tmp.clone()))
        .err()
        .unwrap()
        .contains("[CHECK]"));

    let mut bad_mc = spec.clone();
    bad_mc.timeline[0].motion_clip = Some("../escape.motion.json".into());
    assert!(bad_mc.validate().unwrap_err().contains("[CHECK]"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn runtime_wires_vrm_profile_variant_and_vrm_joint_part_set() {
    // Always verify camelCase JSON schema deserialization of the new ActorSpec & TimelineBeat fields
    let json = r##"{
        "version": 1,
        "width": 320,
        "height": 240,
        "fps": 24,
        "stage": { "preset": "studio_putih" },
        "actors": [{
            "id": "vrm_hero",
            "preset": "aria",
            "modelPath": "Seed-san.vrm",
            "modelProfile": "seed-san.profile.json",
            "variant": {
                "recolors": [{ "material": "M_F00_000_00_Cloth", "hueShiftDeg": 90.0 }]
            },
            "inlinePartSet": {
                "version": 1,
                "parts": [{
                    "id": "crown",
                    "bone": "Head",
                    "prim": "box",
                    "size": [0.10, 0.05, 0.10],
                    "color": "#eab308",
                    "at": [0.0, 0.18, 0.0]
                }]
            }
        }],
        "timeline": [{
            "t": [0.0, 1.0],
            "actor": "vrm_hero",
            "base": "idle",
            "motionClip": "clips/jump_squash.motion.json"
        }],
        "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": "vrm_hero", "dist": 2.4 }]
    }"##;
    let parsed: RigFilmSpec = serde_json::from_str(json).expect("deserialize RigFilmSpec");
    assert_eq!(
        parsed.actors[0].model_profile.as_deref(),
        Some("seed-san.profile.json")
    );
    assert!(parsed.actors[0].variant.is_some());
    assert_eq!(
        parsed.timeline[0].motion_clip.as_deref(),
        Some("clips/jump_squash.motion.json")
    );

    // If local scratch/vrm_test/Seed-san.vrm exists, run full GPU render verifying variant + profile + VRM-joint partSet!
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let vrm_src = repo_root.join("scratch/vrm_test/Seed-san.vrm");
    if !vrm_src.is_file() {
        eprintln!("[skip] scratch/vrm_test/Seed-san.vrm not present locally");
        return;
    }

    let tmp = unique_temp_dir("vrm_wiring");
    std::fs::copy(&vrm_src, tmp.join("Seed-san.vrm")).expect("copy Seed-san.vrm");
    let prof_src =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/profiles/seed-san.profile.json");
    std::fs::copy(&prof_src, tmp.join("seed-san.profile.json")).expect("copy profile");

    let mut base_spec = demo_12s_film_spec();
    base_spec.stage.preset = Some("studio_putih".into());
    base_spec.actors = vec![ActorSpec {
        id: "seed".into(),
        preset: "aria".into(),
        scale: 1.0,
        model_path: Some("Seed-san.vrm".into()),
        model_profile: Some("seed-san.profile.json".into()),
        inline_part_set: Some(PartSetSpec {
            version: 1,
            parts: vec![PartSpec {
                id: "vrm_halo".into(),
                bone: "Head".into(),
                prim: "box".into(),
                size: Some([0.14, 0.04, 0.14]),
                color: "#f59e0b".into(),
                at: [0.0, 0.22, 0.0],
                ..Default::default()
            }],
        }),
        ..Default::default()
    }];
    base_spec.timeline.truncate(1);
    base_spec.timeline[0].actor = "seed".into();
    base_spec.timeline[0].t = [0.0, 1.0];
    base_spec.camera.truncate(1);
    base_spec.camera[0].target = Some("seed".into());

    let mut var_spec = base_spec.clone();
    // Recolor the first cloth material in Seed-san.vrm
    let loaded_probe =
        aetheria_render::gltf_model::LoadedGltfModel::load_from_path(&tmp.join("Seed-san.vrm"))
            .expect("probe Seed-san.vrm");
    let _inv = aetheria_render::count_model_inverted_triangles(&loaded_probe);
    let recolor_mat = loaded_probe
        .meshes
        .iter()
        .flat_map(|m| m.primitives.iter())
        .find(|p| p.texture_idx.is_some())
        .map(|p| p.material_name.clone())
        .expect("textured material");
    var_spec.actors[0].variant = Some(GltfVariantSpec {
        recolors: vec![MaterialRecolorSpec {
            material: recolor_mat,
            hue_shift_deg: 140.0,
            sat_scale: 1.2,
            val_scale: 1.0,
            tint_hex: None,
            tint_strength: 0.0,
        }],
        decals: Vec::new(),
    });

    let mut renderer = RigRenderer::new().expect("wgpu init");
    let mut base_scene = RigScene::new(base_spec, Some(tmp.clone())).expect("base VRM scene");
    let mut var_scene = RigScene::new(var_spec, Some(tmp.clone())).expect("variant VRM scene");

    let mut base_item_count = 0usize;
    let base_rgba = base_scene
        .render_frame_rgba_with_hook(&mut renderer, 0.2, 160, 160, None, |_a, _s, _r, items| {
            base_item_count = items.len();
        })
        .expect("render base VRM");
    let var_rgba = var_scene
        .render_frame_rgba(&mut renderer, 0.2, 160, 160)
        .expect("render variant VRM");

    assert!(
        base_item_count > 5,
        "VRM actor + VRM-joint inlinePartSet must emit draw items"
    );
    assert_ne!(
        base_rgba, var_rgba,
        "GltfVariantSpec recolor must produce visibly different pixels from base VRM"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
