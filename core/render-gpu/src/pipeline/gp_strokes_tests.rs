use super::*;

fn pt(x: f32, y: f32, thickness: f32) -> GpPointInput {
    GpPointInput::new([x, y, 0.0], thickness, [0.0, 0.0, 0.0, 1.0])
}

#[test]
fn gp_packed_decode_matches_blender_bit_layout() {
    let packed = ((31u32 << 26) | (255u32 << 18) | (128u32 << 9) | 255u32) as i32;
    assert_eq!(gp_decode_aspect(packed), [1.0, 1.0]);
    assert!((gp_decode_uvrot(packed) - (128.0 / 255.0)).abs() < 1e-6);
    assert!((gp_decode_hardness(packed) - 1.0).abs() < 1e-6);
    assert!(gp_decode_miter_limit(packed).abs() < 1e-6, "cos(pi/2)");
    assert_eq!(gp_decode_miter_limit(0), GP_MITER_ROUND);
    let bevel = (63u32 << 26) as i32;
    assert_eq!(gp_decode_miter_limit(bevel), GP_MITER_BEVEL);
    let negative_uvrot = ((1u32 << 17) | (64u32 << 9)) as i32;
    assert!(gp_decode_uvrot(negative_uvrot) < 0.0);
    assert!((gp_decode_uvrot(negative_uvrot).abs() - (1e-8 + 64.0 / 255.0)).abs() < 1e-6);
}

#[test]
fn gp_hardness_mask_hard_step_and_soft_falloff() {
    assert_eq!(gp_hardness_mask(0.0, 1.0), 1.0);
    assert_eq!(gp_hardness_mask(0.5, 1.0), 1.0);
    assert_eq!(gp_hardness_mask(1.0, 1.0), 0.0);
    assert_eq!(gp_hardness_mask(1.5, 1.0), 0.0);
    assert_eq!(gp_hardness_mask(0.0, 0.0), 1.0);
    let soft = gp_hardness_mask(0.5, 0.0);
    assert!(soft > 0.0 && soft < 0.001, "soft={soft}");
}

#[test]
fn gp_segment_mask_round_caps_and_miter_bevel_difference() {
    let m = gp_segment_mask(
        [5.0, 0.0],
        [0.0, 0.0],
        [10.0, 0.0],
        [0.0, 0.0],
        [10.0, 0.0],
        10.0,
        1.0,
        [GP_MITER_ROUND, GP_MITER_ROUND],
    );
    assert_eq!(m, 1.0);
    let outside = gp_segment_mask(
        [5.0, 6.0],
        [0.0, 0.0],
        [10.0, 0.0],
        [0.0, 0.0],
        [10.0, 0.0],
        10.0,
        1.0,
        [GP_MITER_ROUND, GP_MITER_ROUND],
    );
    assert_eq!(outside, 0.0);

    let args = |frag: [f32; 2], miter1: f32| {
        gp_segment_mask(
            frag,
            [0.0, 0.0],
            [0.0, 10.0],
            [-10.0, 0.0],
            [0.0, 20.0],
            10.0,
            1.0,
            [miter1, GP_MITER_ROUND],
        )
    };
    assert_eq!(args([4.0, -1.0], 0.5), 1.0, "miter keeps the corner");
    assert_eq!(args([4.0, -1.0], GP_MITER_BEVEL), 0.0, "bevel cuts the corner");
}

#[test]
fn gp_thickness_modulate_scales_by_model_and_projection() {
    let identity = gp_thickness_modulate(0.02, glam::Mat3::IDENTITY, 2.0, 1000.0);
    assert!((identity - 40.0).abs() < 1e-3, "identity={identity}");
    let scaled = gp_thickness_modulate(0.02, glam::Mat3::from_diagonal(glam::Vec3::splat(2.0)), 2.0, 1000.0);
    assert!((scaled - 80.0).abs() < 1e-3, "scaled={scaled}");
}

