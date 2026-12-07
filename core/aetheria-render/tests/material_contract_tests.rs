use aetheria_render::auto_weight::AutoWeightMode;
use aetheria_render::gltf_model::LoadedGltfModel;
use aetheria_render::mesh::{box_mesh, uv_sphere, MeshData, Vertex};
use aetheria_render::renderer::{
    DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace,
};
use aetheria_render::rigged_glb::{export_rigged_character_glb_textured, RiggedGlbPart};
use aetheria_render::skeleton::{SkeletonPose, WorldSkeleton};
use aetheria_render::{encode_rgba_png, Camera3D};
use glam::Vec3;
use serde_json::Value;
use std::fs;

fn parse_glb_json(glb: &[u8]) -> Value {
    let jlen = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + jlen]).expect("valid gltf json")
}

fn solid_png(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
    let mut raw = vec![0u8; (w * h * 4) as usize];
    for c in raw.chunks_exact_mut(4) {
        c.copy_from_slice(&px);
    }
    encode_rgba_png(w, h, raw).expect("encode png")
}

#[test]
fn g5a_and_g5b_glb_contract_roundtrip_and_channel_readers() {
    // G5a: export multi-channel GLB & reload via LoadedGltfModel
    let mesh = box_mesh([0.2, 0.25, 0.15]);
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
    let albedo = solid_png(8, 8, [180, 140, 110, 255]);
    let normal = solid_png(8, 8, [160, 128, 220, 255]);
    let orm = solid_png(8, 8, [200, 150, 220, 255]);
    let emissive = solid_png(8, 8, [255, 80, 20, 255]);

    let glb = export_rigged_character_glb_textured(
        &[RiggedGlbPart {
            name: "contract_part",
            mesh: &mesh,
            base_color_rgba: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.2,
            roughness: 0.6,
            primary_bone: Some("SpineUpper"),
            emissive_rgb: [1.0, 0.5, 0.2],
            projected: false,
            back_uv: None,
            part_texture_png: Some(&albedo),
            normal_texture_png: Some(&normal),
            orm_texture_png: Some(&orm),
            emissive_texture_png: Some(&emissive),
            height_texture_png: None,
            ao_texture_png: None,
            opacity_texture_png: None,
            alpha_cutoff: None,
            alpha_blend: false,
            double_sided: false,
            normal_scale: 1.0,
            ao_strength: 1.0,
            allowed_bones: None,
            mtoon: None,
        }],
        &skel,
        AutoWeightMode::GeodesicVoxel,
        None,
    )
    .expect("export multi-channel glb");

    let j = parse_glb_json(&glb);
    let mat = &j["materials"][0];
    assert!(
        mat.get("normalTexture").is_some(),
        "missing normalTexture in GLB"
    );
    assert!(
        mat.get("occlusionTexture").is_some(),
        "missing occlusionTexture in GLB"
    );
    assert!(
        mat.pointer("/pbrMetallicRoughness/metallicRoughnessTexture")
            .is_some(),
        "missing metallicRoughnessTexture in GLB"
    );
    assert!(
        mat.get("emissiveTexture").is_some(),
        "missing emissiveTexture in GLB"
    );
    assert_eq!(
        mat.pointer("/occlusionTexture/index"),
        mat.pointer("/pbrMetallicRoughness/metallicRoughnessTexture/index"),
        "occlusionTexture and metallicRoughnessTexture must share one ORM texture index"
    );
    assert!(
        j["meshes"][0]["primitives"][0]["attributes"]
            .get("TANGENT")
            .is_some(),
        "missing TANGENT attribute on primitive"
    );

    let model =
        LoadedGltfModel::load_from_bytes(&glb, "g5a_test").expect("reload multi-channel glb");
    let prim = &model.meshes[0].primitives[0];
    assert_eq!(prim.tangents.len(), prim.positions.len());
    assert!(
        prim.texture_idx.is_some(),
        "loader dropped baseColorTexture"
    );
    assert!(
        prim.normal_texture_idx.is_some(),
        "loader dropped normalTexture"
    );
    assert!(
        prim.metallic_roughness_texture_idx.is_some(),
        "loader dropped metallicRoughnessTexture"
    );
    assert!(
        prim.occlusion_texture_idx.is_some(),
        "loader dropped occlusionTexture"
    );
    assert!(
        prim.emissive_texture_idx.is_some(),
        "loader dropped emissiveTexture"
    );

    // G5b: verify every produced channel has active readers across exporter, loader, actor, and both shaders
    let exporter = fs::read_to_string("src/rigged_glb.rs").expect("read rigged_glb.rs");
    let loader = fs::read_to_string("src/gltf_model.rs").expect("read gltf_model.rs");
    let actor = fs::read_to_string("src/gltf_actor.rs").expect("read gltf_actor.rs");
    let toon = fs::read_to_string("src/shaders/toon.wgsl").expect("read toon.wgsl");
    let gbuf = fs::read_to_string("src/shaders/toon_gbuffer.wgsl").expect("read toon_gbuffer.wgsl");

    for token in [
        "normalTexture",
        "metallicRoughnessTexture",
        "occlusionTexture",
        "emissiveTexture",
        "TANGENT",
    ] {
        assert!(exporter.contains(token), "exporter missing {token}");
    }
    for token in [
        "normal_texture",
        "metallic_roughness_texture",
        "occlusion_texture",
        "emissive_texture",
        "read_tangents",
    ] {
        assert!(loader.contains(token), "loader missing {token}");
    }
    for token in [
        "normal_texture_key",
        "orm_texture_key",
        "emissive_texture_key",
        "TextureColorSpace::Srgb",
        "TextureColorSpace::Linear",
    ] {
        assert!(actor.contains(token), "actor missing {token}");
    }
    for shader in [&toon, &gbuf] {
        for token in [
            "normal_tex",
            "orm_tex",
            "emissive_tex",
            "orm_ao",
            "orm_rough",
            "orm_metal",
            "world_tangent",
        ] {
            assert!(
                shader.contains(token),
                "shader missing active reader {token}"
            );
        }
    }
}

