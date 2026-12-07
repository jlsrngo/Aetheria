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

#[test]
fn gpu_contract_fixes_double_sided_alpha_cutoff_height_surface_mode_and_opacity() {
    use aetheria_render::face_atlas::FaceState;
    use aetheria_render::gltf_actor::emit_gltf_actor;

    let mut renderer = RigRenderer::new().expect("headless wgpu renderer");
    let bg = [0.05f32, 0.06, 0.08, 1.0];
    let bg_u8 = [13u8, 15, 20];
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 2.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.65, 0.25, 0.70).normalize();

    let count_non_bg = |img: &[u8]| -> usize {
        img.chunks_exact(4)
            .filter(|px| {
                (px[0] as i32 - bg_u8[0] as i32).abs()
                    + (px[1] as i32 - bg_u8[1] as i32).abs()
                    + (px[2] as i32 - bg_u8[2] as i32).abs()
                    > 12
            })
            .count()
    };
    let mean_diff = |a: &[u8], b: &[u8]| -> f64 {
        let mut sum = 0.0f64;
        for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
            sum += ((pa[0] as f64 - pb[0] as f64).abs()
                + (pa[1] as f64 - pb[1] as f64).abs()
                + (pa[2] as f64 - pb[2] as f64).abs())
                / 3.0;
        }
        sum / (a.len() / 4).max(1) as f64
    };

    // 1. double_sided backface culling (NprV2 + NprV3)
    let back_quad = MeshData {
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
        // Reversed winding so faces point away from camera (+Z)
        indices: vec![0, 2, 1, 0, 3, 2],
    };
    let front_quad_tiled = MeshData {
        vertices: vec![
            Vertex {
                uv: [0.0, 2.0],
                ..back_quad.vertices[0]
            },
            Vertex {
                uv: [2.0, 2.0],
                ..back_quad.vertices[1]
            },
            Vertex {
                uv: [2.0, 0.0],
                ..back_quad.vertices[2]
            },
            Vertex {
                uv: [0.0, 0.0],
                ..back_quad.vertices[3]
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    renderer.upload_mesh(300, &back_quad);
    renderer.upload_mesh(301, &front_quad_tiled);
    renderer.upload_mesh(302, &uv_sphere(0.45, 20, 28));

    for profile in [RenderProfile::NprV2, RenderProfile::NprV3] {
        renderer.set_render_profile(profile);
        let culled = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                light_dir,
                &cam,
                &[DrawItem {
                    mesh_key: 300,
                    kind: DrawKind::MToonNoOutline,
                    base_color: [0.9, 0.3, 0.25, 1.0],
                    double_sided: false,
                    ..Default::default()
                }],
            )
            .expect("render culled");
        assert_eq!(
            count_non_bg(&culled),
            0,
            "{profile:?}: single-sided back-facing mesh must be culled"
        );

        let drawn = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                light_dir,
                &cam,
                &[DrawItem {
                    mesh_key: 300,
                    kind: DrawKind::MToonNoOutline,
                    base_color: [0.9, 0.3, 0.25, 1.0],
                    double_sided: true,
                    ..Default::default()
                }],
            )
            .expect("render double sided");
        assert!(
            count_non_bg(&drawn) > 400,
            "{profile:?}: double_sided=true must render back-facing quad"
        );
    }

    // 2. alpha_cutoff=-1.0 (OPAQUE) vs 0.5 (MASK)
    let size = 64u32;
    let mut split_alpha = vec![0u8; (size * size * 4) as usize];
    let mut stripe_albedo = vec![0u8; (size * size * 4) as usize];
    let mut high_height = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            let a = if x < size / 2 { 20 } else { 240 };
            split_alpha[idx..idx + 4].copy_from_slice(&[230, 80, 60, a]);
            let c = if ((x / 8) + (y / 8)) % 2 == 0 {
                [230, 210, 180, 255]
            } else {
                [45, 75, 120, 255]
            };
            stripe_albedo[idx..idx + 4].copy_from_slice(&c);
            high_height[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    renderer.upload_rgba_texture_with_space(310, size, size, &split_alpha, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(311, size, size, &stripe_albedo, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(312, size, size, &high_height, TextureColorSpace::Linear);

    renderer.set_render_profile(RenderProfile::NprV2);
    let opaque_img = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 301,
                kind: DrawKind::MToonNoOutline,
                texture_key: Some(310),
                alpha_cutoff: -1.0,
                ..Default::default()
            }],
        )
        .expect("render opaque");
    let mask_img = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 301,
                kind: DrawKind::MToonNoOutline,
                texture_key: Some(310),
                alpha_cutoff: 0.5,
                ..Default::default()
            }],
        )
        .expect("render masked");
    let opaque_cnt = count_non_bg(&opaque_img);
    let mask_cnt = count_non_bg(&mask_img);
    assert!(
        opaque_cnt > mask_cnt + 200 && mask_cnt > 200,
        "alpha_cutoff=-1.0 ({opaque_cnt}) must keep low-alpha texels discarded at 0.5 ({mask_cnt})"
    );

    // 3. height parallax shifts UV under oblique view and preserves tiled UV > 1.0
    let oblique_cam = Camera3D {
        eye: Vec3::new(0.85, 0.35, 1.5),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let no_parallax = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &oblique_cam,
            &[DrawItem {
                mesh_key: 301,
                kind: DrawKind::MToonNoOutline,
                texture_key: Some(311),
                ..Default::default()
            }],
        )
        .expect("render flat");
    let with_parallax = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &oblique_cam,
            &[DrawItem {
                mesh_key: 301,
                kind: DrawKind::MToonNoOutline,
                texture_key: Some(311),
                height_texture_key: Some(312),
                height_scale: 0.04,
                ..Default::default()
            }],
        )
        .expect("render parallax");
    let parallax_delta = mean_diff(&no_parallax, &with_parallax);
    assert!(
        parallax_delta > 2.0,
        "height map parallax produced insufficient shift ({parallax_delta:.2})"
    );

    // 4. surface_mode (0 standard, 1 face_sdf, 2 hair anisotropic) yields distinct shading
    let white_raw = [255u8, 255, 255, 255].repeat(8 * 8);
    renderer.upload_rgba_texture_with_space(314, 8, 8, &white_raw, TextureColorSpace::Srgb);
    let mode_light = Vec3::new(0.55, 0.65, 0.52).normalize();
    let mut mode_imgs = Vec::new();
    for mode in [0u8, 1u8, 2u8] {
        let img = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                mode_light,
                &cam,
                &[DrawItem {
                    mesh_key: 302,
                    kind: DrawKind::MToonNoOutline,
                    texture_key: Some(314),
                    base_color: [0.85, 0.72, 0.65, 1.0],
                    shadow_color: [0.45, 0.35, 0.40, 1.0],
                    mtoon_params: [0.0, 0.9, 0.0, 1.0],
                    surface_mode: mode,
                    ..Default::default()
                }],
            )
            .expect("render surface mode");
        mode_imgs.push(img);
    }
    assert!(
        mean_diff(&mode_imgs[0], &mode_imgs[1]) > 0.25,
        "surface_mode=1 (face_sdf) must differ from standard shading"
    );
    assert!(
        mean_diff(&mode_imgs[0], &mode_imgs[2]) > 0.25,
        "surface_mode=2 (anisotropic) must differ from standard shading"
    );

    // 5. opacity_texture_idx compositing via export_rigged_character_glb_textured + emit_gltf_actor
    let box_geo = box_mesh([0.22, 0.28, 0.18]);
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
    let albedo_png = solid_png(8, 8, [220, 70, 60, 255]);
    let op_zero_png = solid_png(8, 8, [0, 0, 0, 255]);
    let op_full_png = solid_png(8, 8, [255, 255, 255, 255]);

    for (tag, op_png, expect_visible) in [
        ("op_zero", &op_zero_png, false),
        ("op_full", &op_full_png, true),
    ] {
        let glb = export_rigged_character_glb_textured(
            &[RiggedGlbPart {
                name: tag,
                mesh: &box_geo,
                base_color_rgba: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.8,
                primary_bone: Some("SpineUpper"),
                emissive_rgb: [0.0, 0.0, 0.0],
                projected: false,
                back_uv: None,
                part_texture_png: Some(&albedo_png),
                normal_texture_png: None,
                orm_texture_png: None,
                emissive_texture_png: None,
                height_texture_png: None,
                ao_texture_png: None,
                opacity_texture_png: Some(op_png),
                alpha_cutoff: Some(0.5),
                alpha_blend: false,
                double_sided: true,
                normal_scale: 1.0,
                ao_strength: 1.0,
                allowed_bones: None,
                mtoon: None,
            }],
            &skel,
            AutoWeightMode::GeodesicVoxel,
            None,
        )
        .expect("export opacity glb");
        let model = LoadedGltfModel::load_from_bytes(&glb, tag).expect("load opacity glb");
        let mut items = Vec::new();
        emit_gltf_actor(
            tag,
            &model,
            &skel,
            Vec3::ZERO,
            Vec3::ZERO,
            0.0,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &FaceState::default(),
            &mut renderer,
            &mut items,
        );
        assert!(
            items.iter().any(|it| it.alpha_cutoff > 0.4 && it.texture_key.is_some()),
            "{tag}: emit_gltf_actor should emit cutout textured DrawItem"
        );
        let box_cam = Camera3D {
            eye: Vec3::new(0.0, 0.75, 2.2),
            target: Vec3::new(0.0, 0.75, 0.0),
            up: Vec3::Y,
            fov_deg: 50.0,
            ..Default::default()
        };
        let rendered = renderer
            .render_frame_rgba(96, 96, bg, light_dir, &box_cam, &items)
            .expect("render opacity gltf");
        let vis = count_non_bg(&rendered);
        if expect_visible {
            assert!(vis > 150, "{tag}: full opacity should render box pixels (got {vis})");
        } else {
            assert_eq!(vis, 0, "{tag}: zero opacity should cutout entire box");
        }
    }

    // 6. FacePatch alpha blending in NprV3 G-buffer pass
    let semi_raw = vec![30u8, 230, 40, 128].repeat(64);
    renderer.upload_rgba_texture_with_space(313, 8, 8, &semi_raw, TextureColorSpace::Srgb);
    let solid_red_quad = MeshData {
        vertices: front_quad_tiled
            .vertices
            .iter()
            .map(|v| Vertex {
                pos: [v.pos[0], v.pos[1], -0.05],
                ..*v
            })
            .collect(),
        indices: front_quad_tiled.indices.clone(),
    };
    renderer.upload_mesh(303, &solid_red_quad);
    renderer.set_render_profile(RenderProfile::NprV3);
    let blended = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &cam,
            &[
                DrawItem {
                    mesh_key: 303,
                    kind: DrawKind::ToonNoOutline,
                    base_color: [0.95, 0.1, 0.1, 1.0],
                    shadow_color: [0.95, 0.1, 0.1, 1.0],
                    ..Default::default()
                },
                DrawItem {
                    mesh_key: 301,
                    kind: DrawKind::FacePatch,
                    texture_key: Some(313),
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    shadow_color: [1.0, 1.0, 1.0, 1.0],
                    ..Default::default()
                },
            ],
        )
        .expect("render nprv3 facepatch");
    let center = ((48 * 96 + 48) * 4) as usize;
    assert!(
        blended[center] > 70 && blended[center + 1] > 70,
        "NprV3 FacePatch should alpha-blend red bg with semi-transparent green (rgb={:?})",
        &blended[center..center + 3]
    );
}