#[test]
fn gp_stroke_segments_open_cyclic_and_single() {
    let pts = vec![pt(0.0, 0.0, 0.1), pt(1.0, 0.0, 0.1), pt(1.0, 1.0, 0.1)];
    let open = gp_stroke_segments(&pts, false, 0);
    assert_eq!(open.len(), 2);
    assert_eq!(open[0].p0, open[0].p1, "first segment duplicates start adjacency");
    assert_ne!(open[0].flags & GP_SEGMENT_START, 0);
    assert_eq!(open[1].p3, open[1].p2, "last segment duplicates end adjacency");
    assert_ne!(open[1].flags & GP_SEGMENT_END, 0);
    assert_eq!(open[0].p2, open[1].p1, "shared middle point");

    let cyclic = gp_stroke_segments(&pts, true, 0);
    assert_eq!(cyclic.len(), 3);
    assert_eq!(cyclic[2].p2, cyclic[0].p1, "cyclic closes on first point");
    assert_eq!(cyclic[0].flags & (GP_SEGMENT_START | GP_SEGMENT_END), 0);

    let single = gp_stroke_segments(&pts[..1], false, GP_STROKE_DOTS);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].p1, single[0].p2);

    assert!(gp_stroke_segments(&[], false, 0).is_empty());
    assert!(open.iter().all(|s| s.validate().is_ok()));
    assert_eq!(std::mem::size_of::<GpStrokeSegmentData>(), 144);
}

#[test]
fn gp_dot_segments_per_point_flags_and_adjacency() {
    let pts = vec![pt(0.0, 0.0, 0.1), pt(1.0, 0.0, 0.1), pt(2.0, 0.0, 0.1)];
    let dots = gp_dot_segments(&pts, false, GP_STROKE_ALIGNMENT_FIXED, false);
    assert_eq!(dots.len(), 3);
    assert_eq!(dots[1].p1[0], 1.0);
    assert_eq!(dots[1].p2[0], 2.0);
    assert_eq!(dots[1].p0[0], 0.0);
    assert_ne!(dots[0].flags & GP_STROKE_DOTS, 0);
    assert_eq!(dots[0].flags & GP_STROKE_ALIGNMENT, GP_STROKE_ALIGNMENT_FIXED);
    assert_ne!(dots[0].flags & GP_SEGMENT_START, 0);
    assert_ne!(dots[2].flags & GP_SEGMENT_END, 0);

    let squares = gp_dot_segments(&pts, false, GP_STROKE_ALIGNMENT_STROKE, true);
    assert_eq!(squares[0].flags & GP_STROKE_DOTS, 0, "square mode clears DOTS");
    assert_eq!(squares[0].flags & GP_STROKE_ALIGNMENT, GP_STROKE_ALIGNMENT_STROKE);

    let cyclic = gp_dot_segments(&pts, true, GP_STROKE_ALIGNMENT_FIXED, false);
    assert_eq!(cyclic[0].p0[0], 2.0, "cyclic previous wraps to last point");
    assert_eq!(cyclic[0].flags & (GP_SEGMENT_START | GP_SEGMENT_END), 0);

    let single = gp_dot_segments(&pts[..1], false, GP_STROKE_ALIGNMENT_FIXED, false);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].p0, single[0].p1);
    assert!(gp_dot_segments(&[], false, 0, false).is_empty());
}