fn masked_mean_luma(rgba: &[u8], bg: [u8; 3]) -> (f32, usize, f32, f32) {
    let w = (rgba.len() / 4) as f32;
    let dim = (w.sqrt().round() as usize).max(1);
    let mut sum = 0.0f64;
    let mut left_sum = 0.0f64;
    let mut right_sum = 0.0f64;
    let mut count = 0usize;
    let mut left_cnt = 0usize;
    let mut right_cnt = 0usize;
    for (idx, px) in rgba.chunks_exact(4).enumerate() {
        let diff = (px[0] as i32 - bg[0] as i32).abs()
            + (px[1] as i32 - bg[1] as i32).abs()
            + (px[2] as i32 - bg[2] as i32).abs();
        if diff > 12 {
            let luma = 0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64;
            sum += luma;
            count += 1;
            let x = idx % dim;
            if x < dim / 2 {
                left_sum += luma;
                left_cnt += 1;
            } else {
                right_sum += luma;
                right_cnt += 1;
            }
        }
    }
    (
        if count > 0 {
            (sum / count as f64) as f32
        } else {
            0.0
        },
        count,
        if left_cnt > 0 {
            (left_sum / left_cnt as f64) as f32
        } else {
            0.0
        },
        if right_cnt > 0 {
            (right_sum / right_cnt as f64) as f32
        } else {
            0.0
        },
    )
}

