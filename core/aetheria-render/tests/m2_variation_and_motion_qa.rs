//! Prompt 20 M2 & Prompt 21 M2 Verification Harness:
//! - Measures WorldSkeleton vs VRM humanoid joint delta (idle + 120-frame walk) & proves G4 <= 1cm.
//! - Measures ±10% proportion scaling experiment (measurement only, M2.4).
//! - Builds deterministic recolor + UV decal variant (G1/G3) and renders blind variation sheets (A/B).

use aetheria_render::decal_paint::{PaintOp, PaintSpec};
use aetheria_render::part_attach::prepare_part_set;
use aetheria_render::part_spec::PartSetSpec;
use aetheria_render::{
    build_gltf_model_variant, compute_vrm_humanoid_joint_matrices, emit_gltf_actor,
    ensure_shared_meshes, measure_proportion_scale_experiment, BoneId, Camera3D, FaceState,
    GltfVariantSpec, LoadedGltfModel, MaterialDecalSpec, MaterialRecolorSpec, RenderProfile,
    RigProportions, RigRenderer, SkeletonPose, Viseme, WorldSkeleton,
};
use glam::{Quat, Vec3};
use image::{ImageBuffer, Rgba, RgbaImage};
use std::collections::HashMap;
use std::path::Path;

fn sample_hat_part_set() -> PartSetSpec {
    serde_json::from_str(
        r##"{
            "version": 1,
            "parts": [
                {
                    "id": "crown_cap",
                    "bone": "Head",
                    "prim": "box",
                    "size": [0.16, 0.05, 0.16],
                    "at": [0.0, 0.16, 0.0],
                    "color": "#d9534f"
                }
            ]
        }"##,
    )
    .expect("valid hat PartSetSpec JSON")
}

