//! Pure-Rust 2.5D Cut-Out Sheet slicer (`cutout_slice`):
//! 1. Detects exterior background color from corners (`sprite_clip::detect_corner_key_rgb`).
//! 2. Removes exterior background with border-connected soft-matte keying & fringe de-spill,
//!    plus conservative cleanup of large flat enclosed background holes (e.g. bag strap loops).
//! 3. Extracts 8-connected foreground components, filters isolated noise specks, crops each piece
//!    strictly to its own pixels with `4 px` padding -> `parts/part_01.png`, ...
//! 4. Renders `parts_grid.png` with numbered boxes (`#1`, `#2`, ...) and writes `cutout-slices.json`.

use crate::sprite_clip::{detect_corner_key_rgb, soft_matte_key_frame, RgbaFrame};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct CutoutSliceOptions {
    /// Optional explicit background `[r, g, b]` (`None` = auto-detect from 4 corners).
    pub key_rgb: Option<[u8; 3]>,
    /// Background color tolerance (`0.05..=0.65`, default `0.16`).
    pub tolerance: f32,
    /// Padding pixels added around each tight cropped component (default `4`).
    pub padding_px: u32,
    /// Minimum pixel area for a kept component (`None` = auto scaled by image resolution).
    pub min_area_px: Option<usize>,
    /// Optional Pilar 1 OKLab quantization + smooth SVG / crisp `tiny-skia` vectorization pass per part.
    pub vectorize: Option<crate::raster_vectorize::VectorizeOptions>,
}