#[test]
fn batch2c_alpha_blend_mtoon_and_explicit_scalar_pbr_factors_hold() {
    let mut renderer = RigRenderer::new().expect("headless wgpu renderer");
    let bg = [0.05f32, 0.06, 0.08, 1.0];
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 2.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.55, 0.65, 0.52).normalize();

    let front_quad = MeshData {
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
    let back_red_quad = MeshData {
        vertices: front_quad
            .vertices
            .iter()
            .map(|v| Vertex {
                pos: [v.pos[0], v.pos[1], -0.1],
                ..*v
            })
            .collect(),
        indices: front_quad.indices.clone(),
    };
    renderer.upload_mesh(400, &front_quad);
    renderer.upload_mesh(401, &back_red_quad);
    renderer.upload_mesh(402, &uv_sphere(0.45, 20, 28));

    let semi_blue = [40u8, 180, 230, 128].repeat(16);
    let tilted_normal = [210u8, 128, 200, 255].repeat(16);
    renderer.upload_rgba_texture_with_space(410, 4, 4, &semi_blue, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(411, 4, 4, &tilted_normal, TextureColorSpace::Normal);

    // 1. Alpha-blended MToon textured + untextured over red background in BOTH NprV2 and NprV3
    let center = ((48 * 96 + 48) * 4) as usize;
    for profile in [RenderProfile::NprV2, RenderProfile::NprV3] {
        renderer.set_render_profile(profile);
        let blended = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                light_dir,
                &cam,
                &[
                    DrawItem {
                        mesh_key: 401,
                        kind: DrawKind::ToonNoOutline,
                        base_color: [0.95, 0.08, 0.08, 1.0],
                        shadow_color: [0.95, 0.08, 0.08, 1.0],
                        ..Default::default()
                    },
                    DrawItem {
                        mesh_key: 400,
                        kind: DrawKind::MToonNoOutline,
                        texture_key: Some(410),
                        normal_texture_key: Some(411),
                        alpha_blend: true,
                        ..Default::default()
                    },
                ],
            )
            .expect("render alpha blend mtoon");
        assert!(
            blended[center] > 70 && blended[center + 2] > 70,
            "{profile:?}: alpha_blend MToon must blend over red bg (rgb={:?})",
            &blended[center..center + 3]
        );

        let untex_blend = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                light_dir,
                &cam,
                &[
                    DrawItem {
                        mesh_key: 401,
                        kind: DrawKind::ToonNoOutline,
                        base_color: [0.95, 0.08, 0.08, 1.0],
                        shadow_color: [0.95, 0.08, 0.08, 1.0],
                        ..Default::default()
                    },
                    DrawItem {
                        mesh_key: 400,
                        kind: DrawKind::MToonNoOutline,
                        base_color: [0.1, 0.2, 0.95, 0.5],
                        shadow_color: [0.1, 0.2, 0.95, 0.5],
                        alpha_blend: true,
                        ..Default::default()
                    },
                ],
            )
            .expect("render untextured alpha blend");
        assert!(
            untex_blend[center] > 70 && untex_blend[center + 2] > 70,
            "{profile:?}: untextured alpha_blend must blend cleanly (rgb={:?})",
            &untex_blend[center..center + 3]
        );
    }

    // 2. Explicit scalar PBR factors without ORM vs omitted glTF defaults
    renderer.set_render_profile(RenderProfile::NprV2);
    let img_default = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 402,
                kind: DrawKind::MToonNoOutline,
                base_color: [0.7, 0.72, 0.75, 1.0],
                pbr_factors: [1.0, 1.0, 0.0, 0.0], // has_scalar_pbr = 0.0
                ..Default::default()
            }],
        )
        .expect("default matte render");
    let img_shiny = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 402,
                kind: DrawKind::MToonNoOutline,
                base_color: [0.7, 0.72, 0.75, 1.0],
                pbr_factors: [0.15, 0.9, 0.0, 1.0], // explicit shiny metal without ORM
                ..Default::default()
            }],
        )
        .expect("scalar pbr shiny render");
    let diff_sum: f64 = img_default
        .chunks_exact(4)
        .zip(img_shiny.chunks_exact(4))
        .map(|(a, b)| {
            ((a[0] as f64 - b[0] as f64).abs()
                + (a[1] as f64 - b[1] as f64).abs()
                + (a[2] as f64 - b[2] as f64).abs())
                / 3.0
        })
        .sum();
    let mean_diff = diff_sum / (96.0 * 96.0);
    assert!(
        mean_diff > 0.25,
        "explicit scalar PBR metallic/roughness without ORM should add specular highlight (diff={mean_diff:.3})"
    );
}

