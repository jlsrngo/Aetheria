use super::*;

fn id_vp() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

#[test]
fn cpu_gp_rasterizes_stroke_and_fill() {
    let w = 64u32;
    let h = 64u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let layer = CpuGpLayer {
        opacity: 1.0,
        blend_mode: CpuGpBlendMode::Regular,
        fills: vec![CpuGpFillTriangle {
            p0: [-0.5, -0.5, 0.5],
            p1: [0.5, -0.5, 0.5],
            p2: [0.0, 0.5, 0.5],
            color: [0.0, 1.0, 0.0, 1.0],
            holdout: false,
        }],
        segments: vec![CpuGpStrokeSegment {
            a: [-0.8, 0.0, 0.2],
            b: [0.8, 0.0, 0.2],
            color_a: [1.0, 0.0, 0.0, 1.0],
            color_b: [1.0, 0.0, 0.0, 1.0],
            radius_a: 0.08,
            radius_b: 0.08,
            holdout: false,
        }],
    };
    rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[layer]);
    let center = ((32 * w + 32) * 4) as usize;
    assert!(
        rgba[center] > 200 && rgba[center + 3] > 200,
        "expected red stroke at center: {:?}",
        &rgba[center..center + 4]
    );
    let fill_px = ((40 * w + 32) * 4) as usize;
    assert!(
        rgba[fill_px + 1] > 200 && rgba[fill_px + 3] > 200,
        "expected green fill below center: {:?}",
        &rgba[fill_px..fill_px + 4]
    );
}

#[test]
fn cpu_gp_layer_accumulation_no_joint_double_blend() {
    let w = 64u32;
    let h = 64u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let layer = CpuGpLayer {
        opacity: 1.0,
        blend_mode: CpuGpBlendMode::Regular,
        fills: Vec::new(),
        segments: vec![
            CpuGpStrokeSegment {
                a: [-0.6, 0.0, 0.2],
                b: [0.0, 0.0, 0.2],
                color_a: [1.0, 0.0, 0.0, 0.5],
                color_b: [1.0, 0.0, 0.0, 0.5],
                radius_a: 0.12,
                radius_b: 0.12,
                holdout: false,
            },
            CpuGpStrokeSegment {
                a: [0.0, 0.0, 0.2],
                b: [0.6, 0.0, 0.2],
                color_a: [1.0, 0.0, 0.0, 0.5],
                color_b: [1.0, 0.0, 0.0, 0.5],
                radius_a: 0.12,
                radius_b: 0.12,
                holdout: false,
            },
        ],
    };
    rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[layer]);
    let joint = ((32 * w + 32) * 4) as usize;
    let mid_seg = ((32 * w + 20) * 4) as usize;
    assert_eq!(
        rgba[joint + 3],
        rgba[mid_seg + 3],
        "joint alpha must match mid-segment alpha (no double blend): joint={:?}, mid={:?}",
        &rgba[joint..joint + 4],
        &rgba[mid_seg..mid_seg + 4]
    );
    assert!(
        (rgba[joint + 3] as i32 - 128).abs() <= 2,
        "expected ~0.5 alpha (128), got {}",
        rgba[joint + 3]
    );

    let mut rgba2 = vec![0u8; (w * h * 4) as usize];
    let layer_op = CpuGpLayer {
        opacity: 0.5,
        blend_mode: CpuGpBlendMode::Regular,
        fills: Vec::new(),
        segments: vec![
            CpuGpStrokeSegment {
                a: [-0.6, 0.0, 0.2],
                b: [0.0, 0.0, 0.2],
                color_a: [0.0, 0.0, 1.0, 1.0],
                color_b: [0.0, 0.0, 1.0, 1.0],
                radius_a: 0.12,
                radius_b: 0.12,
                holdout: false,
            },
            CpuGpStrokeSegment {
                a: [0.0, 0.0, 0.2],
                b: [0.6, 0.0, 0.2],
                color_a: [0.0, 0.0, 1.0, 1.0],
                color_b: [0.0, 0.0, 1.0, 1.0],
                radius_a: 0.12,
                radius_b: 0.12,
                holdout: false,
            },
        ],
    };
    rasterize_gp_layers_rgba(&mut rgba2, w, h, id_vp(), 1.0, None, &[layer_op]);
    assert_eq!(rgba2[joint + 3], rgba2[mid_seg + 3]);
    assert!((rgba2[joint + 3] as i32 - 128).abs() <= 2);
}