impl Default for CutoutSliceOptions {
    fn default() -> Self {
        Self {
            key_rgb: None,
            tolerance: 0.11,
            padding_px: 4,
            min_area_px: None,
            vectorize: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutSlicePart {
    pub index: usize,
    pub id: String,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg_file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette_hex: Vec<String>,
    pub bbox: [u32; 4],
    pub width: u32,
    pub height: u32,
    pub area_px: usize,
    pub aspect: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atlas_uv: Option<crate::atlas_packer::UvRect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutSliceManifest {
    pub schema: String,
    pub source_width: u32,
    pub source_height: u32,
    pub key_color_hex: String,
    pub grid_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atlas_file: Option<String>,
    pub parts: Vec<CutoutSlicePart>,
}

fn color_dist(r: u8, g: u8, b: u8, key: [u8; 3]) -> f32 {
    let dr = (r as f32 - key[0] as f32) / 255.0;
    let dg = (g as f32 - key[1] as f32) / 255.0;
    let db = (b as f32 - key[2] as f32) / 255.0;
    (0.30 * dr * dr + 0.59 * dg * dg + 0.11 * db * db).sqrt()
}

/// Removes flat enclosed background loops (such as the interior hole of a sling-bag strap)
/// without disturbing shaded clothes or bright highlights whose pixels vary naturally.
pub(crate) fn clear_enclosed_flat_holes(frame: &mut RgbaFrame, key_rgb: [u8; 3], tolerance: f32) {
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

struct ComponentInfo {
    label: u32,
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    area: usize,
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '#' => [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        _ => [0; 7],
    }
}

fn fill_rect(buf: &mut [u8], w: u32, h: u32, x0: i32, y0: i32, rw: i32, rh: i32, col: [u8; 4]) {
    for y in y0.max(0)..(y0 + rh).min(h as i32) {
        for x in x0.max(0)..(x0 + rw).min(w as i32) {
            let p = ((y as u32 * w + x as u32) * 4) as usize;
            let a = col[3] as f32 / 255.0;
            for c in 0..3 {
                buf[p + c] =
                    (col[c] as f32 * a + buf[p + c] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            }
            buf[p + 3] = 255;
        }
    }
}

fn render_parts_grid(
    frame: &RgbaFrame,
    parts: &[CutoutSlicePart],
) -> Vec<u8> {
    let w = frame.width;
    let h = frame.height;
    let mut canvas = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let chk = ((x / 16) + (y / 16)) & 1;
            let bg = if chk == 0 { 244u8 } else { 230u8 };
            let p = ((y * w + x) * 4) as usize;
            let a = frame.rgba[p + 3] as f32 / 255.0;
            canvas[p] = (frame.rgba[p] as f32 * a + bg as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            canvas[p + 1] =
                (frame.rgba[p + 1] as f32 * a + bg as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            canvas[p + 2] = (frame.rgba[p + 2] as f32 * a + (bg.saturating_sub(4)) as f32 * (1.0 - a))
                .clamp(0.0, 255.0) as u8;
            canvas[p + 3] = 255;
        }
    }

    let palette: [[u8; 4]; 6] = [
        [20, 184, 166, 255],
        [245, 158, 11, 255],
        [244, 63, 94, 255],
        [59, 130, 246, 255],
        [168, 85, 247, 255],
        [16, 185, 129, 255],
    ];

    for (idx, part) in parts.iter().enumerate() {
        let [bx, by, bw, bh] = part.bbox;
        let col = palette[idx % palette.len()];
        let x0 = bx as i32;
        let y0 = by as i32;
        let rw = bw as i32;
        let rh = bh as i32;
        fill_rect(&mut canvas, w, h, x0, y0, rw, 2, col);
        fill_rect(&mut canvas, w, h, x0, y0 + rh - 2, rw, 2, col);
        fill_rect(&mut canvas, w, h, x0, y0, 2, rh, col);
        fill_rect(&mut canvas, w, h, x0 + rw - 2, y0, 2, rh, col);

        let text = format!("#{}", part.index);
        let scale = if w >= 900 { 2 } else { 1 };
        let badge_w = text.len() as i32 * 6 * scale + 6;
        let badge_h = 7 * scale + 6;
        let pill_x = x0.min((w as i32 - badge_w).max(0));
        let pill_y = if y0 >= badge_h { y0 - badge_h } else { y0 + 2 };
        fill_rect(&mut canvas, w, h, pill_x, pill_y, badge_w, badge_h, [17, 24, 39, 235]);
        fill_rect(&mut canvas, w, h, pill_x, pill_y, badge_w, 2, col);

        for (ci, ch) in text.chars().enumerate() {
            let rows = glyph_5x7(ch);
            let gx = pill_x + 4 + ci as i32 * 6 * scale;
            let gy = pill_y + 3;
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..5 {
                    if (bits >> (4 - rx)) & 1 == 1 {
                        fill_rect(
                            &mut canvas,
                            w,
                            h,
                            gx + rx * scale,
                            gy + ry as i32 * scale,
                            scale,
                            scale,
                            [255, 255, 255, 255],
                        );
                    }
                }
            }
        }
    }
    canvas
}

/// Auto-slices a 2.5D character cut-out sheet into isolated transparent PNG files (`parts/part_XX.png`),
/// renders a numbered vision identification map (`parts_grid.png`), and saves `cutout-slices.json`.
pub fn slice_cutout_sheet(
    input_path: &Path,
    out_dir: &Path,
    opts: &CutoutSliceOptions,
) -> Result<CutoutSliceManifest, String> {
    let img = image::open(input_path)
        .map_err(|e| format!("Failed opening cut-out sheet '{}': {}", input_path.display(), e))?;
    let rgba_img = img.to_rgba8();
    let w = rgba_img.width();
    let h = rgba_img.height();
    if w < 16 || h < 16 {
        return Err(format!("Cut-out sheet too small: {}x{}", w, h));
    }
    let mut frame = RgbaFrame {
        width: w,
        height: h,
        rgba: rgba_img.into_raw(),
    };

    // Detect if caller provided a pre-keyed transparent PNG vs opaque backdrop sheet
    let transparent_px = frame.rgba.chunks_exact(4).filter(|p| p[3] < 245).count();
    let total_px = (w as usize) * (h as usize);
    let already_transparent = transparent_px * 100 > total_px * 5;

    let key_rgb = opts.key_rgb.unwrap_or_else(|| detect_corner_key_rgb(&frame));
    if !already_transparent {
        soft_matte_key_frame(&mut frame, key_rgb, opts.tolerance);
        clear_enclosed_flat_holes(&mut frame, key_rgb, opts.tolerance);
    }

    let wu = w as usize;
    let hu = h as usize;
    let min_area = opts.min_area_px.unwrap_or_else(|| (total_px / 14_000).max(56));
    let mut labels = vec![0u32; total_px];
    let mut next_label = 1u32;
    let mut queue = VecDeque::new();
    let mut comps = Vec::new();

    for y in 0..hu {
        for x in 0..wu {
            let sidx = y * wu + x;
            if labels[sidx] != 0 || frame.rgba[sidx * 4 + 3] <= 24 {
                continue;
            }
            let lbl = next_label;
            next_label += 1;
            labels[sidx] = lbl;
            queue.clear();
            queue.push_back((x, y));

            let (mut min_x, mut min_y, mut max_x, mut max_y) = (x as u32, y as u32, x as u32, y as u32);
            let mut area = 0usize;
            while let Some((cx, cy)) = queue.pop_front() {
                area += 1;
                min_x = min_x.min(cx as u32);
                min_y = min_y.min(cy as u32);
                max_x = max_x.max(cx as u32);
                max_y = max_y.max(cy as u32);

                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as i32 + dx;
                        let ny = cy as i32 + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < wu && (ny as usize) < hu {
                            let nidx = ny as usize * wu + nx as usize;
                            if labels[nidx] == 0 && frame.rgba[nidx * 4 + 3] > 24 {
                                labels[nidx] = lbl;
                                queue.push_back((nx as usize, ny as usize));
                            }
                        }
                    }
                }
            }

            if area >= min_area {
                comps.push(ComponentInfo {
                    label: lbl,
                    min_x,
                    min_y,
                    max_x,
                    max_y,
                    area,
                });
            }
        }
    }

    if comps.is_empty() {
        return Err("No distinct cut-out components detected on sheet".to_string());
    }

    // Order left-to-right within coarse horizontal layout rows (~8% sheet height)
    let row_bucket = (h / 12).max(16);
    comps.sort_by_key(|c| (c.min_y / row_bucket, c.min_x, c.min_y));

    let parts_dir = out_dir.join("parts");
    std::fs::create_dir_all(&parts_dir)
        .map_err(|e| format!("Failed creating parts dir '{}': {}", parts_dir.display(), e))?;

    let pad = opts.padding_px.min(24);
    let mut parts_meta = Vec::with_capacity(comps.len());

    for (idx, comp) in comps.iter().enumerate() {
        let num = idx + 1;
        let id = format!("part_{:02}", num);
        let rel_file = format!("parts/{}.png", id);
        let x0 = comp.min_x.saturating_sub(pad);
        let y0 = comp.min_y.saturating_sub(pad);
        let x1 = (comp.max_x + pad).min(w - 1);
        let y1 = (comp.max_y + pad).min(h - 1);
        let pw = x1 - x0 + 1;
        let ph = y1 - y0 + 1;

        let mut sub_rgba = vec![0u8; (pw * ph * 4) as usize];
        for sy in y0..=y1 {
            for sx in x0..=x1 {
                let src_idx = (sy as usize) * wu + (sx as usize);
                let src_lbl = labels[src_idx];
                // Keep exact pixels of this component plus untouched 1px semi-transparent AA fringe
                let allow = if src_lbl == comp.label {
                    true
                } else if src_lbl == 0 && frame.rgba[src_idx * 4 + 3] > 0 {
                    let mut near_comp = false;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            let nx = sx as i32 + dx;
                            let ny = sy as i32 + dy;
                            if nx >= 0 && ny >= 0 && (nx as usize) < wu && (ny as usize) < hu {
                                if labels[ny as usize * wu + nx as usize] == comp.label {
                                    near_comp = true;
                                }
                            }
                        }
                    }
                    near_comp
                } else {
                    false
                };
                if allow {
                    let sp = src_idx * 4;
                    let dp = (((sy - y0) * pw + (sx - x0)) * 4) as usize;
                    sub_rgba[dp..dp + 4].copy_from_slice(&frame.rgba[sp..sp + 4]);
                }
            }
        }

        let (out_w, out_h, out_rgba, svg_file, palette_hex) = if let Some(ref vopts) = opts.vectorize {
            let vres = crate::raster_vectorize::vectorize_rgba_part(pw, ph, &sub_rgba, vopts)?;
            let svg_rel = format!("parts/{}.svg", id);
            std::fs::write(out_dir.join(&svg_rel), vres.svg_text.as_bytes())
                .map_err(|e| format!("Failed writing '{}': {}", svg_rel, e))?;
            (vres.crisp_width, vres.crisp_height, vres.crisp_rgba, Some(svg_rel), vres.palette_hex)
        } else {
            (pw, ph, sub_rgba, None, Vec::new())
        };

        let png = crate::encode_rgba_png(out_w, out_h, out_rgba)?;
        std::fs::write(out_dir.join(&rel_file), png)
            .map_err(|e| format!("Failed writing '{}': {}", rel_file, e))?;

        parts_meta.push(CutoutSlicePart {
            index: num,
            id,
            file: rel_file,
            svg_file,
            palette_hex,
            bbox: [comp.min_x, comp.min_y, comp.max_x - comp.min_x + 1, comp.max_y - comp.min_y + 1],
            width: out_w,
            height: out_h,
            area_px: comp.area,
            aspect: out_w as f32 / out_h.max(1) as f32,
            atlas_uv: None,
        });
    }

    let grid_rgba = render_parts_grid(&frame, &parts_meta);
    let grid_png = crate::encode_rgba_png(w, h, grid_rgba)?;
    std::fs::write(out_dir.join("parts_grid.png"), grid_png)
        .map_err(|e| format!("Failed writing parts_grid.png: {}", e))?;

    let manifest = CutoutSliceManifest {
        schema: "aetheria.cutout_slices.v1".to_string(),
        source_width: w,
        source_height: h,
        key_color_hex: format!("#{:02x}{:02x}{:02x}", key_rgb[0], key_rgb[1], key_rgb[2]),
        grid_preview: "parts_grid.png".to_string(),
        atlas_file: None,
        parts: parts_meta,
    };
    let manifest_txt = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing cutout-slices.json: {}", e))?;
    std::fs::write(out_dir.join("cutout-slices.json"), manifest_txt)
        .map_err(|e| format!("Failed writing cutout-slices.json: {}", e))?;

    Ok(manifest)
}

/// Slices parts and optionally writes a packed atlas with per-part UV metadata.
pub fn slice_cutout_sheet_with_atlas(
    input_path: &Path,
    out_dir: &Path,
    opts: &CutoutSliceOptions,
    max_size: Option<u32>,
) -> Result<CutoutSliceManifest, String> {
    let mut manifest = slice_cutout_sheet(input_path, out_dir, opts)?;
    let Some(max_size) = max_size else { return Ok(manifest) };
    let images = manifest.parts.iter().map(|part| {
        let image = image::open(out_dir.join(&part.file))
            .map_err(|e| format!("Failed opening '{}': {}", part.file, e))?.to_rgba8();
        Ok((image.width(), image.height(), image.into_raw()))
    }).collect::<Result<Vec<_>, String>>()?;
    let atlas = crate::atlas_packer::AtlasPacker { max_size, padding: 1 }.pack(&images)?;
    let file = "cutout-atlas.png".to_string();
    let png = crate::encode_rgba_png(atlas.width, atlas.height, atlas.rgba)?;
    std::fs::write(out_dir.join(&file), png)
        .map_err(|e| format!("Failed writing {}: {}", file, e))?;
    manifest.atlas_file = Some(file);
    for (part, uv) in manifest.parts.iter_mut().zip(atlas.rects) {
        part.atlas_uv = Some(uv);
    }
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing cutout-slices.json: {}", e))?;
    std::fs::write(out_dir.join("cutout-slices.json"), text)
        .map_err(|e| format!("Failed writing cutout-slices.json: {}", e))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutout_slice_extracts_separated_parts_and_clears_enclosed_loop_hole() {
        let w = 180u32;
        let h = 140u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Solid cream background (#f8f3de)
        for px in rgba.chunks_exact_mut(4) {
            px[0] = 248;
            px[1] = 243;
            px[2] = 222;
            px[3] = 255;
        }
        let paint_rect = |buf: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = ((y * w + x) * 4) as usize;
                    buf[p..p + 4].copy_from_slice(&col);
                }
            }
        };
        // Part 1: Head circle/box top-left
        paint_rect(&mut rgba, 20, 15, 65, 55, [215, 160, 125, 255]);
        // Part 2: Torso box center
        paint_rect(&mut rgba, 25, 70, 70, 125, [45, 95, 95, 255]);
        // Part 3: Ring/bag on right containing an enclosed cream loop hole!
        paint_rect(&mut rgba, 110, 25, 160, 110, [130, 88, 52, 255]);
        paint_rect(&mut rgba, 122, 38, 148, 72, [248, 243, 222, 255]);

