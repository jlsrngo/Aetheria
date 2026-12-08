//! Dev-only generic, non-LLM image style extractor (Prompt 35 Batch E).
//!
//! Extracts machine-measurable style signals from ANY reference image (without LLM or network):
//! - Perceptual OKLab k-means palette with generic role indices (no object nouns)
//! - Line ink color from darkest edge-pixel percentile
//! - Relative line width (median ink stroke run-length / figure height)
//! - Luminance shading band count on the largest chromatic region
//!
//! Emits `*.style-target.json` (`aetheria.style-target/v1`, with explicit `null` + honest note
//! for non-extractable body/face/costume shapes) and optionally an engine-loadable
//! `*.style.json` (`aetheria.style/v1`).

use aetheria_render::oklab::{linear_to_srgb_u8, oklab_to_linear_rgb, srgb_u8_to_oklab, Oklab};
use aetheria_render::schema::NprV3Settings;
use aetheria_render::world_catalog::StylePackSpec;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const NON_EXTRACTABLE_NOTE: &str = "ditentukan LLM/manusia, divalidasi metrik";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedLine {
    pub ink_hex: String,
    pub width_frac_of_figure_height: f32,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedShading {
    pub bands: u32,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedProportions {
    pub adult_head_to_body: Option<[f32; 2]>,
    pub chibi_head_to_body: Option<[f32; 2]>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedFace {
    pub iris_diameter_over_face_width: Option<[f32; 2]>,
    pub iris_aspect_w_over_h: Option<[f32; 2]>,
    pub highlights: Option<u32>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedStyleTarget {
    pub schema: String,
    pub reference: String,
    pub line: ExtractedLine,
    pub shading: ExtractedShading,
    pub palette_slots: BTreeMap<String, String>,
    pub proportions: ExtractedProportions,
    pub face: ExtractedFace,
}

fn oklab_de100(a: Oklab, b: Oklab) -> f32 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt() * 100.0
}

fn oklab_to_srgb_u8(lab: Oklab) -> [u8; 3] {
    let lin = oklab_to_linear_rgb(lab);
    [
        linear_to_srgb_u8(lin[0]),
        linear_to_srgb_u8(lin[1]),
        linear_to_srgb_u8(lin[2]),
    ]
}

fn u8_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn estimate_bg_oklab(img: &RgbaImage) -> Oklab {
    let (w, h) = img.dimensions();
    let corners = [
        img.get_pixel(0, 0).0,
        img.get_pixel(w.saturating_sub(1), 0).0,
        img.get_pixel(0, h.saturating_sub(1)).0,
        img.get_pixel(w.saturating_sub(1), h.saturating_sub(1)).0,
    ];
    let mut sum = [0.0f32; 3];
    for c in corners {
        let lab = srgb_u8_to_oklab([c[0], c[1], c[2]]);
        sum[0] += lab.l;
        sum[1] += lab.a;
        sum[2] += lab.b;
    }
    Oklab::new(sum[0] * 0.25, sum[1] * 0.25, sum[2] * 0.25)
}

fn kmeans_oklab(samples: &[Oklab], k: usize) -> Vec<(Oklab, usize)> {
    if samples.is_empty() || k == 0 {
        return Vec::new();
    }
    let k = k.min(samples.len());
    let mut centers = Vec::with_capacity(k);
    centers.push(samples[0]);
    for _ in 1..k {
        let mut best_idx = 0usize;
        let mut best_d = -1.0f32;
        for (i, &s) in samples.iter().enumerate() {
            let min_d = centers
                .iter()
                .map(|&c| {
                    let dl = s.l - c.l;
                    let da = s.a - c.a;
                    let db = s.b - c.b;
                    dl * dl + da * da + db * db
                })
                .fold(f32::INFINITY, f32::min);
            if min_d > best_d {
                best_d = min_d;
                best_idx = i;
            }
        }
        centers.push(samples[best_idx]);
    }

    let mut counts = vec![0usize; k];
    for _ in 0..18 {
        let mut acc = vec![[0.0f64; 3]; k];
        counts.fill(0);
        for &s in samples {
            let mut bi = 0usize;
            let mut bd = f32::INFINITY;
            for (ci, &c) in centers.iter().enumerate() {
                let dl = s.l - c.l;
                let da = s.a - c.a;
                let db = s.b - c.b;
                let d = dl * dl + da * da + db * db;
                if d < bd {
                    bd = d;
                    bi = ci;
                }
            }
            acc[bi][0] += s.l as f64;
            acc[bi][1] += s.a as f64;
            acc[bi][2] += s.b as f64;
            counts[bi] += 1;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let n = counts[ci] as f64;
                centers[ci] = Oklab::new(
                    (acc[ci][0] / n) as f32,
                    (acc[ci][1] / n) as f32,
                    (acc[ci][2] / n) as f32,
                );
            }
        }
    }

    let mut out: Vec<(Oklab, usize)> = centers
        .into_iter()
        .zip(counts)
        .filter(|(_, c)| *c > 0)
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

fn count_luminance_bands(l_values: &[f32]) -> u32 {
    if l_values.len() < 32 {
        return 1;
    }
    const BINS: usize = 40;
    let mut hist = [0.0f32; BINS];
    for &l in l_values {
        let idx = ((l.clamp(0.0, 0.9999)) * BINS as f32) as usize;
        hist[idx] += 1.0;
    }
    let total: f32 = hist.iter().sum();
    if total <= 0.0 {
        return 1;
    }
    let mut smooth = [0.0f32; BINS];
    for i in 0..BINS {
        let prev = if i > 0 { hist[i - 1] } else { hist[i] };
        let next = if i + 1 < BINS { hist[i + 1] } else { hist[i] };
        smooth[i] = (prev * 0.25 + hist[i] * 0.50 + next * 0.25) / total;
    }
    let mut peaks: Vec<usize> = Vec::new();
    for i in 0..BINS {
        let v = smooth[i];
        if v < 0.035 {
            continue;
        }
        let left_ok = i == 0 || v >= smooth[i - 1];
        let right_ok = i + 1 == BINS || v > smooth[i + 1];
        if left_ok && right_ok {
            if let Some(&last_i) = peaks.last() {
                if i - last_i < 2 {
                    if smooth[i] > smooth[last_i] {
                        *peaks.last_mut().unwrap() = i;
                    }
                    continue;
                }
            }
            peaks.push(i);
        }
    }
    (peaks.len() as u32).clamp(1, 8)
}

pub fn extract_style_from_image(img: &RgbaImage, ref_label: &str) -> ExtractedStyleTarget {
    let (w, h) = img.dimensions();
    let bg_lab = estimate_bg_oklab(img);

    let mut labs = vec![Oklab::default(); (w * h) as usize];
    let mut fg_mask = vec![false; (w * h) as usize];
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for y in 0..h {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            let lab = srgb_u8_to_oklab([p[0], p[1], p[2]]);
            let idx = (y * w + x) as usize;
            labs[idx] = lab;
            if p[3] >= 128 && oklab_de100(lab, bg_lab) > 4.0 {
                fg_mask[idx] = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    let fig_h = if max_y >= min_y {
        (max_y - min_y + 1).max(1)
    } else {
        h.max(1)
    };

    // 1. Edge-pixel dark percentile for line ink color (Sobel gradient + silhouette border)
    let mut edge_dark: Vec<(f32, [u8; 3])> = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let idx = (y * w + x) as usize;
            if !fg_mask[idx] {
                continue;
            }
            let lab = labs[idx];
            if lab.l > 0.48 {
                continue;
            }
            let l_l = labs[(y * w + x - 1) as usize].l;
            let l_r = labs[(y * w + x + 1) as usize].l;
            let l_u = labs[((y - 1) * w + x) as usize].l;
            let l_d = labs[((y + 1) * w + x) as usize].l;
            let grad = ((l_r - l_l).powi(2) + (l_d - l_u).powi(2)).sqrt();
            let touches_bg = !fg_mask[(y * w + x - 1) as usize]
                || !fg_mask[(y * w + x + 1) as usize]
                || !fg_mask[((y - 1) * w + x) as usize]
                || !fg_mask[((y + 1) * w + x) as usize];
            if touches_bg || grad > 0.06 {
                let p = img.get_pixel(x, y).0;
                edge_dark.push((lab.l, [p[0], p[1], p[2]]));
            }
        }
    }
    edge_dark.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let take = ((edge_dark.len() as f32 * 0.25).round() as usize)
        .max(16)
        .min(edge_dark.len());
    let ink_rgb = if take > 0 {
        let slice = &edge_dark[..take];
        let mut rs: Vec<u8> = slice.iter().map(|(_, c)| c[0]).collect();
        let mut gs: Vec<u8> = slice.iter().map(|(_, c)| c[1]).collect();
        let mut bs: Vec<u8> = slice.iter().map(|(_, c)| c[2]).collect();
        rs.sort_unstable();
        gs.sort_unstable();
        bs.sort_unstable();
        [rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]]
    } else {
        [32, 24, 24]
    };
    let ink_lab = srgb_u8_to_oklab(ink_rgb);

    // 2. Relative line width via horizontal & vertical stroke run-lengths on ink-colored pixels
    let is_ink_px = |x: u32, y: u32| -> bool {
        let idx = (y * w + x) as usize;
        fg_mask[idx] && oklab_de100(labs[idx], ink_lab) <= 12.0
    };
    let mut run_lens: Vec<u32> = Vec::new();
    let max_stroke_px = ((fig_h as f32 * 0.03).ceil() as u32).clamp(12, 24);
    if max_x >= min_x && max_y >= min_y {
        for y in min_y..=max_y {
            let mut x = min_x;
            while x <= max_x {
                if is_ink_px(x, y) {
                    let s = x;
                    while x <= max_x && is_ink_px(x, y) {
                        x += 1;
                    }
                    let len = x - s;
                    if (1..=max_stroke_px).contains(&len) {
                        run_lens.push(len);
                    }
                } else {
                    x += 1;
                }
            }
        }
        for x in min_x..=max_x {
            let mut y = min_y;
            while y <= max_y {
                if is_ink_px(x, y) {
                    let s = y;
                    while y <= max_y && is_ink_px(x, y) {
                        y += 1;
                    }
                    let len = y - s;
                    if (1..=max_stroke_px).contains(&len) {
                        run_lens.push(len);
                    }
                } else {
                    y += 1;
                }
            }
        }
    }
    let median_line_px = if !run_lens.is_empty() {
        run_lens.sort_unstable();
        run_lens[run_lens.len() / 2] as f32
    } else {
        1.5
    };
    let width_frac = (median_line_px / fig_h as f32 * 100000.0).round() / 100000.0;

    // 3. OKLab k-means palette (non-ink foreground pixels) with generic role indices (no object nouns)
    let mut fg_non_ink: Vec<Oklab> = Vec::new();
    let step = if (w * h) > 250_000 { 2 } else { 1 };
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let idx = (y * w + x) as usize;
            if fg_mask[idx] && oklab_de100(labs[idx], ink_lab) > 10.0 {
                fg_non_ink.push(labs[idx]);
            }
        }
    }
    let clusters = kmeans_oklab(&fg_non_ink, 8);
    let mut palette_slots = BTreeMap::new();
    let mut dom_i = 0usize;
    let mut shd_i = 0usize;
    let mut mid_i = 0usize;
    let mut acc_i = 0usize;
    for (rank, (lab, _cnt)) in clusters.iter().enumerate() {
        let hex = u8_to_hex(oklab_to_srgb_u8(*lab));
        let role = if rank < 2 {
            let r = format!("dominant_{dom_i}");
            dom_i += 1;
            r
        } else if lab.l < 0.45 {
            let r = format!("shadow_{shd_i}");
            shd_i += 1;
            r
        } else if lab.chroma() > 0.08 {
            let r = format!("accent_{acc_i}");
            acc_i += 1;
            r
        } else {
            let r = format!("neutral_mid_{mid_i}");
            mid_i += 1;
            r
        };
        palette_slots.insert(role, hex);
    }

    // 4. Luminance band count on the largest chromatic region (matching largest chromatic cluster hue)
    let primary_chroma = clusters
        .iter()
        .find(|(c, _)| c.chroma() > 0.04)
        .or_else(|| clusters.first())
        .map(|(c, _)| *c);
    let mut region_l = Vec::new();
    if let Some(center) = primary_chroma {
        let c_norm = center.chroma().max(1e-4);
        let (ca, cb) = (center.a / c_norm, center.b / c_norm);
        for &lab in &fg_non_ink {
            let ch = lab.chroma();
            if ch > 0.025 {
                let hue_dot = (lab.a * ca + lab.b * cb) / ch;
                if hue_dot > 0.80 {
                    region_l.push(lab.l);
                }
            }
        }
    }
    let bands = count_luminance_bands(&region_l);

    ExtractedStyleTarget {
        schema: "aetheria.style-target/v1".to_string(),
        reference: ref_label.to_string(),
        line: ExtractedLine {
            ink_hex: u8_to_hex(ink_rgb),
            width_frac_of_figure_height: width_frac,
            note: format!(
                "[auto] darkest edge percentile median RGB {:?}; median stroke {:.1}px on {}px figure",
                ink_rgb, median_line_px, fig_h
            ),
        },
        shading: ExtractedShading {
            bands,
            note: "[auto] OKLab L* histogram peaks on largest chromatic region".to_string(),
        },
        palette_slots,
        proportions: ExtractedProportions {
            adult_head_to_body: None,
            chibi_head_to_body: None,
            note: NON_EXTRACTABLE_NOTE.to_string(),
        },
        face: ExtractedFace {
            iris_diameter_over_face_width: None,
            iris_aspect_w_over_h: None,
            highlights: None,
            note: NON_EXTRACTABLE_NOTE.to_string(),
        },
    }
}

