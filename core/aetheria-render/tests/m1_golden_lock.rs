//! Golden snapshot capture & lock for:
//! - Prompt 20 M1 G6: `Seed-san.vrm` skinned vertex position hashes across 6 frames x 2 actions (`idle`, `joy_dance`).
//! - Prompt 21 M1 G1: 8 presets x 7 hair styles x 3 yaws x 3 times effective DrawItem geometry/color/outline parity.

use aetheria_render::part_attach::fnv1a_64;
use aetheria_render::{
    build_character_draw_items, build_verlet_cloth_draw_items, evaluate_stateless_spring,
    resolve_character_style, FaceState, LoadedGltfModel, RigProportions, SkeletonPose,
    StyleOverride, Viseme, WorldSkeleton,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GoldenDrawItem {
    model: [f32; 16],
    base_color: [f32; 4],
    outline_width: f32,
    kind_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GoldenCase {
    key: String,
    items: Vec<GoldenDrawItem>,
}

fn eval_procedural_case(preset: &str, hair: &str, yaw_deg: f32, t: f32) -> Vec<GoldenDrawItem> {
    let ovr = StyleOverride {
        hair_style: Some(hair.to_string()),
        ..Default::default()
    };
    let style = resolve_character_style(preset, Some(&ovr)).expect("valid preset + hair");
    let props = RigProportions::for_preset(preset, None);
    let mut pose = SkeletonPose::default();
    pose.root_yaw_rad = yaw_deg.to_radians();
    pose.root_pos = Vec3::new(0.0, 0.0, 0.0);
    pose.pelvis_offset = Vec3::new(0.0, (t * 3.0).sin() * 0.02, 0.0);
    let skel = WorldSkeleton::solve(&pose, props, 1.0);

    let hair_params = style.hair_spring;
    let head_pos_at = |tt: f32| {
        let mut p = SkeletonPose::default();
        p.root_yaw_rad = yaw_deg.to_radians();
        p.pelvis_offset = Vec3::new(0.0, (tt * 3.0).sin() * 0.02, 0.0);
        WorldSkeleton::solve(&p, props, 1.0).bone_pos(aetheria_render::BoneId::Head)
    };
    let hair_off = evaluate_stateless_spring(t, 0.35, hair_params, 24, head_pos_at);

    let mut items = Vec::new();
    build_character_draw_items(&skel, &style, hair_off, Vec3::ZERO, 1, &mut items);
    if style.cloth.is_some() {
        let neck = skel.bone_pos(aetheria_render::BoneId::Neck);
        let scarf_nodes = vec![
            neck,
            neck + Vec3::new(0.0, -0.15, -0.12),
            neck + Vec3::new(0.0, -0.32, -0.22),
        ];
        let cape_nodes = vec![
            neck,
            neck + Vec3::new(0.0, -0.25, -0.18),
            neck + Vec3::new(0.0, -0.52, -0.28),
        ];
        build_verlet_cloth_draw_items(&skel, &style, &scarf_nodes, &cape_nodes, &mut items);
    }

    items
        .into_iter()
        .map(|it| GoldenDrawItem {
            model: it.model.to_cols_array(),
            base_color: it.base_color,
            outline_width: it.outline_width,
            kind_tag: format!("{:?}", it.kind),
        })
        .collect()
}

#[test]
fn g1_procedural_character_parity_snapshot() {
    let presets = [
        "aria",
        "mannequin",
        "kribo",
        "habibie",
        "bos",
        "nadia",
        "sari",
        "raka",
    ];
    let hairs = [
        "none",
        "afro",
        "neat_part",
        "swept_back",
        "hijab",
        "ponytail",
        "jambul",
    ];
    let yaws = [0.0f32, 45.0, 180.0];
    let times = [0.0f32, 0.5, 1.2];

    let snap_path = if Path::new("scratch/vrm_test").exists() {
        Path::new("scratch/vrm_test/m1_g1_golden_snapshot.json")
    } else {
        Path::new("../../scratch/vrm_test/m1_g1_golden_snapshot.json")
    };
    let mut cases = Vec::new();
    for preset in presets {
        for hair in hairs {
            for &yaw in &yaws {
                for &t in &times {
                    let key = format!("{preset}|{hair}|{yaw:.1}|{t:.2}");
                    cases.push(GoldenCase {
                        key,
                        items: eval_procedural_case(preset, hair, yaw, t),
                    });
                }
            }
        }
    }
    assert_eq!(cases.len(), 8 * 7 * 3 * 3);

    if std::env::var("AETHERIA_CAPTURE_GOLDEN").as_deref() == Ok("1") {
        if let Some(p) = snap_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let json = serde_json::to_string(&cases).expect("serialize golden");
        std::fs::write(snap_path, json).expect("write golden");
        println!(
            "G1_GOLDEN_CAPTURED: {} cases -> {}",
            cases.len(),
            snap_path.display()
        );
        return;
    }

    if !snap_path.exists() {
        return;
    }
    let raw = std::fs::read_to_string(snap_path).expect("read golden");
    let golden: Vec<GoldenCase> = serde_json::from_str(&raw).expect("parse golden");
    assert_eq!(golden.len(), cases.len());
    for (g, c) in golden.iter().zip(cases.iter()) {
        assert_eq!(g.key, c.key);
        assert_eq!(
            g.items.len(),
            c.items.len(),
            "item count mismatch for {}",
            g.key
        );
        for (idx, (gi, ci)) in g.items.iter().zip(c.items.iter()).enumerate() {
            assert_eq!(
                gi.kind_tag, ci.kind_tag,
                "kind mismatch {} item {}",
                g.key, idx
            );
            assert!(
                (gi.outline_width - ci.outline_width).abs() <= 1e-5,
                "outline mismatch {} item {}: {} vs {}",
                g.key,
                idx,
                gi.outline_width,
                ci.outline_width
            );
            for k in 0..4 {
                assert!(
                    (gi.base_color[k] - ci.base_color[k]).abs() <= 1e-5,
                    "color mismatch {} item {} ch {}",
                    g.key,
                    idx,
                    k
                );
            }
            for k in 0..16 {
                assert!(
                    (gi.model[k] - ci.model[k]).abs() <= 1e-5,
                    "matrix mismatch {} item {} el {}: {} vs {}",
                    g.key,
                    idx,
                    k,
                    gi.model[k],
                    ci.model[k]
                );
            }
        }
    }
}

#[test]
fn g6_seed_san_skinned_vertex_hash_lock() {
    let mp = if Path::new("scratch/vrm_test/Seed-san.vrm").exists() {
        Path::new("scratch/vrm_test/Seed-san.vrm")
    } else {
        Path::new("../../scratch/vrm_test/Seed-san.vrm")
    };
    if !mp.exists() {
        eprintln!(
            "[m1_golden_lock::G6_SKIPPED_NO_ASSET] optional local VRM '{}' not found; skipping G6 hash lock",
            mp.display()
        );
        return;
    }
    let bytes = std::fs::read(mp).expect("read Seed-san.vrm");
    let model = LoadedGltfModel::load_from_bytes(&bytes, "g6_lock").expect("load Seed-san.vrm");
    let props = RigProportions::anime_hero();
    let face = FaceState {
        expr: "neutral".into(),
        viseme: Viseme::Rest,
        ..Default::default()
    };

    let profile_path =
        if Path::new("core/aetheria-render/assets/profiles/seed-san.profile.json").exists() {
            Path::new("core/aetheria-render/assets/profiles/seed-san.profile.json")
        } else {
            Path::new("assets/profiles/seed-san.profile.json")
        };
    let profile = aetheria_render::gltf_profile::ModelProfileSpec::load_from_file(profile_path)
        .expect("load seed-san.profile.json");

    // Locked to Pilar 3 hip-height glTF retargeting (commit 13c72ad)
    let expected: &[(&str, f32, u64)] = &[
        ("idle", 0.0, 0xf2a4_7cb7_9ad1_41f8),
        ("idle", 0.5, 0x76bc_97d2_fd73_5958),
        ("idle", 1.0, 0x46ef_b538_f002_9af8),
        ("idle", 2.0, 0xca1d_b11b_f9ba_a7b9),
        ("idle", 3.5, 0x02c7_8f0d_39df_c4df),
        ("idle", 5.0, 0x1d58_7b94_fa6b_d28c),
        ("joy_dance", 0.0, 0xa1c7_b86a_0547_01db),
        ("joy_dance", 0.5, 0x4577_0119_0820_38ed),
        ("joy_dance", 1.0, 0x33bb_19ab_ee3d_b292),
        ("joy_dance", 2.0, 0x2579_e344_c98a_d6e5),
        ("joy_dance", 3.5, 0x9f75_aece_220a_8b03),
        ("joy_dance", 5.0, 0x21d2_5d1e_9cbe_709f),
    ];
    for &(action, t, exp_hash) in expected {
        let mut pose = SkeletonPose::default();
        pose.pelvis_offset = Vec3::new(0.0, (t * 2.5).sin() * 0.03, 0.0);
        pose.set_rot(
            aetheria_render::BoneId::UpperArmL,
            Quat::from_rotation_z(-0.8 + (t * 2.0).sin() * 0.2),
        );
        pose.set_rot(
            aetheria_render::BoneId::UpperArmR,
            Quat::from_rotation_z(0.8 - (t * 2.0).sin() * 0.2),
        );
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let h = aetheria_render::gltf_actor::hash_skinned_actor_vertices_with_profile(
            &model,
            Some(&profile),
            &skel,
            t,
            action,
            &face,
        );
        assert_eq!(
            h, exp_hash,
            "G6 vertex hash mismatch for {}@{:.1}: got {:016x}, expected {:016x}",
            action, t, h, exp_hash
        );
    }
    let _ = fnv1a_64(&[0]);
}
