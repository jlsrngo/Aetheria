use forma_core::enhanced::bvh::MeshBvh;
use forma_core::enhanced::uv_gbuffer::{
    extract_uv_seams, partition_uv_islands, UvGBuffer, NO_TRI,
};
use forma_core::math::Vec3;
use forma_core::primitives::make_box;
use forma_core::uv::unwrap_lscm;
use material_core::bake::{BakedMaterialMaps, BakeParams};
use material_core::blend::BlendMode;
use material_core::color_math::{
    from_highpass_space, oklab_from_linear, oklab_to_linear, perceptive_hsl_adjust,
    to_highpass_space, HighpassSpace,
};
use material_core::colorspace::{convert_rgb, srgb_lut, u16_linear_to_srgb8, ColorSpace};
use material_core::filters::{
    bevel_f32, blur_f32, histogram_scan_f32, hsl_adjust_rgba, sharpen_f32, slope_blur_f32,
    warp_f32, BevelMode, BevelSmooth, SlopeBlurMode, WarpCombine, WarpMode,
};
use material_core::image_buf::{DilationMap, TextureGray, TextureRgba};
use material_core::layers::{
    bake_smart_material_with_cache, evaluate_smart_mask_with_anchors, AnchorStageMap, BelowCache,
    MaskEffectDef, MaskStepDef, SmartMaskDef, SmartMaterialDef, SmartMaterialLayer,
};
use material_core::maps::{bake_mesh_maps, MeshMapKind, MeshMapSettings};
use material_core::micro_detail::{
    build_cross_seams, micro_curvature, micro_occlusion_factor, CurvatureSizes, MicroCurvatureType,
    BROAD_WEIGHTS, EDGE_WEIGHTS,
};
use material_core::pack::{
    combine_normals_rnm, dither_bayer8_u8, height_to_normal_rgba, pack_pbr_channels,
    ChannelPackPreset, HeightToNormalMethod,
};
use material_core::paint::{
    rasterize_3d_stroke_advanced, sample_stroke_points, BrushStamp, EyeDepth, PaintCanvas,
    PickupMode, SmudgeState, StencilSpec, StrokeConfig, Symmetry, VisibilityResult,
};
use material_core::pbr_map::{classify_pbr_filename, detect_pbr_set, MapKind, NormalFormat};
use material_core::presets::PresetRegistry;
use material_core::tile::{
    from_u16, from_u16_signed, to_u16, to_u16_signed, TileImage, TILE,
};

#[test]
fn tile_image_cow_changed_tiles_identity_and_resample_work() {
    let mut a = TileImage::new(130, 130, 4);
    assert_eq!(a.tiles_x(), 3);
    assert_eq!(a.tiles_y(), 3);
    assert_eq!(a.allocated_tile_count(), 0);

    a.set_px(2, 2, [0.0, 0.0, 0.0, 0.0]);
    assert_eq!(a.allocated_tile_count(), 0, "zero write on empty tile must stay unallocated");

    a.set_px(10, 10, [0.5, 0.25, 0.75, 1.0]);
    assert_eq!(a.allocated_tile_count(), 1);
    let b = a.clone();
    assert!(a.same_tiles(&b));
    let id = b.identity();
    assert!(a.matches_identity(&id));

    let mut c = a.clone();
    c.set_px(70, 70, [0.9, 0.1, 0.2, 1.0]);
    assert!(!a.same_tiles(&c));
    let diff = c.changed_tiles(Some(&a));
    assert_eq!(diff, vec![(1, 1)], "only modified tile (1,1) should be dirty");
    assert_eq!(c.changed_tiles(None).len(), 2);

    c.set_px(70, 70, [0.0, 0.0, 0.0, 0.0]);
    c.prune_empty();
    assert_eq!(c.allocated_tile_count(), 1);

    let resampled = a.resampled_tile(64, 64, 0, 0).expect("non-empty tile resample");
    assert!(!resampled.is_empty());
    assert!(a.resampled_tile(64, 64, 1, 0).is_none());

    assert!((from_u16(to_u16(0.37)) - 0.37).abs() < 1e-4);
    assert!((from_u16_signed(to_u16_signed(-0.42)) + 0.42).abs() < 1e-4);

    let rgba = vec![120u8, 60, 200, 255].repeat(TILE as usize * TILE as usize);
    let img = TileImage::from_rgba8(TILE, TILE, &rgba).expect("from_rgba8");
    let round = img.to_rgba8();
    assert_eq!(round[0..4], [120, 60, 200, 255]);
}