pub fn build_engine_style_pack(id: &str, target: &ExtractedStyleTarget) -> StylePackSpec {
    // Map relative line width (on ~900px 1080p figure) cleanly to engine NprV3 outlineWidthPx in [0.5, 2.5]
    let width_px = (target.line.width_frac_of_figure_height * 450.0).clamp(0.55, 2.50);
    let rim = if target.shading.bands <= 2 { 0.14 } else { 0.45 };
    StylePackSpec {
        schema: "aetheria.style/v1".to_string(),
        id: id.to_string(),
        render_profile: Some("npr_v3".to_string()),
        painterly_strength: Some(0.0),
        npr_v3_settings: Some(NprV3Settings {
            outline_width_px: (width_px * 100.0).round() / 100.0,
            outline_width_scale: None,
            outline_ink_hex: Some(target.line.ink_hex.clone()),
            rim_strength: Some(rim),
            crease_deg: 55.0,
            albedo_edge_thresh: 0.16,
            outline_darken: 0.50,
            shade_steps: target.shading.bands.clamp(1, 8),
        }),
        stage_preset: Some("studio_putih".to_string()),
        palette: target.palette_slots.clone(),
        face_style: None,
        proportions_override: None,
        material_style: None,
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut image_path: Option<PathBuf> = None;
    let mut out_target: Option<PathBuf> = None;
    let mut out_style: Option<PathBuf> = None;
    let mut style_id: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--image" => {
                i += 1;
                image_path = Some(PathBuf::from(&args[i]));
            }
            "--out-target" => {
                i += 1;
                out_target = Some(PathBuf::from(&args[i]));
            }
            "--out-style" => {
                i += 1;
                out_style = Some(PathBuf::from(&args[i]));
            }
            "--id" => {
                i += 1;
                style_id = Some(args[i].clone());
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
        i += 1;
    }

    let img_p = image_path.ok_or("missing required --image <path>")?;
    let img = image::open(&img_p)
        .map_err(|e| format!("failed to open {}: {e}", img_p.display()))?
        .to_rgba8();
    let ref_name = img_p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("reference.png");
    let extracted = extract_style_from_image(&img, ref_name);
    let target_json =
        serde_json::to_string_pretty(&extracted).map_err(|e| format!("serialize target: {e}"))?;
    println!("{target_json}");

    if let Some(ref ot) = out_target {
        if let Some(parent) = ot.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        std::fs::write(ot, &target_json).map_err(|e| format!("write target failed: {e}"))?;
    }
    if let Some(ref os) = out_style {
        let sid = style_id.unwrap_or_else(|| {
            img_p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("extracted_style")
                .to_string()
        });
        let pack = build_engine_style_pack(&sid, &extracted);
        pack.validate()?;
        let pack_json =
            serde_json::to_string_pretty(&pack).map_err(|e| format!("serialize pack: {e}"))?;
        if let Some(parent) = os.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        std::fs::write(os, &pack_json).map_err(|e| format!("write pack failed: {e}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aetheria_render::camera::Camera3D;
    use aetheria_render::mesh::uv_sphere;
    use aetheria_render::renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer};
    use aetheria_render::schema::{derive_cel_shadow, parse_strict_hex_rgb};
    use aetheria_render::world_catalog::resolve_style_pack;
    use glam::{Mat4, Vec3};
    use image::Rgba;

    fn hex_u8(h: &str) -> [u8; 3] {
        let c = parse_strict_hex_rgb(h).unwrap();
        [
            (c[0] * 255.0).round() as u8,
            (c[1] * 255.0).round() as u8,
            (c[2] * 255.0).round() as u8,
        ]
    }

    /// Synthesizes a clean test figure with exact known ink color, stroke thickness,
    /// stepped luminance bands on the primary chromatic block, and secondary flat blocks.
    fn make_synthetic_figure(
        ink_hex: &str,
        stroke_px: u32,
        band_hexes: &[&str],
        accent_hexes: &[&str],
    ) -> RgbaImage {
        let (w, h) = (512u32, 720u32);
        let mut img = RgbaImage::from_pixel(w, h, Rgba([250, 249, 246, 255]));
        let ink = hex_u8(ink_hex);

        // Figure spans y = 60..660 (exact 600 px figure height), x = 116..396 (280 px wide)
        let (fx0, fy0, fx1, fy1) = (116u32, 60u32, 396u32, 660u32);
        let primary_end_y = 480u32; // top 420px is primary multi-band chromatic region
        let band_count = band_hexes.len() as u32;

        for y in fy0..fy1 {
            for x in fx0..fx1 {
                let on_border = x < fx0 + stroke_px
                    || x >= fx1 - stroke_px
                    || y < fy0 + stroke_px
                    || y >= fy1 - stroke_px
                    || (y >= primary_end_y && y < primary_end_y + stroke_px);
                let col = if on_border {
                    ink
                } else if y < primary_end_y {
                    let frac = (x - fx0) as f32 / (fx1 - fx0) as f32;
                    let bi = ((frac * band_count as f32).floor() as u32).min(band_count - 1);
                    hex_u8(band_hexes[bi as usize])
                } else {
                    let frac = (x - fx0) as f32 / (fx1 - fx0) as f32;
                    let ai = ((frac * accent_hexes.len() as f32).floor() as usize)
                        .min(accent_hexes.len() - 1);
                    hex_u8(accent_hexes[ai])
                };
                img.put_pixel(x, y, Rgba([col[0], col[1], col[2], 255]));
            }
        }
        img
    }

    #[test]
    fn style_extract_synthetic_ground_truth_and_roundtrip_render() {
        // Synthetic A: thin warm brown ink (2px / 600px = 0.00333), 2 teal bands
        let img_a = make_synthetic_figure(
            "#2b1910",
            2,
            &["#49a494", "#2a5d58"],
            &["#f0c29c", "#f4d2cb"],
        );
        let ex_a = extract_style_from_image(&img_a, "synthetic_a.png");

        // Synthetic B: thick dark green ink (6px / 600px = 0.01000), 4 crimson bands
        let img_b = make_synthetic_figure(
            "#0b3b24",
            6,
            &["#e85a6f", "#b8364b", "#821f31", "#4f101d"],
            &["#d4d8df", "#6c768a"],
        );
        let ex_b = extract_style_from_image(&img_b, "synthetic_b.png");

        // 1. Verify ink color dE <= 8.0 vs ground truth for both
        let de_ink_a = oklab_de100(
            srgb_u8_to_oklab(hex_u8(&ex_a.line.ink_hex)),
            srgb_u8_to_oklab(hex_u8("#2b1910")),
        );
        let de_ink_b = oklab_de100(
            srgb_u8_to_oklab(hex_u8(&ex_b.line.ink_hex)),
            srgb_u8_to_oklab(hex_u8("#0b3b24")),
        );
        assert!(de_ink_a <= 8.0, "Synthetic A ink dE={de_ink_a:.2} ({})", ex_a.line.ink_hex);
        assert!(de_ink_b <= 8.0, "Synthetic B ink dE={de_ink_b:.2} ({})", ex_b.line.ink_hex);

        // 2. Verify line width within +-30% of ground truth (2/600=0.00333 vs 6/600=0.01000)
        let gt_wa = 2.0 / 600.0;
        let gt_wb = 6.0 / 600.0;
        let err_wa = (ex_a.line.width_frac_of_figure_height - gt_wa).abs() / gt_wa;
        let err_wb = (ex_b.line.width_frac_of_figure_height - gt_wb).abs() / gt_wb;
        assert!(
            err_wa <= 0.30,
            "Synthetic A width {:.5} vs gt {:.5} (err {:.1}%)",
            ex_a.line.width_frac_of_figure_height,
            gt_wa,
            err_wa * 100.0
        );
        assert!(
            err_wb <= 0.30,
            "Synthetic B width {:.5} vs gt {:.5} (err {:.1}%)",
            ex_b.line.width_frac_of_figure_height,
            gt_wb,
            err_wb * 100.0
        );
        assert!(ex_b.line.width_frac_of_figure_height > ex_a.line.width_frac_of_figure_height * 2.0);

        // 3. Verify exact luminance band count (2 vs 4)
        assert_eq!(ex_a.shading.bands, 2, "Synthetic A expected 2 bands");
        assert_eq!(ex_b.shading.bands, 4, "Synthetic B expected 4 bands");

        // 4. Verify palette matches ground-truth primary color within dE <= 8.0
        let min_de_in = |slots: &BTreeMap<String, String>, gt_hex: &str| -> f32 {
            let gt = srgb_u8_to_oklab(hex_u8(gt_hex));
            slots
                .values()
                .map(|h| oklab_de100(srgb_u8_to_oklab(hex_u8(h)), gt))
                .fold(f32::INFINITY, f32::min)
        };
        assert!(min_de_in(&ex_a.palette_slots, "#49a494") <= 8.0);
        assert!(min_de_in(&ex_b.palette_slots, "#e85a6f") <= 8.0);

        // 5. Verify honest null fields for non-extractable proportions & face
        assert!(ex_a.proportions.adult_head_to_body.is_none());
        assert!(ex_a.face.iris_diameter_over_face_width.is_none());
        assert_eq!(ex_a.proportions.note, NON_EXTRACTABLE_NOTE);
        assert_eq!(ex_a.face.note, NON_EXTRACTABLE_NOTE);

        // 6. Verify generated *.style.json loads via `resolve_style_pack` and drives headless wgpu render
        let pack = build_engine_style_pack("extracted_synth_a", &ex_a);
        pack.validate().expect("generated StylePackSpec valid");
        let tmp_root = std::env::temp_dir().join("aetheria_style_extract_test");
        let _ = std::fs::create_dir_all(&tmp_root);
        let style_file = tmp_root.join("extracted_synth_a.style.json");
        std::fs::write(
            &style_file,
            serde_json::to_string_pretty(&pack).unwrap(),
        )
        .expect("write style json");

        let loaded = resolve_style_pack("extracted_synth_a.style.json", Some(&tmp_root))
            .expect("resolve_style_pack must load generated *.style.json");
        let mut renderer = RigRenderer::new().expect("headless RigRenderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.set_npr_v3_settings(loaded.npr_v3_settings.clone());
        let sphere = uv_sphere(0.6, 20, 28);
        renderer.upload_mesh(77, &sphere);
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.0),
            target: Vec3::ZERO,
            fov_deg: 36.0,
            ..Default::default()
        };
        let col = [0.29, 0.64, 0.58, 1.0];
        let rgba = renderer
            .render_frame_rgba(
                256,
                256,
                [0.98, 0.97, 0.95, 1.0],
                Vec3::new(0.5, 0.7, 0.4),
                &cam,
                &[DrawItem {
                    mesh_key: 77,
                    object_id: 2,
                    model: Mat4::IDENTITY,
                    base_color: col,
                    shadow_color: derive_cel_shadow(col),
                    kind: DrawKind::Toon,
                    ..Default::default()
                }],
            )
            .expect("render with extracted style pack");
        assert_eq!(rgba.len(), 256 * 256 * 4);
        let _ = std::fs::remove_dir_all(&tmp_root);
    }
}
