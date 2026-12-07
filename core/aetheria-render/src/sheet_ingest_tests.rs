use super::*;
use image::ImageEncoder;
use std::collections::BTreeMap;

fn encode_test_png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(rgba, w, h, image::ExtendedColorType::Rgba8)
        .expect("encode test png");
    buf
}

fn fill_rect(rgba: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]) {
    for y in y0.min(h)..y1.min(h) {
        for x in x0.min(w)..x1.min(w) {
            let i = ((y * w + x) as usize) * 4;
            rgba[i..i + 4].copy_from_slice(&col);
        }
    }
}

/// Synthesizes a multi-panel model sheet (5 tall views + 4 smaller panels) with paper background + floor shadow.
fn make_synthetic_sheet(scale: f32) -> (Vec<u8>, u32, u32) {
    let w = (800.0 * scale).round() as u32;
    let h = (500.0 * scale).round() as u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[220, 217, 218, 255]); // neutral paper bg
    }
    let sx = |v: f32| (v * scale).round() as u32;
    let sy = |v: f32| (v * scale).round() as u32;
    // Top row: 5 tall figures + continuous neutral floor shadow strip across all 5 feet!
    fill_rect(
        &mut rgba,
        w,
        h,
        sx(20.0),
        sy(250.0),
        sx(760.0),
        sy(265.0),
        [160, 152, 150, 255],
    );
    for i in 0..5 {
        let bx = 30.0 + i as f32 * 150.0;
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx + 20.0),
            sy(20.0),
            sx(bx + 80.0),
            sy(75.0),
            [120, 75, 55, 255],
        ); // hair
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx + 25.0),
            sy(75.0),
            sx(bx + 75.0),
            sy(105.0),
            [225, 175, 135, 255],
        ); // skin
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx + 15.0),
            sy(105.0),
            sx(bx + 85.0),
            sy(175.0),
            [180, 55, 60, 255],
        ); // shirt
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx + 10.0),
            sy(175.0),
            sx(bx + 90.0),
            sy(258.0),
            [55, 70, 95, 255],
        ); // pants
    }
    // Bottom row: 4 smaller panels
    for j in 0..4 {
        let bx = 40.0 + j as f32 * 180.0;
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx),
            sy(310.0),
            sx(bx + 95.0),
            sy(420.0),
            [120, 75, 55, 255],
        );
        fill_rect(
            &mut rgba,
            w,
            h,
            sx(bx + 18.0),
            sy(340.0),
            sx(bx + 77.0),
            sy(395.0),
            [225, 175, 135, 255],
        );
    }
    (encode_test_png(&rgba, w, h), w, h)
}