#[test]
fn colorspace_bradford_lut_and_oklab_highpass_math_hold() {
    let acg = convert_rgb([1.0, 0.0, 0.0], ColorSpace::LinearRec709, ColorSpace::AcesCg);
    assert!((acg[0] - 0.6131).abs() < 0.01 && (acg[1] - 0.0702).abs() < 0.01 && (acg[2] - 0.0206).abs() < 0.01, "got {acg:?}");
    let back = convert_rgb(acg, ColorSpace::AcesCg, ColorSpace::LinearRec709);
    assert!((back[0] - 1.0).abs() < 1e-4 && back[1].abs() < 1e-4 && back[2].abs() < 1e-4);

    assert_eq!(srgb_lut().len(), 4096);
    assert!(u16_linear_to_srgb8(32768) > 170 && u16_linear_to_srgb8(0) < 20);

    let sample = [0.42f32, 0.21, 0.68];
    let lab = oklab_from_linear(sample);
    let rec = oklab_to_linear(lab);
    for c in 0..3 {
        assert!((rec[c] - sample[c]).abs() < 1e-4);
    }

    let bright = perceptive_hsl_adjust(sample, 0.0, 0.0, 0.4);
    assert!(bright[0] > sample[0] && bright[1] > sample[1] && bright[2] > sample[2]);

    let hp_aces = to_highpass_space(acg, HighpassSpace::SrgbFromAcescg);
    let back_aces = from_highpass_space(hp_aces, HighpassSpace::SrgbFromAcescg);
    assert!((back_aces[0] - acg[0]).abs() < 1e-2);
}

#[test]
fn micro_detail_curvature_sizes_and_cross_seams_work() {
    let w = 64u32;
    let h = 64u32;
    let total = (w * h) as usize;
    let mut height = vec![0.5f32; total];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let dx = x as isize - 32;
            let dy = y as isize - 32;
            if dx * dx + dy * dy <= 2 {
                height[y * w as usize + x] = 0.05;
            }
        }
    }

    let flat = vec![0.5f32; total];
    let ao_flat = micro_occlusion_factor(&flat, w, h, 0.8, 0.8);
    let ao_pit = micro_occlusion_factor(&height, w, h, 0.8, 0.8);
    assert!((ao_flat[0] - 1.0).abs() < 1e-5);
    assert!(ao_pit[32 * 64 + 32] < 0.99, "pit center must exhibit micro occlusion, got {}", ao_pit[32 * 64 + 32]);

    for kind in [
        MicroCurvatureType::Standard,
        MicroCurvatureType::Sobel,
        MicroCurvatureType::Smooth,
    ] {
        let mc = micro_curvature(Some(&height), None, w, h, kind, 1.0, 0.0);
        assert!(mc.iter().any(|&v| v.abs() > 1e-4), "{kind:?} should respond to pit step");
    }

    let curv: Vec<f32> = height.iter().map(|&v| if v < 0.3 { 0.9 } else { 0.5 }).collect();
    let covered = vec![true; total];
    let pyr = CurvatureSizes::build(&curv, &covered, w, h);
    assert_eq!(pyr.levels.len(), 8);
    let broad = pyr.sample_weighted(32.0, 32.0, &BROAD_WEIGHTS);
    let sharp = pyr.sample_weighted(32.0, 32.0, &EDGE_WEIGHTS);
    assert!(broad > 0.5 && sharp > 0.5);

    // Cross-seams padding test on UV-unwrapped box
    let mut cube = make_box(1.0, 1.0, 1.0, 1);
    unwrap_lscm(&mut cube, 45.0, 0.02).expect("unwrap");
    let gbuf = UvGBuffer::build(&cube, None, w, h).expect("gbuf");
    let seams = extract_uv_seams(&cube);
    let islands = partition_uv_islands(&cube);
    assert_eq!(islands.tri_island.len(), gbuf.tri_count());
    let dmap = DilationMap::new(&gbuf.covered, w, h, None);
    let pad = build_cross_seams(&seams, &islands, &gbuf, &dmap);
    assert_eq!(pad.width, w);
    let mut buf = vec![0.0f32; total];
    for i in 0..total {
        if gbuf.covered[i] && gbuf.tri[i] != NO_TRI {
            buf[i] = 0.75;
        }
    }
    pad.apply_scalar(&mut buf);
    if !pad.pairs.is_empty() {
        assert!((buf[pad.pairs[0].0] - 0.75).abs() < 1e-5);
    }
}