#[test]
fn cpu_gp_holdout_isolated_per_layer_preserves_upper_layer() {
    let w = 64u32;
    let h = 64u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[40, 80, 120, 255]);
    }

    let lower = CpuGpLayer {
        opacity: 1.0,
        blend_mode: CpuGpBlendMode::Regular,
        fills: vec![
            CpuGpFillTriangle {
                p0: [-1.0, -1.0, 0.5],
                p1: [1.0, -1.0, 0.5],
                p2: [1.0, 1.0, 0.5],
                color: [0.0, 1.0, 0.0, 1.0],
                holdout: false,
            },
            CpuGpFillTriangle {
                p0: [-1.0, -1.0, 0.5],
                p1: [1.0, 1.0, 0.5],
                p2: [-1.0, 1.0, 0.5],
                color: [0.0, 1.0, 0.0, 1.0],
                holdout: false,
            },
        ],
        segments: Vec::new(),
    };

    let holdout_layer = CpuGpLayer {
        opacity: 1.0,
        blend_mode: CpuGpBlendMode::Regular,
        fills: Vec::new(),
        segments: vec![CpuGpStrokeSegment {
            a: [-0.9, 0.0, 0.4],
            b: [0.9, 0.0, 0.4],
            color_a: [0.0, 0.0, 0.0, 1.0],
            color_b: [0.0, 0.0, 0.0, 1.0],
            radius_a: 0.25,
            radius_b: 0.25,
            holdout: true,
        }],
    };

    let upper = CpuGpLayer {
        opacity: 1.0,
        blend_mode: CpuGpBlendMode::Regular,
        fills: Vec::new(),
        segments: vec![CpuGpStrokeSegment {
            a: [0.0, -0.8, 0.2],
            b: [0.0, 0.8, 0.2],
            color_a: [1.0, 0.0, 0.0, 1.0],
            color_b: [1.0, 0.0, 0.0, 1.0],
            radius_a: 0.1,
            radius_b: 0.1,
            holdout: false,
        }],
    };

    rasterize_gp_layers_rgba(&mut rgba, w, h, id_vp(), 1.0, None, &[lower, holdout_layer, upper]);

    let holdout_px = ((32 * w + 12) * 4) as usize;
    assert_eq!(
        &rgba[holdout_px..holdout_px + 4],
        &[40, 80, 120, 255],
        "holdout must restore 3D background without darkening"
    );

    let center_px = ((32 * w + 32) * 4) as usize;
    assert!(
        rgba[center_px] > 240 && rgba[center_px + 1] < 15 && rgba[center_px + 3] == 255,
        "upper layer must be preserved over lower holdout: {:?}",
        &rgba[center_px..center_px + 4]
    );

    let green_px = ((8 * w + 8) * 4) as usize;
    assert!(
        rgba[green_px + 1] > 240 && rgba[green_px] < 15,
        "lower green outside holdout must remain green: {:?}",
        &rgba[green_px..green_px + 4]
    );
}