#[test]
fn t2_scale_invariance_sidecar_precedence_determinism_and_hostile_rejects() {
    let rules = PaletteSlotRules::load_embedded().expect("rules");
    let (png_100, w100, h100) = make_synthetic_sheet(1.0);
    let (png_50, w50, h50) = make_synthetic_sheet(0.5);
    let (png_150, w150, h150) = make_synthetic_sheet(1.5);

    let uniq = format!(
        "{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let tmp1 = std::env::temp_dir().join(format!("p24_t2_ingest_run1_{uniq}"));
    let tmp2 = std::env::temp_dir().join(format!("p24_t2_ingest_run2_{uniq}"));
    let _ = std::fs::remove_dir_all(&tmp1);
    let _ = std::fs::remove_dir_all(&tmp2);

    let s1 = ingest_character_sheet(&png_100, "refs/s.png", "synth_char", &tmp1, &rules)
        .expect("ingest 1");
    let s2 = ingest_character_sheet(&png_100, "refs/s.png", "synth_char", &tmp2, &rules)
        .expect("ingest 2");
    assert_eq!(
        s1.panels.len(),
        9,
        "5 views + 4 panels without floor shadow merging"
    );
    assert_eq!(s1.measurements.view_heights_px.len(), 5);
    assert_eq!(s1, s2, "determinism across 2 runs");

    // Scale 50% and 150% -> identical panel counts & normalized boxes within +-3%
    let (rgba50, _, _) = decode_sheet_image_checked(&png_50).unwrap();
    let (rgba150, _, _) = decode_sheet_image_checked(&png_150).unwrap();
    let p50 = detect_sheet_panels(&rgba50, w50, h50, &MatteConfig::default());
    let p150 = detect_sheet_panels(&rgba150, w150, h150, &MatteConfig::default());
    assert_eq!(p50.len(), s1.panels.len());
    assert_eq!(p150.len(), s1.panels.len());
    for i in 0..s1.panels.len() {
        let norm = |b: [u32; 4], w: u32, h: u32| {
            [
                b[0] as f32 / w as f32,
                b[1] as f32 / h as f32,
                b[2] as f32 / w as f32,
                b[3] as f32 / h as f32,
            ]
        };
        let n100 = norm(s1.panels[i].box_px, w100, h100);
        let n50 = norm(p50[i].box_px, w50, h50);
        let n150 = norm(p150[i].box_px, w150, h150);
        for k in 0..4 {
            assert!(
                (n100[k] - n50[k]).abs() <= 0.03,
                "50% box drift panel {i} axis {k}"
            );
            assert!(
                (n100[k] - n150[k]).abs() <= 0.03,
                "150% box drift panel {i} axis {k}"
            );
        }
    }

    // Owner-edited sidecar wins over auto-detection
    let mut edited = s1.clone();
    edited.panels.truncate(2);
    edited.panels[0].id = "view.front".into();
    edited.panels[0].yaw_deg = Some(0.0);
    std::fs::write(
        tmp1.join("sheet.json"),
        serde_json::to_string_pretty(&edited).unwrap(),
    )
    .unwrap();
    let reloaded = ingest_character_sheet(&png_100, "refs/s.png", "synth_char", &tmp1, &rules)
        .expect("re-ingest");
    assert_eq!(reloaded.panels.len(), 2);
    assert_eq!(reloaded.panels[0].id, "view.front");
    assert_eq!(reloaded.panels[0].yaw_deg, Some(0.0));

    // Hostile inputs rejected cleanly with [PERIKSA]
    assert!(decode_sheet_image_checked(&[])
        .unwrap_err()
        .contains("[PERIKSA]"));
    assert!(decode_sheet_image_checked(b"not an image")
        .unwrap_err()
        .contains("[PERIKSA]"));
    let tiny_1x1 = encode_test_png(&[255, 0, 0, 255], 1, 1);
    assert!(decode_sheet_image_checked(&tiny_1x1)
        .unwrap_err()
        .contains("[PERIKSA]"));
    assert!(
        ingest_character_sheet(&png_100, "refs/s.png", "../escape", &tmp1, &rules)
            .unwrap_err()
            .contains("[PERIKSA]")
    );

    let _ = std::fs::remove_dir_all(&tmp1);
    let _ = std::fs::remove_dir_all(&tmp2);
}

#[test]
fn t4_and_t7_palette_oklab_determinism_delta_e_and_no_hardcoded_sheet_hex() {
    let rules = PaletteSlotRules::load_embedded().expect("rules");
    let (png, w, h) = make_synthetic_sheet(1.0);
    let (rgba, _, _) = decode_sheet_image_checked(&png).unwrap();
    let (mask, _) = extract_shadow_safe_mask(&rgba, w, h, &MatteConfig::default());
    let mut pal1 = extract_oklab_palette(&rgba, w, h, &mask, &rules);
    let pal2 = extract_oklab_palette(&rgba, w, h, &mask, &rules);
    assert_eq!(pal1, pal2);
    assert!(pal1.len() >= 4);

    let mut bp_map = BTreeMap::new();
    for e in &pal1 {
        bp_map.insert(e.slot.clone(), e.hex.clone());
    }
    let max_de = compare_blueprint_palette_delta_e(&mut pal1, &bp_map);
    assert!(max_de <= 0.03, "T4 deltaE={max_de} > 0.03");

    // T7: zero sheet hex literals in non-test Rust
    let src = include_str!("sheet_ingest.rs");
    for forbidden in [
        "#3a475c", "#764c37", "#b1373b", "#e3ae85", "#b07c56", "#a09896",
    ] {
        assert!(
            !src.contains(forbidden),
            "T7 violated: {forbidden} in sheet_ingest.rs"
        );
    }
}