#[test]
fn filters_pbr_map_pack_and_layers_cache_hold() {
    let w = 32u32;
    let h = 32u32;
    let total = (w * h) as usize;
    let mut src = vec![0.0f32; total];
    let mut cov = vec![false; total];
    for y in 4..28 {
        for x in 4..28 {
            cov[y * 32 + x] = true;
            if (10..22).contains(&x) && (10..22).contains(&y) {
                src[y * 32 + x] = 1.0;
            }
        }
    }

    let b = blur_f32(&src, Some(&cov), w, h, 2);
    assert!(b[10 * 32 + 10] < 1.0 && b[8 * 32 + 8] > 0.0);
    let s = sharpen_f32(&b, w, h, 0.8);
    assert!(s[16 * 32 + 16] >= b[16 * 32 + 16] - 1e-4);

    let slope = slope_blur_f32(&src, &b, w, h, 0.6, 1.0, SlopeBlurMode::Max);
    assert!(slope[9 * 32 + 16] >= src[9 * 32 + 16]);

    let warped = warp_f32(
        &src,
        &b,
        w,
        h,
        0.5,
        30.0,
        WarpMode::MultiDirectional {
            count: 4,
            combine: WarpCombine::Average,
        },
    );
    assert_eq!(warped.len(), total);

    let bev_round = bevel_f32(&src, w, h, 4.0, BevelMode::Round, BevelSmooth::NonUniform);
    let bev_ang = bevel_f32(&src, w, h, 4.0, BevelMode::Angular, BevelSmooth::Uniform);
    assert!(bev_round[8 * 32 + 16] > 0.1 && bev_ang[8 * 32 + 16] > 0.1);

    let scan = histogram_scan_f32(&[0.1, 0.5, 0.9], 0.5, 0.8);
    assert!(scan[0] < scan[1] && scan[1] < scan[2]);

    let mut rgba_px = vec![[0.6, 0.2, 0.1, 1.0]; 4];
    hsl_adjust_rgba(&mut rgba_px, 0.25, 0.1, 0.2, true);
    assert_ne!(rgba_px[0], [0.6, 0.2, 0.1, 1.0]);

    // pbr_map & pack
    let cand = classify_pbr_filename("ArmorTrim_Normal_GL_4k.png").expect("classified");
    assert_eq!(cand.kind, MapKind::Normal);
    assert_eq!(cand.normal_format, NormalFormat::OpenGl);
    assert_eq!(cand.resolution_hint, 4096);
    assert!(classify_pbr_filename("preview.png").is_none());

    let pbr_set = detect_pbr_set(&[
        "Mat_BaseColor.png",
        "Mat_Normal_DX.png",
        "Mat_Normal_GL_2k.png",
        "Mat_AO_Rough_Metal.png",
        "Mat_Height.png",
    ]);
    assert_eq!(pbr_set.normal.as_deref(), Some("Mat_Normal_GL_2k.png"));
    assert_eq!(pbr_set.packed_orm.as_deref(), Some("Mat_AO_Rough_Metal.png"));

    let n_smooth = height_to_normal_rgba(&b, w, h, 4.0, HeightToNormalMethod::Smooth, NormalFormat::OpenGl);
    let n_sharp = height_to_normal_rgba(&b, w, h, 4.0, HeightToNormalMethod::Sharp, NormalFormat::DirectX);
    let combined = combine_normals_rnm(&n_smooth, &n_sharp);
    assert_eq!(combined.pixels.len(), total * 4);
    assert!(dither_bayer8_u8(0.5, 1, 1) >= 127);

    let fake_maps = BakedMaterialMaps {
        albedo: TextureRgba::filled(4, 4, [180, 140, 110, 255]),
        normal: TextureRgba::filled(4, 4, [128, 128, 255, 255]),
        orm: TextureRgba::filled(4, 4, [200, 128, 64, 255]),
        emissive: None,
        height_map: Some(TextureGray::filled(4, 4, 128)),
        ao_map: Some(TextureGray::filled(4, 4, 200)),
        opacity_map: Some(TextureGray::filled(4, 4, 255)),
        thickness_map: None,
        bent_normal: None,
        position_map: None,
        id_map: None,
        width: 4,
        height: 4,
        target_texels_per_meter: BakeParams::default().texels_per_meter,
        corner_tangents: Vec::new(),
    };
    let unity = pack_pbr_channels(&fake_maps, ChannelPackPreset::UnityHdrpMask, true);
    assert!(unity.pixels[0] <= 66 && unity.pixels[1] >= 198);

    // Layers BelowCache & AnchorRead + new MaskEffectDef variants
    let mut box_m = make_box(1.0, 1.0, 1.0, 1);
    unwrap_lscm(&mut box_m, 45.0, 0.02).unwrap();
    let mut map_settings = MeshMapSettings::default();
    map_settings.resolution = 32;
    map_settings.ao_rays = 4;
    map_settings.thickness_rays = 4;
    map_settings.enabled = vec![MeshMapKind::Curvature, MeshMapKind::AmbientOcclusion, MeshMapKind::Position];
    let baked_maps = bake_mesh_maps(&box_m, None, &map_settings).unwrap();

    let mut anchors = AnchorStageMap::default();
    anchors.insert("seam_stage", vec![0.6; 32 * 32]);
    let mask_def = SmartMaskDef {
        id: "filter_chain".into(),
        label: "Filter Chain".into(),
        background_white: false,
        effects: vec![
            MaskStepDef {
                effect: MaskEffectDef::AnchorRead {
                    name: "seam_stage".into(),
                },
                blend: BlendMode::Normal,
            },
            MaskStepDef {
                effect: MaskEffectDef::HistogramScan {
                    position: 0.55,
                    contrast: 0.5,
                },
                blend: BlendMode::Normal,
            },
            MaskStepDef {
                effect: MaskEffectDef::MultiScaleCurvature {
                    weights: BROAD_WEIGHTS.to_vec(),
                },
                blend: BlendMode::Multiply,
            },
        ],
    };
    let eval_m = evaluate_smart_mask_with_anchors(&mask_def, &baked_maps, &box_m, Some(&anchors), None);
    assert_eq!(eval_m.len(), 32 * 32);

    let reg = PresetRegistry::builtin();
    let smat = SmartMaterialDef {
        id: "cache_test".into(),
        label: "Cache Test".into(),
        category: "test".into(),
        layers: vec![
            SmartMaterialLayer {
                name: "base".into(),
                base_color: [0.4, 0.4, 0.4],
                base_color_hi: None,
                roughness: 0.6,
                roughness_hi: None,
                metallic: 0.0,
                height: 0.5,
                height_scale: 0.0,
                noise_scale: 2.0,
                noise_seed: 1,
                opacity: 0.8,
                blend: BlendMode::Normal,
                normal_blend: BlendMode::NormalMapDetail,
                mask_id: None,
                mask_invert: false,
                inline_mask: None,
            },
            SmartMaterialLayer {
                name: "anchor_user".into(),
                base_color: [0.8, 0.2, 0.2],
                base_color_hi: None,
                roughness: 0.3,
                roughness_hi: None,
                metallic: 0.2,
                height: 0.6,
                height_scale: 0.0,
                noise_scale: 2.0,
                noise_seed: 2,
                opacity: 1.0,
                blend: BlendMode::Normal,
                normal_blend: BlendMode::NormalMapDetail,
                mask_id: None,
                mask_invert: false,
                inline_mask: Some(SmartMaskDef {
                    id: "reads_base".into(),
                    label: "Reads Base".into(),
                    background_white: false,
                    effects: vec![MaskStepDef {
                        effect: MaskEffectDef::AnchorRead {
                            name: "base".into(),
                        },
                        blend: BlendMode::Normal,
                    }],
                }),
            },
        ],
    };
    let mut cache = BelowCache::new(1024 * 1024);
    let mut out_anchors = AnchorStageMap::default();
    let res = bake_smart_material_with_cache(
        &smat,
        &reg,
        &box_m,
        &baked_maps,
        Some(&mut cache),
        Some(&mut out_anchors),
    )
    .unwrap();
    assert_eq!(res.width, 32);
    assert!(out_anchors.get("base").is_some());
}