#[test]
fn g5c_and_g6_gpu_color_space_and_differential_normal_and_ao() {
    let Ok(mut renderer) = RigRenderer::new() else {
        eprintln!("G6 skipped: no GPU adapter available");
        return;
    };
    renderer.set_render_profile(RenderProfile::NprV2);

    // G5c: verify texture color spaces
    let tex_albedo = vec![200u8; 64];
    let tex_data = vec![128u8; 64];
    renderer.upload_rgba_texture_with_space(10, 4, 4, &tex_albedo, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(11, 4, 4, &tex_albedo, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(12, 4, 4, &tex_data, TextureColorSpace::Linear);
    renderer.upload_rgba_texture_with_space(13, 4, 4, &tex_data, TextureColorSpace::Linear);
    assert_eq!(
        renderer.texture_format(10),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    assert_eq!(
        renderer.texture_format(11),
        Some(wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    assert_eq!(
        renderer.texture_format(12),
        Some(wgpu::TextureFormat::Rgba8Unorm)
    );
    assert_eq!(
        renderer.texture_format(13),
        Some(wgpu::TextureFormat::Rgba8Unorm)
    );

    // Shape 1: front-facing planar quad + Sphere; compare with vs without Normal Map under +X grazing light
    let quad = MeshData {
        vertices: vec![
            Vertex {
                pos: [-0.5, -0.5, 0.0],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [0.5, -0.5, 0.0],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [1.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [0.5, 0.5, 0.0],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [-0.5, 0.5, 0.0],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let sphere = uv_sphere(0.45, 20, 28);
    renderer.upload_mesh(100, &quad);
    renderer.upload_mesh(101, &sphere);

    let size = 64u32;
    let mut flat_gray = vec![0u8; (size * size * 4) as usize];
    let mut normal_rgba = vec![0u8; (size * size * 4) as usize];
    let mut orm_occluded = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            flat_gray[idx..idx + 4].copy_from_slice(&[190, 190, 190, 255]);
            // Left half tilts normal toward -X (dark under +X light), right half tilts toward +X (bright under +X light)
            let nx: f32 = if x < size / 2 { -0.82 } else { 0.82 };
            let nz = (1.0 - nx * nx).sqrt();
            normal_rgba[idx] = ((nx * 0.5 + 0.5) * 255.0).round() as u8;
            normal_rgba[idx + 1] = 128;
            normal_rgba[idx + 2] = ((nz * 0.5 + 0.5) * 255.0).round() as u8;
            normal_rgba[idx + 3] = 255;

            // ORM: strong occlusion R=20 across texture, roughness=200, metal=0
            orm_occluded[idx] = 20;
            orm_occluded[idx + 1] = 200;
            orm_occluded[idx + 2] = 0;
            orm_occluded[idx + 3] = 255;
        }
    }
    renderer.upload_rgba_texture_with_space(200, size, size, &flat_gray, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(
        201,
        size,
        size,
        &normal_rgba,
        TextureColorSpace::Linear,
    );
    renderer.upload_rgba_texture_with_space(
        202,
        size,
        size,
        &orm_occluded,
        TextureColorSpace::Linear,
    );

    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 2.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let bg = [0.05, 0.06, 0.08, 1.0];
    let bg_u8 = [13u8, 15, 20];
    let light_dir = Vec3::new(0.95, 0.10, 0.25).normalize();

    for (shape_idx, mesh_key) in [100u64, 101u64].into_iter().enumerate() {
        let base_item = DrawItem {
            mesh_key,
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [0.35, 0.35, 0.40, 1.0],
            kind: DrawKind::MToonNoOutline,
            texture_key: Some(200),
            ..Default::default()
        };
        let norm_item = DrawItem {
            normal_texture_key: Some(201),
            normal_scale: 1.0,
            ..base_item.clone()
        };
        let ao_item = DrawItem {
            orm_texture_key: Some(202),
            ao_strength: 1.0,
            ..base_item.clone()
        };

        let img_base = renderer
            .render_frame_rgba(128, 128, bg, light_dir, &cam, &[base_item])
            .expect("render base");
        let img_norm = renderer
            .render_frame_rgba(128, 128, bg, light_dir, &cam, &[norm_item])
            .expect("render normal");
        let img_ao = renderer
            .render_frame_rgba(128, 128, bg, light_dir, &cam, &[ao_item])
            .expect("render ao");

        let mut diff_norm_sum = 0.0f64;
        let mut diff_norm_cnt = 0usize;
        for (a, b) in img_base.chunks_exact(4).zip(img_norm.chunks_exact(4)) {
            let masked = (a[0] as i32 - bg_u8[0] as i32).abs()
                + (a[1] as i32 - bg_u8[1] as i32).abs()
                + (a[2] as i32 - bg_u8[2] as i32).abs()
                > 12;
            if masked {
                diff_norm_sum += ((a[0] as f64 - b[0] as f64).abs()
                    + (a[1] as f64 - b[1] as f64).abs()
                    + (a[2] as f64 - b[2] as f64).abs())
                    / 3.0;
                diff_norm_cnt += 1;
            }
        }
        let mean_norm_delta = diff_norm_sum / diff_norm_cnt.max(1) as f64;
        assert!(
            mean_norm_delta > 8.0,
            "G6 shape #{shape_idx}: normal map produced insufficient pixel delta ({mean_norm_delta:.2})"
        );

        let (base_luma, _, _, _) = masked_mean_luma(&img_base, bg_u8);
        let (_, _, norm_left, norm_right) = masked_mean_luma(&img_norm, bg_u8);
        assert!(
            norm_right > norm_left + 15.0,
            "G6 shape #{shape_idx}: +X lit normal half ({norm_right:.1}) should be brighter than -X half ({norm_left:.1})"
        );

        let (ao_luma, _, _, _) = masked_mean_luma(&img_ao, bg_u8);
        assert!(
            ao_luma < base_luma * 0.70,
            "G6 shape #{shape_idx}: AO map must darken surface cleanly (base={base_luma:.1}, ao={ao_luma:.1})"
        );
    }
}

#[test]
fn extended_material_bundle_roundtrip_preserves_g5a_and_aux_maps() {
    let mesh = box_mesh([0.2, 0.25, 0.15]);
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
    let albedo = solid_png(8, 8, [180, 140, 110, 255]);
    let normal = solid_png(8, 8, [128, 128, 255, 255]);
    let orm = solid_png(8, 8, [200, 150, 220, 255]);
    let height = solid_png(8, 8, [180, 180, 180, 255]);
    let ao = solid_png(8, 8, [190, 190, 190, 255]);
    let opacity = solid_png(8, 8, [255, 255, 255, 255]);

    let glb = export_rigged_character_glb_textured(
        &[RiggedGlbPart {
            name: "extended_part",
            mesh: &mesh,
            base_color_rgba: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.4,
            roughness: 0.5,
            primary_bone: Some("SpineUpper"),
            emissive_rgb: [0.0, 0.0, 0.0],
            projected: false,
            back_uv: None,
            part_texture_png: Some(&albedo),
            normal_texture_png: Some(&normal),
            orm_texture_png: Some(&orm),
            emissive_texture_png: None,
            height_texture_png: Some(&height),
            ao_texture_png: Some(&ao),
            opacity_texture_png: Some(&opacity),
            alpha_cutoff: Some(0.35),
            alpha_blend: false,
            double_sided: true,
            normal_scale: 1.0,
            ao_strength: 1.0,
            allowed_bones: None,
            mtoon: Some(aetheria_render::rigged_glb::RiggedMToonSpec {
                shade_color: [0.8, 0.7, 0.75],
                shading_shift: 0.0,
                shading_toony: 0.9,
                rim_color: [1.0, 1.0, 1.0],
                rim_power: 3.0,
                rim_lift: 0.0,
                outline_width: 0.002,
                shade_exact: true,
                surface_mode: 2,
            }),
        }],
        &skel,
        AutoWeightMode::GeodesicVoxel,
        None,
    )
    .expect("export extended glb");

    let j = parse_glb_json(&glb);
    let mat = &j["materials"][0];
    assert_eq!(mat["alphaMode"], "MASK");
    assert_eq!(mat["doubleSided"], true);
    assert_ne!(
        mat.pointer("/occlusionTexture/index"),
        mat.pointer("/pbrMetallicRoughness/metallicRoughnessTexture/index"),
        "standalone ao_texture_png must bind separately from ORM"
    );

    let model = LoadedGltfModel::load_from_bytes(&glb, "ext_test").expect("reload extended glb");
    let prim = &model.meshes[0].primitives[0];
    assert!(prim.alpha_cutout);
    assert!((prim.alpha_cutoff - 0.35).abs() < 1e-4);
    assert!(prim.double_sided);
    assert!(prim.height_texture_idx.is_some());
    assert!(prim.opacity_texture_idx.is_some());
    assert_eq!(prim.surface_mode, 2);
}