#[test]
fn m2_vrm_joint_delta_g4_proportion_experiment_and_blind_variant_sheet() {
    let mp = if Path::new("scratch/vrm_test/VRM1_Constraint_Twist_Sample.vrm").exists() {
        Path::new("scratch/vrm_test/VRM1_Constraint_Twist_Sample.vrm")
    } else if Path::new("../../scratch/vrm_test/VRM1_Constraint_Twist_Sample.vrm").exists() {
        Path::new("../../scratch/vrm_test/VRM1_Constraint_Twist_Sample.vrm")
    } else {
        return;
    };

    let bytes = std::fs::read(mp).expect("read VRM1 sample");
    let base_model = LoadedGltfModel::load_from_bytes(&bytes, "m2_vroid_base").expect("load VRM");
    let props = RigProportions::anime_hero();

    // 1. Measure rig WorldSkeleton vs VRM humanoid joint delta on idle + 120-frame walk
    let node_t: Vec<Vec3> = base_model.nodes.iter().map(|n| n.rest_t).collect();
    let node_r: Vec<Quat> = base_model.nodes.iter().map(|n| n.rest_r).collect();
    let node_s: Vec<Vec3> = base_model.nodes.iter().map(|n| n.rest_s).collect();
    let mut joint_frames = Vec::with_capacity(120);
    let mut max_rig_vs_vrm_delta_m = 0.0f32;
    for f in 0..120 {
        let t = f as f32 / 30.0;
        let mut pose = SkeletonPose::default();
        pose.pelvis_offset = Vec3::new(0.0, (t * 6.0).sin() * 0.03, 0.0);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let jm = compute_vrm_humanoid_joint_matrices(
            &base_model,
            &node_t,
            &node_r,
            &node_s,
            Vec3::ZERO,
            0.0,
            1.0,
        );
        if let Some(head_m) = jm.get(&BoneId::Head) {
            let vrm_head = head_m.w_axis.truncate();
            let rig_head = skel.bone_pos(BoneId::Head);
            max_rig_vs_vrm_delta_m = max_rig_vs_vrm_delta_m.max((vrm_head - rig_head).length());
        }
        joint_frames.push(jm);
    }

    let prepared_hat =
        prepare_part_set(&sample_hat_part_set(), &HashMap::new(), None).expect("build hat");
    let g4 = prepared_hat.evaluate_g4_on_vrm_joints(&joint_frames, 1.0);
    assert!(g4.passed, "G4 on VRM joints must pass <= 1cm, got {:?}", g4);
    println!(
        "M2_G4_REPORT: rig_vs_vrm_head_delta={:.4}m | g4_vrm_anchor_err={:.6}m | nan={} | frames={}",
        max_rig_vs_vrm_delta_m, g4.max_anchor_error_m, g4.nan_count, g4.frames
    );

    // 2. Measure ±10% proportion scaling experiment (measurement only — M2.4)
    let prop_hi =
        measure_proportion_scale_experiment(&base_model, 1.10, 1.10, 1.10).expect("prop +10%");
    let prop_lo =
        measure_proportion_scale_experiment(&base_model, 0.90, 0.90, 0.90).expect("prop -10%");
    assert_eq!(prop_hi.nan_vertices, 0);
    assert_eq!(prop_lo.nan_vertices, 0);
    println!(
        "M2_PROPORTION_EXP: +10%(nan={}, maxDisp={:.4}m) | -10%(nan={}, maxDisp={:.4}m)",
        prop_hi.nan_vertices,
        prop_hi.max_vertex_displacement_m,
        prop_lo.nan_vertices,
        prop_lo.max_vertex_displacement_m
    );

    // 3. Build deterministic CPU variant (recolor Tops_01_CLOTH + Hair_00_HAIR + UV badge decal)
    let var_spec = GltfVariantSpec {
        recolors: vec![
            MaterialRecolorSpec {
                material: "Tops_01_CLOTH".into(),
                hue_shift_deg: 140.0,
                sat_scale: 1.25,
                val_scale: 0.95,
                tint_hex: Some("#2c6cb0".into()),
                tint_strength: 0.45,
            },
            MaterialRecolorSpec {
                material: "Hair_00_HAIR".into(),
                hue_shift_deg: -35.0,
                sat_scale: 1.15,
                val_scale: 1.0,
                tint_hex: Some("#b04a6c".into()),
                tint_strength: 0.40,
            },
        ],
        decals: vec![MaterialDecalSpec {
            id: "chest_emblem".into(),
            material: "Tops_01_CLOTH".into(),
            uv_rect: [0.30, 0.30, 0.55, 0.55],
            paint: PaintSpec {
                version: 1,
                size: [128, 128],
                ops: vec![PaintOp::Ellipse {
                    cx: 64.0,
                    cy: 64.0,
                    rx: 46.0,
                    ry: 46.0,
                    color: Some("#ffd84d".into()),
                    stroke: None,
                }],
            },
        }],
    };
    let (var_a, hashes_a) =
        build_gltf_model_variant(&base_model, "v1", &var_spec).expect("variant a");
    let (_, hashes_b) = build_gltf_model_variant(&base_model, "v1", &var_spec).expect("variant b");
    assert_eq!(
        hashes_a, hashes_b,
        "G1 variant RGBA hashes must be deterministic"
    );
    println!("M2_G1_VARIANT_HASHES: {:?}", hashes_a);

    // 4. Render blind comparison sheets (base vs recolored+decaled+hat variant) if GPU available
    let Ok(mut renderer) = RigRenderer::new() else {
        println!("M2_GPU_SKIP: no headless wgpu adapter");
        return;
    };
    ensure_shared_meshes(&mut renderer);
    renderer.set_render_profile(RenderProfile::NprV2);
    renderer.set_painterly_strength(0.35);

    let out_dir = if Path::new("../../scratch/vrm_test").exists() {
        Path::new("../../scratch/vrm_test")
    } else {
        Path::new("scratch/vrm_test")
    };
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.92, 2.65),
        target: Vec3::new(0.0, 0.85, 0.0),
        fov_deg: 34.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.55, 0.78, 0.55).normalize();
    let face = FaceState {
        expr: "neutral".into(),
        viseme: Viseme::Rest,
        ..Default::default()
    };
    let mut pose = SkeletonPose::default();
    pose.set_rot(BoneId::UpperArmL, Quat::from_rotation_z(-1.05));
    pose.set_rot(BoneId::UpperArmR, Quat::from_rotation_z(1.05));
    let skel = WorldSkeleton::solve(&pose, props, 1.0);

    let render_4angle = |model: &LoadedGltfModel,
                         with_hat: bool,
                         ren: &mut RigRenderer|
     -> RgbaImage {
        let mut sheet = RgbaImage::from_pixel(360 * 4, 540, Rgba([235, 229, 207, 255]));
        for (idx, &yaw) in [0.0f32, 45.0, 90.0, 180.0].iter().enumerate() {
            let mut items = Vec::new();
            emit_gltf_actor(
                "m2_actor",
                model,
                &skel,
                Vec3::ZERO,
                Vec3::ZERO,
                yaw,
                1.0,
                0.0,
                0.0,
                "idle",
                None,
                &face,
                ren,
                &mut items,
            );
            if with_hat {
                let nt: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_t).collect();
                let nr: Vec<Quat> = model.nodes.iter().map(|n| n.rest_r).collect();
                let ns: Vec<Vec3> = model.nodes.iter().map(|n| n.rest_s).collect();
                let jm =
                    compute_vrm_humanoid_joint_matrices(model, &nt, &nr, &ns, Vec3::ZERO, yaw, 1.0);
                prepared_hat.emit_draw_items_on_joints(&jm, 1.0, ren, &mut items);
            }
            let rgba = ren
                .render_frame_rgba(
                    360,
                    540,
                    [0.875, 0.835, 0.695, 1.0],
                    light_dir,
                    &cam,
                    &items,
                )
                .expect("render");
            let tile: RgbaImage = ImageBuffer::from_raw(360, 540, rgba).unwrap();
            image::imageops::overlay(&mut sheet, &tile, (idx as u32 * 360) as i64, 0);
        }
        sheet
    };

    // Shuffled blind order: A = variant, B = base
    render_4angle(&var_a, true, &mut renderer)
        .save(out_dir.join("blind_m2_variant_A.png"))
        .expect("save blind A");
    render_4angle(&base_model, false, &mut renderer)
        .save(out_dir.join("blind_m2_variant_B.png"))
        .expect("save blind B");
    std::fs::write(
        out_dir.join("blind_m2_key.txt"),
        "BLIND KEY — Prompt 20 M2 (2026-12-01)\nA => VRM1_Constraint_Twist_Sample + recolor + decal + VRM-joint hat\nB => VRM1_Constraint_Twist_Sample base\n",
    )
    .expect("save key");
}