#[test]
fn paint_symmetry_stroke_eyedepth_stencil_and_isolated_smudge_hold() {
    let mut mesh = make_box(1.0, 1.0, 1.0, 1);
    unwrap_lscm(&mut mesh, 45.0, 0.02).unwrap();
    let bvh = MeshBvh::build(&mesh);
    let gbuf = UvGBuffer::build(&mesh, None, 64, 64).unwrap();
    let mut canvas = PaintCanvas::blank(64, 64, [0.2, 0.2, 0.2], 0.6);

    let sym = Symmetry {
        enabled: true,
        mirror_x: true,
        mirror_y: false,
        mirror_z: false,
        radial_count: 2,
        radial_axis: 2,
        ..Default::default()
    };
    let expanded = sym.expand(Vec3::new(0.5, 0.0, 0.0), Vec3::X, Vec3::ZERO);
    assert_eq!(expanded.len(), 4);

    let dabs = sample_stroke_points(
        &[Vec3::new(0.5, -0.3, 0.0), Vec3::new(0.5, 0.3, 0.0)],
        0.15,
        &StrokeConfig {
            spacing: 0.3,
            lazy_radius: 0.05,
            jitter_size: 0.1,
            jitter_flow: 0.1,
            seed: 42,
        },
    );
    assert!(dabs.len() >= 2);

    // Ortho-like camera looking from +X toward origin
    let view_proj = [
        [0.0, 0.0, -0.25, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.5, 1.0],
    ];
    let eye_depth = EyeDepth::build(&mesh, view_proj, Vec3::new(4.0, 0.0, 0.0), 64, 64);
    assert_eq!(
        eye_depth.is_visible(Vec3::new(0.5, 0.0, 0.0), 1.0),
        VisibilityResult::Visible
    );
    assert_eq!(
        eye_depth.is_visible(Vec3::new(-0.5, 0.0, 0.0), 1.0),
        VisibilityResult::Occluded
    );

    let stencil = StencilSpec {
        view_proj,
        center_ndc: [0.0, 0.0],
        half_size_ndc: [0.8, 0.8],
        rotation_rad: 0.0,
        tile: false,
        use_color: true,
        width: 4,
        height: 4,
        rgba: vec![240u8, 40, 40, 255].repeat(16),
    };
    assert!(stencil.sample_world(Vec3::new(0.5, 0.0, 0.0)).is_some());

    let mut smudge = SmudgeState::default();
    let mirror_x = Symmetry {
        enabled: true,
        mirror_x: true,
        ..Default::default()
    };
    rasterize_3d_stroke_advanced(
        &mut canvas,
        &mesh,
        &bvh,
        &gbuf,
        &[
            (Vec3::new(0.5, -0.1, 0.0), Vec3::X),
            (Vec3::new(0.5, 0.1, 0.0), Vec3::X),
        ],
        &BrushStamp::default(),
        &StrokeConfig::default(),
        &mirror_x,
        Some(&eye_depth),
        Some(&stencil),
        Some((PickupMode::Smudge { strength: 0.6 }, &mut smudge)),
    );
    assert!(smudge.lane_count() <= 1, "occluded mirror side must not mix into smudge state");

    rasterize_3d_stroke_advanced(
        &mut canvas,
        &mesh,
        &bvh,
        &gbuf,
        &[
            (Vec3::new(0.49, 0.0, 0.0), Vec3::X),
            (Vec3::new(0.49, 0.15, 0.0), Vec3::X),
        ],
        &BrushStamp::default(),
        &StrokeConfig::default(),
        &mirror_x,
        None,
        None,
        Some((PickupMode::Smudge { strength: 0.6 }, &mut smudge)),
    );
    assert_eq!(
        smudge.lane_count(),
        2,
        "left/right symmetry mirrors must maintain isolated smudge lanes"
    );
}
