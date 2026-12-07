use super::*;

fn make_bg(w: u32, h: u32, bg: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&bg);
    }
    out
}

fn fill_ellipse(rgba: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, rx: f32, ry: f32, col: [u8; 4]) {
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 + 0.5 - cx) / rx.max(0.5);
            let dy = (y as f32 + 0.5 - cy) / ry.max(0.5);
            if dx * dx + dy * dy <= 1.0 {
                let i = ((y * w + x) as usize) * 4;
                rgba[i..i + 4].copy_from_slice(&col);
            }
        }
    }
}

fn fill_box(rgba: &mut [u8], w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32, col: [u8; 4]) {
    let ix0 = x0.round().clamp(0.0, w as f32) as u32;
    let iy0 = y0.round().clamp(0.0, h as f32) as u32;
    let ix1 = x1.round().clamp(0.0, w as f32) as u32;
    let iy1 = y1.round().clamp(0.0, h as f32) as u32;
    for y in iy0..iy1 {
        for x in ix0..ix1 {
            let i = ((y * w + x) as usize) * 4;
            rgba[i..i + 4].copy_from_slice(&col);
        }
    }
}

/// Synthetic humanoid figure with optional head scale, leg width scale, side prop, and floor shadow.
fn draw_synth_figure(
    w: u32,
    h: u32,
    cx: f32,
    top_y: f32,
    fig_h: f32,
    head_scale: f32,
    legs_scale: f32,
    with_side_prop: bool,
    with_floor_shadow: bool,
) -> Vec<u8> {
    let mut rgba = make_bg(w, h, [219, 216, 217, 255]);
    if with_floor_shadow {
        fill_ellipse(
            &mut rgba,
            w,
            h,
            cx,
            top_y + fig_h * 0.99,
            fig_h * 0.28,
            fig_h * 0.06,
            [160, 152, 150, 255],
        );
    }
    // Head (0..25% height)
    let hr = fig_h * 0.115 * head_scale;
    fill_ellipse(&mut rgba, w, h, cx, top_y + hr, hr, hr, [118, 76, 55, 255]);
    // Torso (25..55% height)
    fill_box(
        &mut rgba,
        w,
        h,
        cx - fig_h * 0.13,
        top_y + fig_h * 0.24,
        cx + fig_h * 0.13,
        top_y + fig_h * 0.56,
        [177, 55, 59, 255],
    );
    if with_side_prop {
        fill_box(
            &mut rgba,
            w,
            h,
            cx + fig_h * 0.13,
            top_y + fig_h * 0.34,
            cx + fig_h * 0.27,
            top_y + fig_h * 0.52,
            [176, 124, 86, 255],
        );
    }
    // Legs (55..100% height)
    let lw = fig_h * 0.14 * legs_scale;
    fill_box(
        &mut rgba,
        w,
        h,
        cx - lw,
        top_y + fig_h * 0.55,
        cx + lw,
        top_y + fig_h,
        [58, 71, 92, 255],
    );
    rgba
}

#[test]
fn t3a_aspect_ratio_preserved_square_vs_portrait_iou_gte_097() {
    let portrait = draw_synth_figure(160, 320, 80.0, 20.0, 280.0, 1.0, 1.0, false, false);
    let square = draw_synth_figure(256, 256, 128.0, 18.0, 220.0, 1.0, 1.0, false, false);
    let (res, _) = compare_view_pair(
        "view.front",
        0.0,
        &portrait,
        160,
        320,
        &square,
        256,
        256,
        AlignmentMethod::FeetBottomBboxCenter,
        &MatteConfig::default(),
    )
    .unwrap();
    println!("T3a_ASPECT: iou={:.4} bands={:?}", res.iou, res.bands);
    assert!(res.iou >= 0.97, "T3a failed: iou={} < 0.97", res.iou);
}

fn resize_and_shift_rgba(
    src: &[u8],
    sw: u32,
    sh: u32,
    scale: f32,
    pad_left: u32,
    pad_top: u32,
    pad_right: u32,
    pad_bottom: u32,
) -> (Vec<u8>, u32, u32) {
    let img = image::RgbaImage::from_raw(sw, sh, src.to_vec()).expect("rgba");
    let nw = (sw as f32 * scale).round().max(16.0) as u32;
    let nh = (sh as f32 * scale).round().max(16.0) as u32;
    let resized = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::CatmullRom);
    let cw = nw + pad_left + pad_right;
    let ch = nh + pad_top + pad_bottom;
    let mut out = make_bg(cw, ch, [219, 216, 217, 255]);
    for y in 0..nh {
        for x in 0..nw {
            let p = resized.get_pixel(x, y).0;
            let di = (((y + pad_top) * cw + (x + pad_left)) as usize) * 4;
            out[di..di + 4].copy_from_slice(&p);
        }
    }
    (out, cw, ch)
}

