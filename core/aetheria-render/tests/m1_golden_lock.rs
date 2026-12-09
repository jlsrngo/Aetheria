//! Golden snapshot capture & lock for:
//! - Prompt 20 M1 G6: `Seed-san.vrm` skinned vertex position hashes across 6 frames x 2 actions (`idle`, `joy_dance`).

use aetheria_render::part_attach::fnv1a_64;
use aetheria_render::{
    FaceState, LoadedGltfModel, RigProportions, SkeletonPose, Viseme, WorldSkeleton,
};
use glam::{Quat, Vec3};
use std::path::Path;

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
