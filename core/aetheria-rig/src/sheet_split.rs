//! Multi-view turnaround character sheet splitter & normalizer (`sheet_split.rs`).
//!
//! Splits a multi-view turnaround sheet (`front`, `3/4 front`, `side`, `3/4 back`, `back`, ...)
//! into calibrated per-angle PNGs (`views/<name>.png`) and `views.json` with:
//! - Automatic background keying + enclosed background hole cleanup
//! - Caption text & disconnected-prop filtering when computing body metrics
//! - Normalized body height (`< 1%` variance) and aligned feet baseline (`< 1 px` drift)
//! - Torso spine `centerline_x_norm` unaffected by asymmetric props/weapons

use crate::sprite_clip::{detect_corner_key_rgb, soft_matte_key_frame, RgbaFrame};
use crate::{decode_rgba_image, encode_rgba_png};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;

fn color_dist(r: u8, g: u8, b: u8, key: [u8; 3]) -> f32 {
    let dr = (r as f32 - key[0] as f32) / 255.0;
    let dg = (g as f32 - key[1] as f32) / 255.0;
    let db = (b as f32 - key[2] as f32) / 255.0;
    (0.30 * dr * dr + 0.59 * dg * dg + 0.11 * db * db).sqrt()
}

fn clear_enclosed_flat_holes(frame: &mut RgbaFrame, key_rgb: [u8; 3], tolerance: f32) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w < 8 || h < 8 {
        return;
    }
    let hole_tol = (tolerance * 0.32).clamp(0.025, 0.055);
    let mut visited = vec![false; w * h];
    let mut queue = VecDeque::new();
    let mut region = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            let sidx = sy * w + sx;
            if visited[sidx] {
                continue;
            }
            let sp = sidx * 4;
            if frame.rgba[sp + 3] <= 128
                || color_dist(frame.rgba[sp], frame.rgba[sp + 1], frame.rgba[sp + 2], key_rgb)
                    > hole_tol
            {
                continue;
            }
            visited[sidx] = true;
            queue.clear();
            region.clear();
            queue.push_back((sx, sy));
            let mut touches_edge = false;
            let mut sum_rgb = [0.0f64; 3];
            while let Some((x, y)) = queue.pop_front() {
                if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                    touches_edge = true;
                }
                let idx = y * w + x;
                let p = idx * 4;
                sum_rgb[0] += frame.rgba[p] as f64;
                sum_rgb[1] += frame.rgba[p + 1] as f64;
                sum_rgb[2] += frame.rgba[p + 2] as f64;
                region.push(idx);
                for (nx, ny) in [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ] {
                    if nx < w && ny < h {
                        let nidx = ny * w + nx;
                        if !visited[nidx] {
                            let np = nidx * 4;
                            if frame.rgba[np + 3] > 128
                                && color_dist(
                                    frame.rgba[np],
                                    frame.rgba[np + 1],
                                    frame.rgba[np + 2],
                                    key_rgb,
                                ) <= hole_tol
                            {
                                visited[nidx] = true;
                                queue.push_back((nx, ny));
                            }
                        }
                    }
                }
            }
            if touches_edge || region.len() < 48 {
                continue;
            }
            let n = region.len() as f64;
            let mean = [sum_rgb[0] / n, sum_rgb[1] / n, sum_rgb[2] / n];
            let mad: f64 = region
                .iter()
                .map(|&idx| {
                    let p = idx * 4;
                    ((frame.rgba[p] as f64 - mean[0]).abs()
                        + (frame.rgba[p + 1] as f64 - mean[1]).abs()
                        + (frame.rgba[p + 2] as f64 - mean[2]).abs())
                        / 3.0
                })
                .sum::<f64>()
                / n;
            if mad <= 7.0 {
                for &idx in &region {
                    let p = idx * 4;
                    frame.rgba[p] = 0;
                    frame.rgba[p + 1] = 0;
                    frame.rgba[p + 2] = 0;
                    frame.rgba[p + 3] = 0;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetViewLabel {
    pub name: String,
    pub angle_deg: f32,
    #[serde(default)]
    pub pitch_deg: f32,
}

#[derive(Debug, Clone)]
pub struct SheetSplitOptions {
    pub expected_views: Option<usize>,
    pub labels: Vec<SheetViewLabel>,
    pub key_rgb: Option<[u8; 3]>,
    pub tolerance: f32,
    pub target_width: u32,
    pub target_height: u32,
    pub body_height_frac: f32,
    pub separate_props: bool,
}

impl Default for SheetSplitOptions {
    fn default() -> Self {
        Self {
            expected_views: None,
            labels: Vec::new(),
            key_rgb: None,
            tolerance: 0.14,
            target_width: 384,
            target_height: 512,
            body_height_frac: 0.86,
            separate_props: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetViewEntry {
    pub name: String,
    pub angle_deg: f32,
    pub pitch_deg: f32,
    pub file: String,
    #[serde(default)]
    pub mask_file: Option<String>,
    pub width: u32,
    pub height: u32,
    pub body_height_px: f32,
    pub foot_baseline_y: f32,
    pub centerline_x_norm: f32,
    pub raw_bbox: [u32; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetExtractedProp {
    pub view_name: String,
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub bbox: [u32; 4],
}

fn default_pixels_per_meter() -> f32 {
    256.0
}

fn default_true() -> bool {
    true
}

fn default_axis_convention() -> String {
    "+Y_up_+Z_front_right_handed".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetSplitManifest {
    pub schema: String,
    pub source_width: u32,
    pub source_height: u32,
    #[serde(default)]
    pub source_hash: String,
    pub key_color_hex: String,
    pub target_size: [u32; 2],
    #[serde(default = "default_pixels_per_meter")]
    pub pixels_per_meter: f32,
    #[serde(default = "default_true")]
    pub ortho: bool,
    #[serde(default = "default_axis_convention")]
    pub axis_convention: String,
    pub max_body_height_variance_pct: f32,
    pub max_baseline_drift_px: f32,
    pub views: Vec<SheetViewEntry>,
    pub extracted_props: Vec<SheetExtractedProp>,
    pub preview_image: String,
}

/// Validates metric alignment tolerances on a `SheetSplitManifest` before SDF / visual-hull reconstruction.
pub fn validate_sheet_split_manifest(
    manifest: &SheetSplitManifest,
    max_height_var_pct: f32,
    max_baseline_drift_px: f32,
) -> Result<(), String> {
    if manifest.views.len() < 2 {
        return Err("[PERIKSA] Manifest sheet_split wajib memuat minimal 2 view terkalibrasi.".into());
    }
    if !manifest.pixels_per_meter.is_finite() || manifest.pixels_per_meter <= 0.0 {
        return Err(format!(
            "[PERIKSA] pixelsPerMeter harus positif & finite, nilai saat ini: {}",
            manifest.pixels_per_meter
        ));
    }
    if !manifest.max_body_height_variance_pct.is_finite()
        || manifest.max_body_height_variance_pct > max_height_var_pct
    {
        return Err(format!(
            "[PERIKSA] Variansi tinggi tubuh antar-view {:.2}% melebihi batas {:.2}%. Rapikan alignment sheet terlebih dahulu.",
            manifest.max_body_height_variance_pct, max_height_var_pct
        ));
    }
    if !manifest.max_baseline_drift_px.is_finite()
        || manifest.max_baseline_drift_px > max_baseline_drift_px
    {
        return Err(format!(
            "[PERIKSA] Drift garis kaki (foot baseline) {:.2} px melebihi batas {:.2} px.",
            manifest.max_baseline_drift_px, max_baseline_drift_px
        ));
    }
    for v in &manifest.views {
        if v.width == 0 || v.height == 0 {
            return Err(format!("[PERIKSA] View '{}' berdimensi 0.", v.name));
        }
        if !v.centerline_x_norm.is_finite() || !(0.1..=0.9).contains(&v.centerline_x_norm) {
            return Err(format!(
                "[PERIKSA] Centerline view '{}' di luar rentang [0.1, 0.9]: {}",
                v.name, v.centerline_x_norm
            ));
        }
    }
    Ok(())
}

#[derive(Clone)]
struct Comp {
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    area: usize,
    pixels: Vec<(u32, u32)>,
}

impl Comp {
    fn width(&self) -> u32 {
        self.max_x - self.min_x + 1
    }

    fn height(&self) -> u32 {
        self.max_y - self.min_y + 1
    }
}

pub fn default_labels_for_count(count: usize) -> Vec<SheetViewLabel> {
    let presets: &[(&str, f32)] = match count {
        2 => &[("front", 0.0), ("back", 180.0)],
        3 => &[("front", 0.0), ("side", 90.0), ("back", 180.0)],
        4 => &[
            ("front", 0.0),
            ("side_right", 90.0),
            ("back", 180.0),
            ("side_left", 270.0),
        ],
        5 => &[
            ("front", 0.0),
            ("three_quarter_front", 45.0),
            ("side", 90.0),
            ("three_quarter_back", 135.0),
            ("back", 180.0),
        ],
        _ => &[],
    };
    if !presets.is_empty() {
        return presets
            .iter()
            .map(|(n, a)| SheetViewLabel {
                name: (*n).to_string(),
                angle_deg: *a,
                pitch_deg: 0.0,
            })
            .collect();
    }
    (0..count.max(1))
        .map(|i| {
            let deg = (i as f32) * (360.0 / count.max(1) as f32);
            SheetViewLabel {
                name: format!("view_{i:02}"),
                angle_deg: deg,
                pitch_deg: 0.0,
            }
        })
        .collect()
}

fn find_connected_components(frame: &RgbaFrame, alpha_thresh: u8) -> Vec<Comp> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut visited = vec![false; w * h];
    let mut comps = Vec::new();
    let mut q = VecDeque::new();

    for y in 0..h {
        for x in 0..w {
            let start = y * w + x;
            if visited[start] || frame.rgba[start * 4 + 3] < alpha_thresh {
                continue;
            }
            visited[start] = true;
            q.push_back((x, y));
            let mut min_x = x as u32;
            let mut max_x = x as u32;
            let mut min_y = y as u32;
            let mut max_y = y as u32;
            let mut pixels = Vec::new();

            while let Some((cx, cy)) = q.pop_front() {
                let xu = cx as u32;
                let yu = cy as u32;
                min_x = min_x.min(xu);
                max_x = max_x.max(xu);
                min_y = min_y.min(yu);
                max_y = max_y.max(yu);
                pixels.push((xu, yu));

                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(h - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(w - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let ni = ny * w + nx;
                        if !visited[ni] && frame.rgba[ni * 4 + 3] >= alpha_thresh {
                            visited[ni] = true;
                            q.push_back((nx, ny));
                        }
                    }
                }
            }
            let area = pixels.len();
            comps.push(Comp {
                min_x,
                min_y,
                max_x,
                max_y,
                area,
                pixels,
            });
        }
    }
    comps
}

fn remove_small_captions_and_weak_shadows(frame: &mut RgbaFrame) {
    // Drop near-transparent drop-shadow fringe pixels cleanly before clustering.
    for px in frame.rgba.chunks_exact_mut(4) {
        if px[3] < 38 {
            px[3] = 0;
        }
    }
    let comps = find_connected_components(frame, 38);
    let max_h = comps.iter().map(Comp::height).max().unwrap_or(0);
    let max_area = comps.iter().map(|c| c.area).max().unwrap_or(0);
    if max_h < 16 || max_area == 0 {
        return;
    }
    let min_keep_area = (max_area / 90).max(24);
    let w = frame.width as usize;
    for comp in comps {
        let is_short_caption = comp.height() <= (max_h / 11).max(12) && comp.area < max_area / 12;
        let is_speck = comp.area < min_keep_area && comp.height() < max_h / 6;
        if is_short_caption || is_speck {
            for &(px, py) in &comp.pixels {
                let idx = ((py as usize) * w + (px as usize)) * 4;
                frame.rgba[idx + 3] = 0;
            }
        }
    }
}

fn split_x_segments(frame: &RgbaFrame, target_count: Option<usize>) -> Vec<[u32; 2]> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut col_cnt = vec![0usize; w];
    for x in 0..w {
        let mut c = 0usize;
        for y in 0..h {
            if frame.rgba[(y * w + x) * 4 + 3] >= 48 {
                c += 1;
            }
        }
        col_cnt[x] = c;
    }

    let mut runs: Vec<[u32; 2]> = Vec::new();
    let mut in_run = false;
    let mut start_x = 0usize;
    for (x, &cnt) in col_cnt.iter().enumerate() {
        if cnt > 0 && !in_run {
            in_run = true;
            start_x = x;
        } else if cnt == 0 && in_run {
            in_run = false;
            runs.push([start_x as u32, (x - 1) as u32]);
        }
    }
    if in_run {
        runs.push([start_x as u32, (w - 1) as u32]);
    }
    if runs.len() <= 1 {
        return runs;
    }

    // Merge tiny internal limb gaps (< 1.5% of image width) first.
    let small_gap = ((w as f32) * 0.012).round() as u32;
    let mut merged: Vec<[u32; 2]> = Vec::with_capacity(runs.len());
    for seg in runs {
        if let Some(last) = merged.last_mut() {
            if seg[0].saturating_sub(last[1] + 1) <= small_gap {
                last[1] = seg[1];
                continue;
            }
        }
        merged.push(seg);
    }

    if let Some(target) = target_count {
        while merged.len() > target && merged.len() >= 2 {
            let mut best_i = 0usize;
            let mut best_gap = u32::MAX;
            for i in 0..merged.len() - 1 {
                let gap = merged[i + 1][0].saturating_sub(merged[i][1] + 1);
                if gap < best_gap {
                    best_gap = gap;
                    best_i = i;
                }
            }
            merged[best_i][1] = merged[best_i + 1][1];
            merged.remove(best_i + 1);
        }
    }
    merged
}

fn compute_body_torso_center_x(body: &Comp) -> f32 {
    let body_h = body.height().max(1) as f32;
    let y_lo = body.min_y + ((body_h * 0.14).round() as u32);
    let y_hi = body.min_y + ((body_h * 0.72).round() as u32);

    let mut row_xs: Vec<Vec<u32>> = vec![Vec::new(); (y_hi.saturating_sub(y_lo) + 1) as usize];
    for &(px, py) in &body.pixels {
        if py >= y_lo && py <= y_hi {
            row_xs[(py - y_lo) as usize].push(px);
        }
    }

    let mut row_medians = Vec::new();
    for xs in &mut row_xs {
        if xs.is_empty() {
            continue;
        }
        xs.sort_unstable();
        row_medians.push(xs[xs.len() / 2] as f32);
    }
    if row_medians.is_empty() {
        return (body.min_x + body.max_x) as f32 * 0.5;
    }
    row_medians.sort_by(|a, b| a.total_cmp(b));
    row_medians[row_medians.len() / 2]
}

fn sample_rgba_bilinear(src: &RgbaFrame, fx: f32, fy: f32) -> [u8; 4] {
    let sw = src.width as i32;
    let sh = src.height as i32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let fetch = |ix: i32, iy: i32| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= sw || iy >= sh {
            return [0.0; 4];
        }
        let p = ((iy as usize) * (sw as usize) + (ix as usize)) * 4;
        let a = src.rgba[p + 3] as f32;
        // Interpolate premultiplied RGB to avoid dark edge haloing.
        [
            src.rgba[p] as f32 * a,
            src.rgba[p + 1] as f32 * a,
            src.rgba[p + 2] as f32 * a,
            a,
        ]
    };
    let p00 = fetch(x0, y0);
    let p10 = fetch(x0 + 1, y0);
    let p01 = fetch(x0, y0 + 1);
    let p11 = fetch(x0 + 1, y0 + 1);
    let mut acc = [0.0f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bot = p01[c] + (p11[c] - p01[c]) * tx;
        acc[c] = top + (bot - top) * ty;
    }
    if acc[3] <= 0.5 {
        return [0, 0, 0, 0];
    }
    [
        (acc[0] / acc[3]).round().clamp(0.0, 255.0) as u8,
        (acc[1] / acc[3]).round().clamp(0.0, 255.0) as u8,
        (acc[2] / acc[3]).round().clamp(0.0, 255.0) as u8,
        acc[3].round().clamp(0.0, 255.0) as u8,
    ]
}

fn draw_preview_strip(
    views_rgba: &[(&SheetViewEntry, Vec<u8>)],
    tw: u32,
    th: u32,
) -> Result<Vec<u8>, String> {
    let n = views_rgba.len().max(1) as u32;
    let strip_w = tw * n;
    let mut strip = vec![0u8; (strip_w as usize) * (th as usize) * 4];
    for (vi, (meta, rgba)) in views_rgba.iter().enumerate() {
        let ox = (vi as u32) * tw;
        for y in 0..th {
            for x in 0..tw {
                let s = ((y * tw + x) * 4) as usize;
                let d = ((y * strip_w + (ox + x)) * 4) as usize;
                let a = rgba[s + 3];
                if a > 12 {
                    strip[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
                } else {
                    // Checkerboard hint for transparent canvas
                    let chk = (((x / 16) + (y / 16)) % 2 == 0) as u8 * 14 + 230;
                    strip[d..d + 4].copy_from_slice(&[chk, chk, chk + 4, 255]);
                }
            }
        }
        // Draw green centerline & cyan foot baseline guide lines for visual QC
        let cx = ((meta.centerline_x_norm * tw as f32).round() as u32).min(tw - 1);
        let fy = (meta.foot_baseline_y.round() as u32).min(th - 1);
        for y in 0..th {
            let d = ((y * strip_w + (ox + cx)) * 4) as usize;
            strip[d..d + 4].copy_from_slice(&[40, 200, 110, 255]);
        }
        for x in 0..tw {
            let d = ((fy * strip_w + (ox + x)) * 4) as usize;
            strip[d..d + 4].copy_from_slice(&[35, 165, 225, 255]);
        }
    }
    encode_rgba_png(strip_w, th, strip)
}

/// Splits and normalizes a turnaround character sheet into `views/*.png` + `views.json`.
pub fn split_character_sheet(
    input_image_path: &Path,
    output_dir: &Path,
    options: &SheetSplitOptions,
) -> Result<SheetSplitManifest, String> {
    let raw_bytes = std::fs::read(input_image_path)
        .map_err(|e| format!("Failed reading sheet '{}': {e}", input_image_path.display()))?;
    let source_hash = crate::asset_manifest::compute_sha256_hex(&raw_bytes);
    let (sw, sh, mut rgba) = decode_rgba_image(&raw_bytes)?;
    let has_alpha_bg = rgba.chunks_exact(4).any(|p| p[3] < 20);
    let mut frame = RgbaFrame {
        width: sw,
        height: sh,
        rgba: std::mem::take(&mut rgba),
    };
    let key_rgb = options
        .key_rgb
        .unwrap_or_else(|| detect_corner_key_rgb(&frame));
    if !has_alpha_bg || options.key_rgb.is_some() {
        soft_matte_key_frame(&mut frame, key_rgb, options.tolerance.clamp(0.05, 0.65));
        clear_enclosed_flat_holes(&mut frame, key_rgb, options.tolerance.clamp(0.05, 0.65));
    }
    remove_small_captions_and_weak_shadows(&mut frame);

    let target_cnt = options.expected_views.or_else(|| {
        if !options.labels.is_empty() {
            Some(options.labels.len())
        } else {
            None
        }
    });
    let segments = split_x_segments(&frame, target_cnt);
    if segments.len() < 2 {
        return Err("[PERIKSA] sheet_split tidak menemukan >= 2 kolom view karakter yang terpisah pada sheet ini.".into());
    }

    let labels = if !options.labels.is_empty() && options.labels.len() >= segments.len() {
        options.labels[..segments.len()].to_vec()
    } else {
        default_labels_for_count(segments.len())
    };

    let tw = options.target_width.clamp(128, 1024);
    let th = options.target_height.clamp(128, 1024);
    let body_h_target = (th as f32) * options.body_height_frac.clamp(0.55, 0.94);
    let foot_baseline_y = th as f32 - ((th as f32 - body_h_target) * 0.5).floor();

    let views_dir = output_dir.join("views");
    std::fs::create_dir_all(&views_dir).map_err(|e| e.to_string())?;
    let masks_dir = output_dir.join("masks");
    std::fs::create_dir_all(&masks_dir).map_err(|e| e.to_string())?;
    let props_dir = output_dir.join("props");
    if options.separate_props {
        std::fs::create_dir_all(&props_dir).map_err(|e| e.to_string())?;
    }

    let w_us = frame.width as usize;
    let h_us = frame.height as usize;
    let mut entries = Vec::with_capacity(segments.len());
    let mut extracted_props = Vec::new();
    let mut preview_inputs: Vec<(SheetViewEntry, Vec<u8>)> = Vec::with_capacity(segments.len());

    for (vi, (&[sx0, sx1], lbl)) in segments.iter().zip(labels.iter()).enumerate() {
        let slice_w = sx1 - sx0 + 1;
        let mut slice_rgba = vec![0u8; (slice_w as usize) * h_us * 4];
        for y in 0..h_us {
            for x in sx0..=sx1 {
                let s = (y * w_us + (x as usize)) * 4;
                let d = (y * (slice_w as usize) + ((x - sx0) as usize)) * 4;
                slice_rgba[d..d + 4].copy_from_slice(&frame.rgba[s..s + 4]);
            }
        }
        let mut slice_frame = RgbaFrame {
            width: slice_w,
            height: frame.height,
            rgba: slice_rgba,
        };
        let mut comps = find_connected_components(&slice_frame, 48);
        if comps.is_empty() {
            continue;
        }
        comps.sort_by_key(|c| std::cmp::Reverse(c.area));
        let main_body = comps.remove(0);

        let min_prop_area = (main_body.area / 65).max(24);
        let mut prop_idx = 0usize;
        for prop in comps {
            if prop.area < min_prop_area {
                continue;
            }
            prop_idx += 1;
            if options.separate_props {
                let pw = prop.width() + 8;
                let ph = prop.height() + 8;
                let mut prgba = vec![0u8; (pw as usize) * (ph as usize) * 4];
                for &(px, py) in &prop.pixels {
                    let s = ((py as usize) * (slice_w as usize) + (px as usize)) * 4;
                    let dx = (px - prop.min_x + 4) as usize;
                    let dy = (py - prop.min_y + 4) as usize;
                    let d = (dy * (pw as usize) + dx) * 4;
                    prgba[d..d + 4].copy_from_slice(&slice_frame.rgba[s..s + 4]);
                    slice_frame.rgba[s + 3] = 0;
                }
                let prop_name = format!("prop_{}_{:02}.png", lbl.name, prop_idx);
                let prop_png = encode_rgba_png(pw, ph, prgba)?;
                std::fs::write(props_dir.join(&prop_name), prop_png).map_err(|e| e.to_string())?;
                extracted_props.push(SheetExtractedProp {
                    view_name: lbl.name.clone(),
                    file: format!("props/{prop_name}"),
                    width: pw,
                    height: ph,
                    bbox: [sx0 + prop.min_x, prop.min_y, prop.width(), prop.height()],
                });
            }
        }

        let raw_body_h = main_body.height().max(1) as f32;
        let torso_cx = compute_body_torso_center_x(&main_body);
        let scale = body_h_target / raw_body_h;

        // Place `torso_cx` cleanly at canvas horizontal center unless clamped when an
        // attached wide prop would overflow horizontally; exact centerline X is recorded.
        let half_w = tw as f32 * 0.5;
        let scaled_min_x = ((main_body.min_x as f32) - torso_cx) * scale + half_w;
        let scaled_max_x = ((main_body.max_x as f32) - torso_cx) * scale + half_w;
        let mut center_dst_x = half_w;
        if scaled_min_x < 4.0 && scaled_max_x - scaled_min_x < tw as f32 - 8.0 {
            center_dst_x += 4.0 - scaled_min_x;
        } else if scaled_max_x > tw as f32 - 5.0 && scaled_max_x - scaled_min_x < tw as f32 - 8.0 {
            center_dst_x -= scaled_max_x - (tw as f32 - 5.0);
        }

        let mut out_rgba = vec![0u8; (tw as usize) * (th as usize) * 4];
        for dy in 0..th {
            let sy = (main_body.max_y as f32) - ((foot_baseline_y - dy as f32) / scale);
            for dx in 0..tw {
                let sx = torso_cx + ((dx as f32 - center_dst_x) / scale);
                let px = sample_rgba_bilinear(&slice_frame, sx, sy);
                let d = ((dy as usize) * (tw as usize) + (dx as usize)) * 4;
                out_rgba[d..d + 4].copy_from_slice(&px);
            }
        }

        // Measure actual opaque height & feet baseline inside normalized output PNG.
        let mut out_min_y = th;
        let mut out_max_y = 0u32;
        for y in 0..th {
            for x in 0..tw {
                if out_rgba[((y * tw + x) * 4 + 3) as usize] >= 48 {
                    out_min_y = out_min_y.min(y);
                    out_max_y = out_max_y.max(y);
                }
            }
        }
        let meas_h = if out_max_y >= out_min_y {
            (out_max_y - out_min_y + 1) as f32
        } else {
            body_h_target
        };
        let meas_foot = if out_max_y >= out_min_y {
            out_max_y as f32
        } else {
            foot_baseline_y
        };

        let file_rel = format!("views/{}.png", lbl.name);
        let view_png = encode_rgba_png(tw, th, out_rgba.clone())?;
        std::fs::write(output_dir.join(&file_rel), view_png).map_err(|e| e.to_string())?;

        let mask_rel = format!("masks/{}.png", lbl.name);
        let mut mask_rgba = Vec::with_capacity(out_rgba.len());
        for px in out_rgba.chunks_exact(4) {
            if px[3] >= 48 {
                mask_rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                mask_rgba.extend_from_slice(&[0, 0, 0, 255]);
            }
        }
        let mask_png = encode_rgba_png(tw, th, mask_rgba)?;
        std::fs::write(output_dir.join(&mask_rel), mask_png).map_err(|e| e.to_string())?;

        let entry = SheetViewEntry {
            name: lbl.name.clone(),
            angle_deg: lbl.angle_deg,
            pitch_deg: lbl.pitch_deg,
            file: file_rel,
            mask_file: Some(mask_rel),
            width: tw,
            height: th,
            body_height_px: meas_h,
            foot_baseline_y: meas_foot,
            centerline_x_norm: (center_dst_x / tw as f32).clamp(0.1, 0.9),
            raw_bbox: [
                sx0 + main_body.min_x,
                main_body.min_y,
                main_body.width(),
                main_body.height(),
            ],
        };
        if vi == entries.len() {
            entries.push(entry.clone());
            preview_inputs.push((entry, out_rgba));
        }
    }

    if entries.len() < 2 {
        return Err("[PERIKSA] sheet_split menghasilkan kurang dari 2 view valid.".into());
    }

    let heights: Vec<f32> = entries.iter().map(|e| e.body_height_px).collect();
    let mean_h = heights.iter().sum::<f32>() / heights.len() as f32;
    let max_h_dev = heights
        .iter()
        .map(|h| (h - mean_h).abs() / mean_h.max(1.0) * 100.0)
        .fold(0.0f32, f32::max);
    let min_f = entries
        .iter()
        .map(|e| e.foot_baseline_y)
        .fold(f32::INFINITY, f32::min);
    let max_f = entries
        .iter()
        .map(|e| e.foot_baseline_y)
        .fold(f32::NEG_INFINITY, f32::max);

    let preview_refs: Vec<(&SheetViewEntry, Vec<u8>)> = preview_inputs
        .iter()
        .map(|(m, buf)| (m, buf.clone()))
        .collect();
    let preview_png = draw_preview_strip(&preview_refs, tw, th)?;
    let preview_rel = "sheet_views_preview.png".to_string();
    std::fs::write(output_dir.join(&preview_rel), preview_png).map_err(|e| e.to_string())?;

    let pixels_per_meter = ((body_h_target / 1.65) * 100.0).round() / 100.0;
    let manifest = SheetSplitManifest {
        schema: "aetheria.sheet_split.v1".to_string(),
        source_width: sw,
        source_height: sh,
        source_hash,
        key_color_hex: format!("#{:02X}{:02X}{:02X}", key_rgb[0], key_rgb[1], key_rgb[2]),
        target_size: [tw, th],
        pixels_per_meter,
        ortho: true,
        axis_convention: default_axis_convention(),
        max_body_height_variance_pct: (max_h_dev * 100.0).round() / 100.0,
        max_baseline_drift_px: ((max_f - min_f) * 100.0).round() / 100.0,
        views: entries,
        extracted_props,
        preview_image: preview_rel,
    };
    let json_txt = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(output_dir.join("views.json"), json_txt).map_err(|e| e.to_string())?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint_rect(rgba: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]) {
        for y in y0.min(h)..y1.min(h) {
            for x in x0.min(w)..x1.min(w) {
                let p = ((y * w + x) * 4) as usize;
                rgba[p..p + 4].copy_from_slice(&col);
            }
        }
    }

    #[test]
    fn splits_five_view_sheet_aligns_baseline_height_and_torso_centerline_with_prop() {
        let tmp = std::env::temp_dir().join(format!("aetheria_sheet_split_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let w = 1000u32;
        let h = 320u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[245, 245, 245, 255]);
        }

        // Draw 5 views with slightly different heights and baseline y, plus caption specks + prop!
        let specs = [
            (70u32, 26u32, 260u32),  // height 234
            (265, 34, 272),          // height 238
            (465, 22, 252),          // height 230
            (665, 30, 266),          // height 236
            (865, 28, 264),          // height 236
        ];
        for (idx, &(cx, y_top, y_bot)) in specs.iter().enumerate() {
            // Head + torso + legs centered at cx
            paint_rect(&mut rgba, w, h, cx - 18, y_top, cx + 18, y_top + 46, [230, 185, 160, 255]);
            paint_rect(&mut rgba, w, h, cx - 24, y_top + 46, cx + 24, y_bot - 95, [215, 85, 80, 255]);
            paint_rect(&mut rgba, w, h, cx - 18, y_bot - 95, cx - 4, y_bot, [65, 90, 145, 255]);
            paint_rect(&mut rgba, w, h, cx + 4, y_bot - 95, cx + 18, y_bot, [65, 90, 145, 255]);
            // Small caption strip under feet (must be ignored!)
            paint_rect(&mut rgba, w, h, cx - 22, y_bot + 18, cx + 22, y_bot + 26, [40, 40, 40, 255]);
            // Asymmetric disconnected basket prop to the right of view #2 (side)!
            if idx == 2 {
                paint_rect(&mut rgba, w, h, cx + 36, y_top + 90, cx + 68, y_top + 140, [175, 130, 65, 255]);
            }
        }

        let sheet_path = tmp.join("sheet.png");
        std::fs::write(&sheet_path, encode_rgba_png(w, h, rgba).unwrap()).unwrap();

        let man = split_character_sheet(
            &sheet_path,
            &tmp,
            &SheetSplitOptions {
                expected_views: Some(5),
                separate_props: true,
                ..Default::default()
            },
        )
        .expect("split sheet");

        assert_eq!(man.views.len(), 5);
        assert_eq!(man.views[0].name, "front");
        assert_eq!(man.views[3].name, "three_quarter_back");
        assert_eq!(man.views[4].name, "back");
        assert!(
            man.max_body_height_variance_pct < 1.0,
            "height variance should be < 1%: {}",
            man.max_body_height_variance_pct
        );
        assert!(
            man.max_baseline_drift_px < 1.0,
            "baseline drift should be < 1 px: {}",
            man.max_baseline_drift_px
        );
        // Torso centerline on view #2 must remain near 0.5 despite prop separation
        assert!((man.views[2].centerline_x_norm - 0.5).abs() < 0.03);
        assert_eq!(man.extracted_props.len(), 1);
        assert!(tmp.join("views.json").is_file());
        assert!(tmp.join(&man.views[3].file).is_file());
        let mask_rel = man.views[3].mask_file.as_ref().expect("maskFile");
        assert!(tmp.join(mask_rel).is_file());
        assert_eq!(man.source_hash.len(), 64);
        assert!(man.pixels_per_meter > 100.0);
        assert!(man.ortho);
        assert!(validate_sheet_split_manifest(&man, 1.0, 1.0).is_ok());

        let mut bad_man = man.clone();
        bad_man.max_baseline_drift_px = 4.2;
        assert!(validate_sheet_split_manifest(&bad_man, 1.5, 1.5).is_err());

        assert!(tmp.join(&man.preview_image).is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