#[test]
fn gp_light_builders_and_pool_padding() {
    use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
    let mut settings = NprV3Settings::default();
    settings.ibl_sky_tint = [0.2, 0.3, 0.4];
    settings.ibl_intensity = 0.5;
    settings.extra_lights = vec![
        GpuExtraLight {
            kind: GpuLightKind::Point,
            position: [0.0, 0.0, 2.0],
            color: [1.0, 0.5, 0.25],
            intensity: 4.0,
            ..Default::default()
        },
        GpuExtraLight {
            kind: GpuLightKind::AreaRect,
            position: [0.0, 1.0, 2.0],
            direction: [0.0, 0.0, -1.0],
            color: [1.0; 3],
            intensity: 2.0,
            ..Default::default()
        },
    ];
    let lights = gp_lights_from_settings(glam::Vec3::new(0.0, 3.0, 4.0), Some(&settings));
    assert_eq!(lights.len(), 4);
    assert_eq!(lights[0].color_type[3], GP_LIGHT_AMBIENT as f32);
    assert!((lights[0].color_type[0] - 0.1).abs() < 1e-6);
    assert_eq!(lights[1].color_type[3], GP_LIGHT_SUN as f32);
    assert!((lights[1].forward_blend[1] - 0.6).abs() < 1e-6);
    assert!((lights[1].forward_blend[2] - 0.8).abs() < 1e-6);
    assert_eq!(lights[2].color_type[3], GP_LIGHT_POINT as f32);
    assert_eq!(lights[2].position_spot[2], 2.0);
    assert_eq!(lights[3].color_type[3], GP_LIGHT_SPOT as f32);
    assert_eq!(lights[3].position_spot[3], 0.0, "area spot_size = cos(pi/2)");
    assert_eq!(lights[3].forward_blend[3], 1.0, "area spot_blend = 1");
    assert!((lights[3].forward_blend[2] - 1.0).abs() < 1e-6);

    let padded = gp_light_array(&lights[..2]);
    assert_eq!(padded[0].color_type[3], GP_LIGHT_AMBIENT as f32);
    assert_eq!(padded[2].color_type[0], -1.0, "sentinel terminates the pool");
    assert_eq!(std::mem::size_of::<GpLight>(), 80);
}

#[test]
fn gp_perceptual_roundtrip_and_known_values() {
    for c in [[0.0, 0.0, 0.0, 1.0], [1.0, 0.5, 0.25, 0.75], [3.0, 0.1, 2.0, 0.0]] {
        let back = gp_perceptual_to_scene(gp_scene_to_perceptual(c));
        for i in 0..4 {
            assert!((back[i] - c[i]).abs() < 1e-5, "roundtrip {c:?} -> {back:?}");
        }
    }
    assert!((gp_scene_to_perceptual([0.5, 0.0, 0.0, 1.0])[0]).abs() < 1e-6);
    assert!((gp_perceptual_to_scene([0.0, 0.0, 0.0, 1.0])[0] - 0.5).abs() < 1e-6);
}

#[test]
fn gp_stroke_wgsl_validates_with_naga() {
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    for (name, src) in [
        ("GP_STROKE_WGSL", GP_STROKE_WGSL),
        ("GP_COMPOSITE_WGSL", GP_COMPOSITE_WGSL),
        ("GP_FILL_WGSL", GP_FILL_WGSL),
        ("GP_MASK_COMBINE_WGSL", GP_MASK_COMBINE_WGSL),
        ("GP_SMAA_EDGE_WGSL", GP_SMAA_EDGE_WGSL),
        ("GP_SMAA_WEIGHT_WGSL", GP_SMAA_WEIGHT_WGSL),
        ("GP_SMAA_BLEND_WGSL", GP_SMAA_BLEND_WGSL),
    ] {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} must parse cleanly: {e:?}"));
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} must pass Naga validation: {e:?}"));
    }
    assert_eq!(GP_LIGHT_MAX, 128);
    assert_eq!(std::mem::size_of::<GpFillUniform>(), 160);
    assert_eq!(std::mem::size_of::<GpStrokeUniform>(), 192);
}

#[test]
fn gp_128_light_pool_accepts_more_than_16_lights() {
    use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
    let mut settings = NprV3Settings::default();
    for i in 0..40 {
        settings.extra_lights.push(GpuExtraLight {
            kind: GpuLightKind::Point,
            position: [i as f32 * 0.1, 0.0, 2.0],
            color: [1.0, 1.0, 1.0],
            intensity: 10.0,
            ..Default::default()
        });
    }
    let lights = gp_lights_from_settings(glam::Vec3::Y, Some(&settings));
    assert_eq!(lights.len(), 41);
    let pool = gp_light_array(&lights);
    assert_eq!(pool.len(), 128);
    assert_eq!(pool[40].color_type[3], GP_LIGHT_POINT as f32);
    assert_eq!(pool[41].color_type[0], -1.0);
}