        let tmp = std::env::temp_dir().join(format!("aetheria_cutout_slice_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        let sheet_path = tmp.join("sheet.png");
        let png = crate::encode_rgba_png(w, h, rgba).expect("encode sheet");
        std::fs::write(&sheet_path, png).expect("write sheet");

        let manifest = slice_cutout_sheet(&sheet_path, &tmp, &CutoutSliceOptions::default())
            .expect("slice sheet");
        assert_eq!(manifest.parts.len(), 3, "expected 3 separated parts");
        assert!(tmp.join("parts_grid.png").is_file());
        assert!(tmp.join("cutout-slices.json").is_file());

        let ring = manifest.parts.iter().find(|p| p.bbox[0] >= 100).expect("ring part");
        let ring_img = image::open(tmp.join(&ring.file)).expect("open ring").to_rgba8();
        let center_px = ring_img.get_pixel(ring_img.width() / 2, ring_img.height() / 3);
        assert_eq!(center_px[3], 0, "enclosed flat cream loop hole must be transparent");

        let atlased = slice_cutout_sheet_with_atlas(
            &sheet_path,
            &tmp,
            &CutoutSliceOptions::default(),
            Some(512),
        )
        .expect("slice with atlas");
        assert_eq!(atlased.atlas_file.as_deref(), Some("cutout-atlas.png"));
        assert!(tmp.join("cutout-atlas.png").is_file());
        assert!(atlased.parts.iter().all(|part| part.atlas_uv.is_some()));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