#[test]
fn cpu_gp_ex_flat_caps_squares_hardness_depth_and_mask() {
    let w = 64u32;
    let h = 64u32;

    let mk_cap_test = |flat: bool| {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let l = CpuGpLayerEx {
            segments_ex: vec![CpuGpSegmentEx {
                a: [-0.25, 0.0, 0.5],
                b: [0.25, 0.0, 0.5],
                color_a: [1.0, 1.0, 1.0, 1.0],
                color_b: [1.0, 1.0, 1.0, 1.0],
                radius_a: 0.25,
                radius_b: 0.25,
                start_cap_flat: flat,
                end_cap_flat: flat,
                ..Default::default()
            }],
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
        buf
    };
    let round_buf = mk_cap_test(false);
    let flat_buf = mk_cap_test(true);
    let cap_ext_px = ((32 * w + 20) * 4) as usize;
    assert!(round_buf[cap_ext_px + 3] > 200, "round cap extends past endpoint");
    assert_eq!(flat_buf[cap_ext_px + 3], 0, "flat cap must clip at endpoint");

    let mut sq_buf = vec![0u8; (w * h * 4) as usize];
    let sq_layer = CpuGpLayerEx {
        segments_ex: vec![CpuGpSegmentEx {
            a: [0.0, 0.0, 0.5],
            b: [0.0, 0.0, 0.5],
            color_a: [0.0, 1.0, 1.0, 1.0],
            color_b: [0.0, 1.0, 1.0, 1.0],
            radius_a: 0.25,
            radius_b: 0.25,
            aspect_ratio: 2.0,
            uv_rotation: 0.0,
            dot_shape: CpuGpDotShape::Square,
            ..Default::default()
        }],
        ..Default::default()
    };
    rasterize_gp_layers_rgba_ex(&mut sq_buf, w, h, id_vp(), 1.0, None, &[sq_layer], &[]);
    let sq_wide = ((32 * w + 38) * 4) as usize;
    let sq_tall = ((38 * w + 32) * 4) as usize;
    assert!(sq_buf[sq_wide + 3] > 200, "wide square covers +6px X");
    assert_eq!(sq_buf[sq_tall + 3], 0, "aspect_ratio=2.0 square clips +6px Y");

    let mut hard_buf = vec![0u8; (w * h * 4) as usize];
    let soft_layer = CpuGpLayerEx {
        segments_ex: vec![CpuGpSegmentEx {
            a: [-0.5, 0.0, 0.5],
            b: [0.5, 0.0, 0.5],
            color_a: [1.0, 0.0, 1.0, 1.0],
            color_b: [1.0, 0.0, 1.0, 1.0],
            radius_a: 0.3125,
            radius_b: 0.3125,
            hardness: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    };
    rasterize_gp_layers_rgba_ex(&mut hard_buf, w, h, id_vp(), 1.0, None, &[soft_layer], &[]);
    let soft_center = ((32 * w + 32) * 4) as usize;
    let soft_mid = ((37 * w + 32) * 4) as usize;
    assert!(
        hard_buf[soft_center + 3] > 170 && hard_buf[soft_mid + 3] < 40,
        "hardness=0.2 must fall off strongly at 0.5*r: center={} mid={}",
        hard_buf[soft_center + 3],
        hard_buf[soft_mid + 3]
    );

    let mut depth_buf_scene = vec![0.6f32; (w * h) as usize];
    for py in 0..h {
        for px in 0..(w / 2) {
            depth_buf_scene[(py * w + px) as usize] = 0.1;
        }
    }
    let mut depth_rgba = vec![0u8; (w * h * 4) as usize];
    let depth_layer = CpuGpLayerEx {
        segments_ex: vec![
            CpuGpSegmentEx {
                a: [-0.8, 0.0, 0.2],
                b: [0.8, 0.0, 0.2],
                color_a: [1.0, 0.0, 0.0, 1.0],
                color_b: [1.0, 0.0, 0.0, 1.0],
                radius_a: 0.12,
                radius_b: 0.12,
                depth_order_3d: true,
                ..Default::default()
            },
            CpuGpSegmentEx {
                a: [0.4, -0.5, 0.5],
                b: [0.4, 0.5, 0.5],
                color_a: [0.0, 0.0, 1.0, 1.0],
                color_b: [0.0, 0.0, 1.0, 1.0],
                radius_a: 0.12,
                radius_b: 0.12,
                depth_order_3d: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    rasterize_gp_layers_rgba_ex(
        &mut depth_rgba,
        w,
        h,
        id_vp(),
        1.0,
        Some(&depth_buf_scene),
        &[depth_layer],
        &[],
    );
    let occluded_px = ((32 * w + 16) * 4) as usize;
    assert_eq!(depth_rgba[occluded_px + 3], 0, "scene depth 0.1 must occlude GP z=0.2");
    let inter_px = ((32 * w + 45) * 4) as usize;
    assert!(
        depth_rgba[inter_px] > 200 && depth_rgba[inter_px + 2] < 20,
        "intra-GP closer z=0.2 must occlude later z=0.5: {:?}",
        &depth_rgba[inter_px..inter_px + 4]
    );

    let mut mask_rgba = vec![0u8; (w * h * 4) as usize];
    let masked_layer = CpuGpLayerEx {
        segments_ex: vec![CpuGpSegmentEx {
            a: [-0.8, 0.0, 0.5],
            b: [0.8, 0.0, 0.5],
            color_a: [1.0, 1.0, 1.0, 1.0],
            color_b: [1.0, 1.0, 1.0, 1.0],
            radius_a: 0.15,
            radius_b: 0.15,
            use_lights: true,
            ..Default::default()
        }],
        masks: vec![
            (
                Vec::new(),
                vec![CpuGpSegmentEx {
                    a: [0.0, -0.8, 0.5],
                    b: [0.0, 0.8, 0.5],
                    color_a: [1.0; 4],
                    color_b: [1.0; 4],
                    radius_a: 0.5,
                    radius_b: 0.5,
                    ..Default::default()
                }],
                false,
            ),
            (
                Vec::new(),
                vec![CpuGpSegmentEx {
                    a: [0.25, -0.5, 0.5],
                    b: [0.25, 0.5, 0.5],
                    color_a: [1.0; 4],
                    color_b: [1.0; 4],
                    radius_a: 0.12,
                    radius_b: 0.12,
                    ..Default::default()
                }],
                true,
            ),
        ],
        ..Default::default()
    };
    let sun = CpuGpLight::sun([0.0, 0.0, -1.0], [1.0, 0.5, 0.25], 1.0);
    rasterize_gp_layers_rgba_ex(&mut mask_rgba, w, h, id_vp(), 1.0, None, &[masked_layer], &[sun]);
    let inside_lit = ((32 * w + 32) * 4) as usize;
    let outside_m1 = ((32 * w + 8) * 4) as usize;
    let punched_m2 = ((32 * w + 40) * 4) as usize;
    assert!(
        mask_rgba[inside_lit] > 240
            && (mask_rgba[inside_lit + 1] as i32 - 128).abs() <= 5
            && mask_rgba[inside_lit + 2] < 80,
        "lit unmasked pixel must match sun tint: {:?}",
        &mask_rgba[inside_lit..inside_lit + 4]
    );
    assert_eq!(mask_rgba[outside_m1 + 3], 0, "clipped outside mask 1");
    assert_eq!(mask_rgba[punched_m2 + 3], 0, "clipped by inverted mask 2");

    let mk_corner = |corner_type: CpuGpCornerType| {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let l = CpuGpLayerEx {
            segments_ex: vec![
                CpuGpSegmentEx {
                    a: [-0.5, 0.0, 0.5],
                    b: [0.0, 0.0, 0.5],
                    next_b: Some([0.0, 0.5, 0.5]),
                    color_a: [1.0, 1.0, 0.0, 1.0],
                    color_b: [1.0, 1.0, 0.0, 1.0],
                    radius_a: 0.25,
                    radius_b: 0.25,
                    corner_type,
                    miter_limit: 0.5,
                    ..Default::default()
                },
                CpuGpSegmentEx {
                    a: [0.0, 0.0, 0.5],
                    b: [0.0, 0.5, 0.5],
                    prev_a: Some([-0.5, 0.0, 0.5]),
                    color_a: [1.0, 1.0, 0.0, 1.0],
                    color_b: [1.0, 1.0, 0.0, 1.0],
                    radius_a: 0.25,
                    radius_b: 0.25,
                    corner_type,
                    miter_limit: 0.5,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
        buf
    };
    let sharp_buf = mk_corner(CpuGpCornerType::Sharp);
    let bevel_buf = mk_corner(CpuGpCornerType::Bevel);
    let corner_px = ((38 * w + 38) * 4) as usize;
    assert!(sharp_buf[corner_px + 3] > 200, "sharp miter must fill outer corner");
    assert_eq!(bevel_buf[corner_px + 3], 0, "bevel must cut outer corner");
}

#[test]
fn cpu_gp_fill_gradient_and_texture_styles() {
    let (w, h) = (64u32, 64u32);
    let mk_quad = |style: CpuGpFillStyle, tex: Option<CpuGpTexture>| {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let l = CpuGpLayerEx {
            fills_ex: vec![
                CpuGpFillEx {
                    tri: CpuGpFillTriangle {
                        p0: [-0.8, -0.8, 0.5],
                        p1: [0.8, -0.8, 0.5],
                        p2: [0.8, 0.8, 0.5],
                        color: [0.0, 0.0, 1.0, 1.0],
                        holdout: false,
                    },
                    uv0: [0.0, 0.0],
                    uv1: [1.0, 0.0],
                    uv2: [1.0, 1.0],
                    fill_style: style,
                    mix_factor: 0.0,
                    mix_color: [1.0, 0.0, 0.0, 1.0],
                    grad_end: [0.0, 1.0, 0.0, 1.0],
                    ..Default::default()
                },
                CpuGpFillEx {
                    tri: CpuGpFillTriangle {
                        p0: [-0.8, -0.8, 0.5],
                        p1: [0.8, 0.8, 0.5],
                        p2: [-0.8, 0.8, 0.5],
                        color: [0.0, 0.0, 1.0, 1.0],
                        holdout: false,
                    },
                    uv0: [0.0, 0.0],
                    uv1: [1.0, 1.0],
                    uv2: [0.0, 1.0],
                    fill_style: style,
                    mix_factor: 0.0,
                    mix_color: [1.0, 0.0, 0.0, 1.0],
                    grad_end: [0.0, 1.0, 0.0, 1.0],
                    ..Default::default()
                },
            ],
            fill_texture: tex,
            ..Default::default()
        };
        rasterize_gp_layers_rgba_ex(&mut buf, w, h, id_vp(), 1.0, None, &[l], &[]);
        buf
    };
    let grad_buf = mk_quad(CpuGpFillStyle::LinearGradient, None);
    let left_px = ((32 * w + 12) * 4) as usize;
    let right_px = ((32 * w + 52) * 4) as usize;
    assert!(grad_buf[left_px] > grad_buf[left_px + 1], "left side redder");
    assert!(grad_buf[right_px + 1] > grad_buf[right_px], "right side greener");

    let tex = CpuGpTexture {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 255, 255, 255, 0, 255, 255,
            255, 0, 255, 255, 255, 0, 255, 255,
        ],
    };
    let tex_buf = mk_quad(CpuGpFillStyle::Texture, Some(tex));
    let mid_px = ((32 * w + 32) * 4) as usize;
    assert!(tex_buf[mid_px] > 240 && tex_buf[mid_px + 1] < 10 && tex_buf[mid_px + 2] > 240);
}