#[test]
fn p0_shader_stage_and_pbr_contract_fixes_hold() {
    use aetheria_render::face_atlas::FaceState;
    use aetheria_render::gltf_actor::emit_gltf_actor;
    use aetheria_render::stage::load_static_glb_prop_mesh;
    use glam::Mat4;

    let mut renderer = RigRenderer::new().expect("headless wgpu renderer");
    let bg = [0.05f32, 0.06, 0.08, 1.0];
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 2.2),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 45.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.0, 0.0, 1.0);

    let mk_quad = |z: f32, rev: bool| MeshData {
        vertices: vec![
            Vertex {
                pos: [-0.6, -0.6, z],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [0.6, -0.6, z],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [1.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [0.6, 0.6, z],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [-0.6, 0.6, z],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ],
        indices: if rev {
            vec![0, 2, 1, 0, 3, 2]
        } else {
            vec![0, 1, 2, 0, 2, 3]
        },
    };

    // Receiver quad at z=-0.4, small caster quad at z=0.4
    let receiver = mk_quad(-0.4, false);
    let mut caster_rev = mk_quad(0.4, true);
    for v in &mut caster_rev.vertices {
        v.pos[0] *= 0.35;
        v.pos[1] *= 0.35;
    }
    renderer.upload_mesh(600, &receiver);
    renderer.upload_mesh(601, &caster_rev);

    // 1. F-02 double-sided shadow + F-01 backface normal flip in both NprV2 and NprV3
    for profile in [RenderProfile::NprV2, RenderProfile::NprV3] {
        renderer.set_render_profile(profile);
        let unlit_back = renderer
            .render_frame_rgba(
                96,
                96,
                bg,
                light_dir,
                &cam,
                &[DrawItem {
                    mesh_key: 601,
                    kind: DrawKind::MToonNoOutline,
                    base_color: [0.9, 0.85, 0.8, 1.0],
                    shadow_color: [0.2, 0.15, 0.2, 1.0],
                    double_sided: true,
                    ..Default::default()
                }],
            )
            .expect("backface front_facing render");
        let c = (48 * 96 + 48) * 4;
        // Backface winding had +Z normal, camera & light are at +Z, so front_facing==false must flip to -Z (dark shadow color)
        assert!(
            unlit_back[c] < 130,
            "{profile:?}: F-01 backface normal must flip toward -Z away from +Z light (r={})",
            unlit_back[c]
        );
    }

    // F-04 cutout shadow + F-06 untextured MASK discard & OPAQUE alpha
    let mut half_cutout = vec![0u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let a = if x < 16 { 0 } else { 255 };
            let i = (y * 32 + x) * 4;
            half_cutout[i..i + 4].copy_from_slice(&[240, 240, 240, a]);
        }
    }
    let dark_tex = [20u8, 20, 20, 255].repeat(16);
    renderer.upload_rgba_texture_with_space(610, 32, 32, &half_cutout, TextureColorSpace::Srgb);
    renderer.upload_rgba_texture_with_space(611, 4, 4, &dark_tex, TextureColorSpace::Srgb);
    renderer.set_render_profile(RenderProfile::NprV2);

    // F-06 untextured MASK must discard when base_color.a < alpha_cutoff
    let untex_mask_discard = renderer
        .render_frame_rgba(
            64,
            64,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 600,
                kind: DrawKind::ToonNoOutline,
                base_color: [0.9, 0.2, 0.2, 0.2],
                alpha_cutoff: 0.5,
                ..Default::default()
            }],
        )
        .expect("untex mask discard");
    let c64 = (32 * 64 + 32) * 4;
    assert_eq!(untex_mask_discard[c64 + 3], 255);
    assert!(untex_mask_discard[c64] < 40, "F-06 untex MASK low alpha must discard to bg");

    // F-04 MASK caster casts shadow only on right side (opaque half), leaving left side (alpha=0) bright!
    // Also F-02: reverse-wound double_sided caster casts shadow onto receiver when angled light hits it.
    let mut big_caster = mk_quad(0.4, false);
    for v in &mut big_caster.vertices {
        v.pos[0] *= 0.7;
        v.pos[1] *= 0.7;
    }
    renderer.upload_mesh(602, &big_caster);
    let angled_light = Vec3::new(0.70, 0.0, 0.71).normalize();
    let mask_shadow = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            angled_light,
            &cam,
            &[
                DrawItem {
                    mesh_key: 600,
                    model: Mat4::from_scale(Vec3::new(3.0, 3.0, 1.0)),
                    kind: DrawKind::ToonNoOutline,
                    base_color: [0.95, 0.95, 0.95, 1.0],
                    shadow_color: [0.15, 0.15, 0.2, 1.0],
                    ..Default::default()
                },
                DrawItem {
                    mesh_key: 602,
                    model: Mat4::from_translation(Vec3::new(0.8, 0.0, 0.0)),
                    kind: DrawKind::MToonNoOutline,
                    texture_key: Some(610),
                    alpha_cutoff: 0.5,
                    ..Default::default()
                },
            ],
        )
        .expect("cutout shadow render");
    let lit_left = mask_shadow[(48 * 96 + 38) * 4];
    let shadowed_right = mask_shadow[(48 * 96 + 58) * 4];
    assert!(
        lit_left > shadowed_right + 30,
        "F-04 MASK cutout must let light pass through alpha=0 left half (lit={lit_left}, shad={shadowed_right})"
    );

    let ds_shadow = renderer
        .render_frame_rgba(
            96,
            96,
            bg,
            angled_light,
            &cam,
            &[
                DrawItem {
                    mesh_key: 600,
                    model: Mat4::from_scale(Vec3::new(3.0, 3.0, 1.0)),
                    kind: DrawKind::ToonNoOutline,
                    base_color: [0.95, 0.95, 0.95, 1.0],
                    shadow_color: [0.15, 0.15, 0.2, 1.0],
                    ..Default::default()
                },
                DrawItem {
                    mesh_key: 601,
                    model: Mat4::from_translation(Vec3::new(0.8, 0.0, 0.0)),
                    kind: DrawKind::MToonNoOutline,
                    double_sided: true,
                    ..Default::default()
                },
            ],
        )
        .expect("double sided shadow render");
    let center_ds_shadow = ds_shadow[(48 * 96 + 48) * 4];
    assert!(
        center_ds_shadow < lit_left.saturating_sub(25),
        "F-02 double_sided reverse-wound caster must cast shadow onto receiver (center={center_ds_shadow}, lit={lit_left})"
    );

    // F-23 uniform emissive_factor on textured quad without emissive_texture
    let emissive_img = renderer
        .render_frame_rgba(
            64,
            64,
            bg,
            light_dir,
            &cam,
            &[DrawItem {
                mesh_key: 600,
                kind: DrawKind::MToonNoOutline,
                texture_key: Some(611),
                emissive_factor: [0.0, 0.9, 0.0],
                ..Default::default()
            }],
        )
        .expect("F-23 emissive textured");
    assert!(
        emissive_img[c64 + 1] > 140 && emissive_img[c64] < 60,
        "F-23 uniform emissive_factor must light textured quad green: {:?}",
        &emissive_img[c64..c64 + 4]
    );

    // F-22 rigged_glb writes linear baseColorFactor and LoadedGltfModel decodes back to sRGB
    let box_geo = box_mesh([0.2, 0.2, 0.2]);
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
    let srgb_in = [0.50, 0.25, 0.10, 1.0];
    let glb_lin = export_rigged_character_glb_textured(
        &[RiggedGlbPart {
            name: "srgb_part",
            mesh: &box_geo,
            base_color_rgba: srgb_in,
            metallic: 0.1,
            roughness: 0.6,
            primary_bone: Some("SpineUpper"),
            emissive_rgb: [0.0; 3],
            projected: false,
            back_uv: None,
            part_texture_png: None,
            normal_texture_png: None,
            orm_texture_png: None,
            emissive_texture_png: None,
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
    .expect("F-22 glb export");
    let j = parse_glb_json(&glb_lin);
    let bcf0 = j["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"][0]
        .as_f64()
        .unwrap();
    assert!(
        (bcf0 - 0.214).abs() < 0.02,
        "F-22 glTF baseColorFactor must be linear (~0.214), got {bcf0}"
    );
    let reloaded = LoadedGltfModel::load_from_bytes(&glb_lin, "f22_check").expect("F-22 reload");
    assert!(
        (reloaded.meshes[0].primitives[0].base_color[0] - srgb_in[0]).abs() < 0.02,
        "F-22 loader must recover Display sRGB ({:.3}), got {:.3}",
        srgb_in[0],
        reloaded.meshes[0].primitives[0].base_color[0]
    );

    // F-20 + F-13 synthetic GLB with occlusion-only + rotated non-uniform scale node
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let tangents: [f32; 12] = [1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0];
    let indices: [u16; 3] = [0, 1, 2];
    let occ_png = solid_png(2, 2, [200, 200, 200, 255]);
    let mut bin = Vec::new();
    let p_off = bin.len();
    for v in positions {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let n_off = bin.len();
    for v in normals {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let u_off = bin.len();
    for v in uvs {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let t_off = bin.len();
    for v in tangents {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let i_off = bin.len();
    for idx in indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let img_off = bin.len();
    bin.extend_from_slice(&occ_png);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let gltf_json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{
            "mesh": 0,
            "rotation": [0.0, 0.0, 0.3826834, 0.9238795],
            "scale": [3.0, 0.5, 1.0]
        }],
        "meshes": [{
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TANGENT": 3 },
                "indices": 4,
                "material": 0
            }]
        }],
        "materials": [{
            "pbrMetallicRoughness": { "baseColorFactor": [0.8, 0.8, 0.8, 1.0] },
            "occlusionTexture": { "index": 0 }
        }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 5, "mimeType": "image/png" }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": p_off, "byteLength": 36 },
            { "buffer": 0, "byteOffset": n_off, "byteLength": 36 },
            { "buffer": 0, "byteOffset": u_off, "byteLength": 24 },
            { "buffer": 0, "byteOffset": t_off, "byteLength": 48 },
            { "buffer": 0, "byteOffset": i_off, "byteLength": 6 },
            { "buffer": 0, "byteOffset": img_off, "byteLength": occ_png.len() }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0,0.0,0.0], "max": [1.0,1.0,0.0] },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 4, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    let mut jb = serde_json::to_vec(&gltf_json).unwrap();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total_len = 12 + 8 + jb.len() + 8 + bin.len();
    let mut syn_glb = Vec::with_capacity(total_len);
    syn_glb.extend_from_slice(b"glTF");
    syn_glb.extend_from_slice(&2u32.to_le_bytes());
    syn_glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    syn_glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    syn_glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    syn_glb.extend_from_slice(&jb);
    syn_glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    syn_glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    syn_glb.extend_from_slice(&bin);

    let (stage_mesh, _) = load_static_glb_prop_mesh(&syn_glb, "syn_stage.glb").expect("F-13 stage load");
    for v in &stage_mesh.vertices {
        let n = Vec3::from_array(v.normal);
        let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        assert!(n.dot(t).abs() < 1e-4, "F-13 tangent must be orthogonal to normal");
        assert!(t.x > 0.7 && t.y > 0.2, "F-13 rotated scaled tangent must follow linear matrix: {t:?}");
    }

    let ao_model = LoadedGltfModel::load_from_bytes(&syn_glb, "f20_ao.glb").expect("F-20 load");
    assert!(!ao_model.meshes[0].primitives[0].has_explicit_metallic_factor);
    let mut items = Vec::new();
    emit_gltf_actor(
        "f20",
        &ao_model,
        &skel,
        Vec3::ZERO,
        Vec3::ZERO,
        0.0,
        1.0,
        0.0,
        0.0,
        "idle",
        None,
        &FaceState::default(),
        &mut renderer,
        &mut items,
    );
    // Verify AO-only glTF emits ORM texture (`emit_contact_shadows` precedes mesh DrawItems in `items`)
    let mesh_item = items
        .iter()
        .find(|it| matches!(it.kind, DrawKind::MToon | DrawKind::MToonNoOutline))
        .expect("mesh DrawItem");
    assert!(mesh_item.orm_texture_key.is_some());
}

#[test]
fn p1_p2_render_and_material_fixes_hold() {
    use aetheria_render::rigged_glb::RiggedMToonSpec;
    use aetheria_render::{emit_gltf_actor, FaceState};

    let mut renderer = match RigRenderer::new() {
        Ok(r) => r,
        Err(_) => return,
    };
    renderer.set_render_profile(RenderProfile::NprV2);

    // F-08 & F-09 & F-28: explicit surfaceMode="standard" on "hair_front" is preserved,
    // face_sdf preserves mtoon_params.xy, and +X normal fallback tangent is non-collinear.
    let mut px_mesh = MeshData {
        vertices: vec![
            Vertex { pos: [0.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0], smooth_normal: [1.0, 0.0, 0.0], uv: [0.0, 0.0], tangent: [0.0; 4] },
            Vertex { pos: [0.0, 0.2, 0.0], normal: [1.0, 0.0, 0.0], smooth_normal: [1.0, 0.0, 0.0], uv: [0.0, 0.0], tangent: [0.0; 4] },
            Vertex { pos: [0.0, 0.0, 0.2], normal: [1.0, 0.0, 0.0], smooth_normal: [1.0, 0.0, 0.0], uv: [0.0, 0.0], tangent: [0.0; 4] },
        ],
        indices: vec![0, 1, 2],
    };
    px_mesh.compute_welded_smooth_normals();
    let skel = WorldSkeleton::solve(&SkeletonPose::default(), Default::default(), 1.0);
    let glb_modes = export_rigged_character_glb_textured(
        &[
            RiggedGlbPart {
                name: "hair_front",
                mesh: &px_mesh,
                base_color_rgba: [0.2, 0.25, 0.6, 1.0],
                metallic: 0.0,
                roughness: 0.5,
                primary_bone: Some("Head"),
                emissive_rgb: [0.0; 3],
                part_texture_png: None,
                normal_texture_png: None,
                orm_texture_png: None,
                ao_texture_png: None,
                emissive_texture_png: None,
                height_texture_png: None,
                opacity_texture_png: None,
                projected: false,
                back_uv: None,
                double_sided: false,
                alpha_cutoff: None,
                alpha_blend: false,
                normal_scale: 1.0,
                ao_strength: 1.0,
                allowed_bones: None,
                mtoon: Some(RiggedMToonSpec {
                    shade_color: [0.1, 0.12, 0.3],
                    shading_shift: 0.12,
                    shading_toony: 0.88,
                    rim_color: [1.0, 0.9, 0.8],
                    rim_power: 3.0,
                    rim_lift: 0.1,
                    outline_width: 0.002,
                    shade_exact: false,
                    surface_mode: 0, // explicit standard!
                }),
            },
            RiggedGlbPart {
                name: "head",
                mesh: &px_mesh,
                base_color_rgba: [0.95, 0.82, 0.74, 1.0],
                metallic: 0.0,
                roughness: 0.6,
                primary_bone: Some("Head"),
                emissive_rgb: [0.0; 3],
                part_texture_png: None,
                normal_texture_png: None,
                orm_texture_png: None,
                ao_texture_png: None,
                emissive_texture_png: None,
                height_texture_png: None,
                opacity_texture_png: None,
                projected: false,
                back_uv: None,
                double_sided: false,
                alpha_cutoff: None,
                alpha_blend: false,
                normal_scale: 1.0,
                ao_strength: 1.0,
                allowed_bones: None,
                mtoon: Some(RiggedMToonSpec {
                    shade_color: [0.7, 0.55, 0.50],
                    shading_shift: 0.17,
                    shading_toony: 0.83,
                    rim_color: [1.0, 0.95, 0.9],
                    rim_power: 4.0,
                    rim_lift: 0.08,
                    outline_width: 0.002,
                    shade_exact: false,
                    surface_mode: 1, // explicit face_sdf!
                }),
            },
        ],
        &skel,
        AutoWeightMode::GeodesicVoxel,
        None,
    )
    .expect("export p1_modes");
    let loaded = LoadedGltfModel::load_from_bytes(&glb_modes, "p1_modes.glb").expect("load p1_modes");
    assert_eq!(loaded.meshes[0].primitives.len(), 2);
    let p_hair = &loaded.meshes[0].primitives[0];
    let p_head = &loaded.meshes[0].primitives[1];
    assert!(p_hair.surface_mode_explicit && p_hair.surface_mode == 0, "F-08 explicit standard must roundtrip");
    assert!(p_head.surface_mode_explicit && p_head.surface_mode == 1, "F-09 explicit face_sdf must roundtrip");
    for t in &p_hair.tangents {
        let tv = Vec3::new(t[0], t[1], t[2]);
        assert!((tv.length() - 1.0).abs() < 1e-3, "F-28 fallback tangent must be unit length: {t:?}");
        assert!(tv.dot(Vec3::X).abs() < 1e-3, "F-28 fallback tangent must be orthogonal to +X normal: {t:?}");
    }

    let mut emitted = Vec::new();
    emit_gltf_actor(
        "p1_actor",
        &loaded,
        &skel,
        Vec3::ZERO,
        Vec3::ZERO,
        0.0,
        1.0,
        0.0,
        0.0,
        "idle",
        None,
        &FaceState::default(),
        &mut renderer,
        &mut emitted,
    );
    let hair_draw = emitted
        .iter()
        .find(|d| matches!(d.kind, DrawKind::MToon | DrawKind::MToonNoOutline) && d.surface_mode == 0)
        .expect("hair draw item");
    assert!(
        (hair_draw.mtoon_params[3] - 1.0).abs() < 1e-4,
        "F-08 explicit standard on 'hair_front' must stay standard (mode_w=1.0), got {}",
        hair_draw.mtoon_params[3]
    );
    let head_draw = emitted
        .iter()
        .find(|d| matches!(d.kind, DrawKind::MToon | DrawKind::MToonNoOutline) && d.surface_mode == 1)
        .expect("head draw item");
    assert!((head_draw.mtoon_params[0] - 0.17).abs() < 1e-3, "F-09 face_sdf must preserve shade_shift");
    assert!((head_draw.mtoon_params[1] - 0.83).abs() < 1e-3, "F-09 face_sdf must preserve shade_toony");
    assert!(head_draw.head_forward[3] > 0.5, "F-09 face_sdf must activate dedicated head_forward");

    // F-14: back-to-front transparent sorting produces identical pixels regardless of DrawItem input order
    let mk_quad = |z: f32| MeshData {
        vertices: vec![
            Vertex { pos: [-0.6, -0.6, z], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0] },
            Vertex { pos: [0.6, -0.6, z], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [1.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0] },
            Vertex { pos: [0.6, 0.6, z], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [1.0, 0.0], tangent: [1.0, 0.0, 0.0, 1.0] },
            Vertex { pos: [-0.6, 0.6, z], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0], tangent: [1.0, 0.0, 0.0, 1.0] },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    renderer.upload_mesh(701, &mk_quad(0.25));
    renderer.upload_mesh(702, &mk_quad(-0.25));
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 2.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 40.0,
        near: 0.05,
        far: 50.0,
        roll_deg: 0.0,
        ortho_height: None,
    };
    let item_near = DrawItem {
        mesh_key: 701,
        kind: DrawKind::ToonNoOutline,
        base_color: [0.95, 0.10, 0.10, 0.55],
        shadow_color: [0.95, 0.10, 0.10, 1.0],
        alpha_blend: true,
        double_sided: true,
        ..Default::default()
    };
    let item_far = DrawItem {
        mesh_key: 702,
        kind: DrawKind::ToonNoOutline,
        base_color: [0.10, 0.15, 0.95, 0.55],
        shadow_color: [0.10, 0.15, 0.95, 1.0],
        alpha_blend: true,
        double_sided: false,
        ..Default::default()
    };
    let img_nf = renderer
        .render_frame_rgba(64, 64, [0.05, 0.05, 0.05, 1.0], Vec3::new(0.0, 0.0, 1.0), &cam, &[item_near.clone(), item_far.clone()])
        .expect("F-14 near-far");
    let img_fn = renderer
        .render_frame_rgba(64, 64, [0.05, 0.05, 0.05, 1.0], Vec3::new(0.0, 0.0, 1.0), &cam, &[item_far.clone(), item_near.clone()])
        .expect("F-14 far-near");
    let c = (32 * 64 + 32) * 4;
    assert_eq!(&img_nf[c..c + 3], &img_fn[c..c + 3], "F-14 alpha_blend sort must make draw order invariant");
    assert!(img_nf[c] > img_nf[c + 2], "F-14 nearer red quad must blend over farther blue quad: {:?}", &img_nf[c..c + 4]);

    // F-15: NprV3 renders alpha_blend sorted + custom rim cleanly
    renderer.set_render_profile(RenderProfile::NprV3);
    let img_v3_nf = renderer
        .render_frame_rgba(64, 64, [0.05, 0.05, 0.05, 1.0], Vec3::new(0.0, 0.0, 1.0), &cam, &[item_near, item_far])
        .expect("F-15 NprV3 render");
    assert!(img_v3_nf[c] > img_v3_nf[c + 2], "F-15 NprV3 must also blend nearer red over farther blue");
}