#[test]
fn t3b_scale_05x_15x_and_shift_invariance_delta_iou_lte_001() {
    let render = draw_synth_figure(256, 256, 128.0, 16.0, 224.0, 1.0, 1.0, false, false);
    // Realistic model-sheet figure height (~460px) rescaled 0.5x (230px) & 1.5x (690px) + shifted
    let ref_10 = draw_synth_figure(320, 520, 155.0, 30.0, 460.0, 1.0, 1.0, false, false);
    let (ref_05, w05, h05) = resize_and_shift_rgba(&ref_10, 320, 520, 0.5, 19, 11, 9, 17);
    let (ref_15, w15, h15) = resize_and_shift_rgba(&ref_10, 320, 520, 1.5, 37, 23, 15, 29);

    let run = |img: &[u8], w: u32, h: u32| {
        compare_view_pair(
            "v",
            0.0,
            img,
            w,
            h,
            &render,
            256,
            256,
            AlignmentMethod::FeetBottomBboxCenter,
            &MatteConfig::default(),
        )
        .unwrap()
        .0
        .iou
    };
    let i10 = run(&ref_10, 320, 520);
    let i05 = run(&ref_05, w05, h05);
    let i15 = run(&ref_15, w15, h15);
    println!("T3b_INVARIANCE: 1.0x={i10:.4}, 0.5x={i05:.4}, 1.5x={i15:.4}");
    assert!(
        (i10 - i05).abs() <= 0.01,
        "0.5x drift > 0.01: {i10} vs {i05}"
    );
    assert!(
        (i10 - i15).abs() <= 0.01,
        "1.5x drift > 0.01: {i10} vs {i15}"
    );
}

#[test]
fn t3c_floor_shadow_suppressed_iou_gte_097() {
    let clean = draw_synth_figure(200, 320, 100.0, 20.0, 260.0, 1.0, 1.0, false, false);
    let shadowed = draw_synth_figure(200, 320, 100.0, 20.0, 260.0, 1.0, 1.0, false, true);
    let (res, _) = compare_view_pair(
        "view.front",
        0.0,
        &shadowed,
        200,
        320,
        &clean,
        200,
        320,
        AlignmentMethod::FeetBottomBboxCenter,
        &MatteConfig::default(),
    )
    .unwrap();
    println!("T3c_SHADOW: iou={:.4} legs={:.4}", res.iou, res.bands.legs);
    assert!(res.iou >= 0.97, "T3c shadow leaked: iou={}", res.iou);
}

#[test]
fn t3d_and_t3e_counterexamples_drop_correct_band_and_report_under_4kib_deterministic() {
    let base_ref = draw_synth_figure(240, 320, 115.0, 20.0, 260.0, 1.0, 1.0, true, false);
    let exact_ren = draw_synth_figure(256, 256, 128.0, 16.0, 224.0, 1.0, 1.0, true, false);
    let big_head = draw_synth_figure(256, 256, 128.0, 16.0, 224.0, 1.25, 1.0, true, false);
    let wide_legs = draw_synth_figure(256, 256, 128.0, 16.0, 224.0, 1.0, 1.35, true, false);
    let no_prop = draw_synth_figure(256, 256, 128.0, 16.0, 224.0, 1.0, 1.0, false, false);

    let align = AlignmentMethod::FeetBottomMedianTorsoX;
    let m = MatteConfig::default();
    let (ok_e, ov1) = compare_view_pair(
        "view.front",
        0.0,
        &base_ref,
        240,
        320,
        &exact_ren,
        256,
        256,
        align,
        &m,
    )
    .unwrap();
    let (ok_e2, ov2) = compare_view_pair(
        "view.front",
        0.0,
        &base_ref,
        240,
        320,
        &exact_ren,
        256,
        256,
        align,
        &m,
    )
    .unwrap();
    assert_eq!(ok_e, ok_e2);
    assert_eq!(ov1, ov2, "overlay must be bit-exact deterministic");

    let (e_head, _) = compare_view_pair(
        "head_x12", 0.0, &base_ref, 240, 320, &big_head, 256, 256, align, &m,
    )
    .unwrap();
    let (e_legs, _) = compare_view_pair(
        "legs_x13", 0.0, &base_ref, 240, 320, &wide_legs, 256, 256, align, &m,
    )
    .unwrap();
    let (e_prop, _) = compare_view_pair(
        "no_prop", 0.0, &base_ref, 240, 320, &no_prop, 256, 256, align, &m,
    )
    .unwrap();

    println!(
        "T3d_HEAD: base={:.4} -> {:.4} (head band {:.4})",
        ok_e.iou, e_head.iou, e_head.bands.head
    );
    println!(
        "T3d_LEGS: base={:.4} -> {:.4} (legs band {:.4})",
        ok_e.iou, e_legs.iou, e_legs.bands.legs
    );
    println!(
        "T3d_PROP: base={:.4} -> {:.4} (body band {:.4})",
        ok_e.iou, e_prop.iou, e_prop.bands.body
    );

    assert!(ok_e.bands.head - e_head.bands.head >= 0.03);
    assert!(e_head.bands.head < e_head.bands.legs);
    assert!(ok_e.bands.legs - e_legs.bands.legs >= 0.03);
    assert!(e_legs.bands.legs < e_legs.bands.head);
    assert!(ok_e.bands.body - e_prop.bands.body >= 0.03);
    assert!(e_prop.bands.body < e_prop.bands.legs);

    let rep = build_multi_view_report(
        align,
        vec![ok_e, e_head, e_legs, e_prop],
        Some(0.95),
        vec![],
    );
    let bytes = serde_json::to_string(&rep).unwrap().len();
    println!("T3e_JSON_BYTES = {bytes}");
    assert!(bytes <= MAX_VIEW_COMPARE_JSON_BYTES);

    // Mirror base_ref horizontally to simulate true back view (prop on opposite screen side)
    let mut back_ref = vec![0u8; 240 * 320 * 4];
    for y in 0..320usize {
        for x in 0..240usize {
            let si = (y * 240 + x) * 4;
            let di = (y * 240 + (239 - x)) * 4;
            back_ref[di..di + 4].copy_from_slice(&base_ref[si..si + 4]);
        }
    }
    let ceil = compute_consistency_ceiling(&base_ref, 240, 320, &back_ref, 240, 320, align, &m);
    assert!(
        ceil >= 0.97 && ceil <= 1.0,
        "front vs mirrored back ceiling={ceil}"
    );
}
