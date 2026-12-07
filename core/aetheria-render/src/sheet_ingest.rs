//! Character model sheet panel ingestion, shadow-suppressing matte, sidecar `sheet.json`,
//! and data-driven OKLab palette clustering (Prompt 24 M1, gates T2, T4, T7).

use crate::asset_manifest::compute_sha256_hex;
use crate::oklab::srgb_u8_to_oklab;
pub use crate::sheet_palette::{
    compare_blueprint_palette_delta_e, extract_oklab_palette, format_hex_rgb, oklab_distance,
    parse_hex_rgb, PaletteSlotRule, PaletteSlotRules, SheetPaletteEntry,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;

pub const SHEET_SCHEMA_V1: &str = "aetheria.character-sheet/v1";
pub const MAX_SHEET_PIXELS: u64 = 40_000_000;
pub const MIN_SHEET_DIM: u32 = 16;
pub const MAX_SHEET_BYTES: usize = 64 * 1024 * 1024;

/// Class-B default RGB L1 distance threshold separating character ink/paint from paper.
pub const DEFAULT_MATTE_THRESHOLD: u32 = 110;
/// Class-B upper L1 bound for neutral floor-shadow suppression over paper backgrounds.
pub const SHADOW_SUPPRESS_MAX_L1: u32 = 220;
/// Class-B OKLab lightness floor above which neutral low-chroma pixels are treated as floor shadow.
pub const SHADOW_MIN_LIGHTNESS: f32 = 0.40;
/// Class-B OKLab chromaticity delta ceiling for achromatic floor shadows relative to paper.
pub const SHADOW_MAX_CHROMA_DELTA: f32 = 0.035;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MatteConfig {
    #[serde(default = "default_matte_method")]
    pub method: String,
    #[serde(default = "default_matte_threshold")]
    pub threshold: u32,
    #[serde(default = "default_shadow_mode")]
    pub shadow: String,
}

fn default_matte_method() -> String {
    "bgDistance".to_string()
}
fn default_matte_threshold() -> u32 {
    DEFAULT_MATTE_THRESHOLD
}
fn default_shadow_mode() -> String {
    "suppress".to_string()
}

impl Default for MatteConfig {
    fn default() -> Self {
        Self {
            method: default_matte_method(),
            threshold: default_matte_threshold(),
            shadow: default_shadow_mode(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SheetSourceMeta {
    pub path: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SheetPanelSpec {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw_deg: Option<f32>,
    #[serde(default)]
    pub authoritative: bool,
    /// Inclusive `[min_x, min_y, max_x, max_y]` in source image pixels.
    pub box_px: [u32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_y: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SheetMeasurements {
    pub view_heights_px: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_neck_ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_vs_mirror_back_iou: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSheetSidecar {
    pub schema: String,
    pub id: String,
    pub source: SheetSourceMeta,
    #[serde(default)]
    pub matte: MatteConfig,
    pub panels: Vec<SheetPanelSpec>,
    #[serde(default)]
    pub palette: Vec<SheetPaletteEntry>,
    #[serde(default)]
    pub measurements: SheetMeasurements,
}

pub fn decode_sheet_image_checked(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    if bytes.is_empty() {
        return Err("[PERIKSA] Berkas gambar lembar kosong".into());
    }
    if bytes.len() > MAX_SHEET_BYTES {
        return Err(format!(
            "[PERIKSA] Ukuran berkas {} byte melebihi batas {MAX_SHEET_BYTES}",
            bytes.len()
        ));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("[PERIKSA] Gagal membaca format gambar: {e}"))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| format!("[PERIKSA] Berkas bukan gambar valid: {e}"))?;
    if w < MIN_SHEET_DIM || h < MIN_SHEET_DIM {
        return Err(format!("[PERIKSA] Dimensi gambar {w}x{h} terlalu kecil (minimal {MIN_SHEET_DIM}x{MIN_SHEET_DIM})"));
    }
    if (w as u64) * (h as u64) > MAX_SHEET_PIXELS {
        return Err(format!(
            "[PERIKSA] Resolusi {w}x{h} melebihi batas {MAX_SHEET_PIXELS} piksel"
        ));
    }
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("[PERIKSA] Gagal decode gambar lembar: {e}"))?
        .to_rgba8();
    Ok((img.into_raw(), w, h))
}

pub fn estimate_border_bg_rgb(rgba: &[u8], w: u32, h: u32) -> [u8; 3] {
    let sample = |x: u32, y: u32| -> [u8; 3] {
        let i = ((y.min(h - 1) * w + x.min(w - 1)) as usize) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let pts = [
        sample(0, 0),
        sample(w - 1, 0),
        sample(0, h - 1),
        sample(w - 1, h - 1),
        sample(w / 2, 0),
        sample(w / 2, h - 1),
        sample(0, h / 2),
        sample(w - 1, h / 2),
    ];
    let med = |ch: usize| -> u8 {
        let mut vals: Vec<u8> = pts.iter().map(|p| p[ch]).collect();
        vals.sort_unstable();
        vals[vals.len() / 2]
    };
    [med(0), med(1), med(2)]
}

/// Extracts foreground mask using alpha (when transparent) or shadow-suppressing OKLab/L1 matte.
pub fn extract_shadow_safe_mask(
    rgba: &[u8],
    w: u32,
    h: u32,
    cfg: &MatteConfig,
) -> (Vec<bool>, [u32; 4]) {
    let n = (w as usize) * (h as usize);
    if w == 0 || h == 0 || rgba.len() < n * 4 {
        return (vec![false; n], [0, 0, 0, 0]);
    }
    let has_alpha = rgba.chunks_exact(4).any(|px| px[3] < 245);
    let bg = estimate_border_bg_rgb(rgba, w, h);
    let bg_lab = srgb_u8_to_oklab(bg);
    let suppress_shadow = cfg.shadow.trim().eq_ignore_ascii_case("suppress");
    let thresh = cfg.threshold.clamp(12, 360) as i32;

    let mut mask = vec![false; n];
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            let px = &rgba[idx * 4..idx * 4 + 4];
            let fg = if has_alpha {
                px[3] >= 128
            } else {
                let l1 = (px[0] as i32 - bg[0] as i32).abs()
                    + (px[1] as i32 - bg[1] as i32).abs()
                    + (px[2] as i32 - bg[2] as i32).abs();
                if l1 <= thresh {
                    false
                } else if suppress_shadow && l1 < SHADOW_SUPPRESS_MAX_L1 as i32 {
                    let lab = srgb_u8_to_oklab([px[0], px[1], px[2]]);
                    let d_chroma = (lab.a - bg_lab.a).hypot(lab.b - bg_lab.b);
                    let is_shadow = lab.l < bg_lab.l
                        && lab.l > SHADOW_MIN_LIGHTNESS
                        && lab.chroma() < SHADOW_MAX_CHROMA_DELTA
                        && d_chroma < SHADOW_MAX_CHROMA_DELTA;
                    !is_shadow
                } else {
                    true
                }
            };
            mask[idx] = fg;
            if fg {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    let bbox = if any {
        [min_x, min_y, max_x, max_y]
    } else {
        [0, 0, 0, 0]
    };
    (mask, bbox)
}

pub fn detect_sheet_panels(rgba: &[u8], w: u32, h: u32, cfg: &MatteConfig) -> Vec<SheetPanelSpec> {
    let (mask, _) = extract_shadow_safe_mask(rgba, w, h, cfg);
    let total = (w as usize) * (h as usize);
    let min_area = ((total as f32) * 0.0004).max(16.0) as usize;
    let gap_r = ((w.min(h) as f32) * 0.004).round().clamp(1.0, 4.0) as i32;

    // Dilate slightly ONLY for component grouping so tiny hair/detail islands stay inside their panel
    let mut grouped = vec![false; total];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if mask[(y as u32 * w + x as u32) as usize] {
                for dy in -gap_r..=gap_r {
                    let ny = y + dy;
                    if ny < 0 || ny >= h as i32 {
                        continue;
                    }
                    for dx in -gap_r..=gap_r {
                        let nx = x + dx;
                        if nx >= 0 && nx < w as i32 {
                            grouped[(ny as u32 * w + nx as u32) as usize] = true;
                        }
                    }
                }
            }
        }
    }

    let mut visited = vec![false; total];
    let mut boxes: Vec<[u32; 4]> = Vec::new();
    let mut queue = VecDeque::new();
    for sy in 0..h {
        for sx in 0..w {
            let sidx = (sy * w + sx) as usize;
            if !grouped[sidx] || visited[sidx] {
                continue;
            }
            visited[sidx] = true;
            queue.push_back((sx, sy));
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
            let mut fg_area = 0usize;
            while let Some((cx, cy)) = queue.pop_front() {
                let cidx = (cy * w + cx) as usize;
                if mask[cidx] {
                    fg_area += 1;
                    x0 = x0.min(cx);
                    y0 = y0.min(cy);
                    x1 = x1.max(cx);
                    y1 = y1.max(cy);
                }
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let nidx = (ny * w + nx) as usize;
                        if grouped[nidx] && !visited[nidx] {
                            visited[nidx] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }
            if fg_area >= min_area && x1 >= x0 && y1 >= y0 {
                boxes.push([x0, y0, x1, y1]);
            }
        }
    }

    // Sort cleanly into rows top-to-bottom, then left-to-right within each row
    let mut heights: Vec<u32> = boxes.iter().map(|b| b[3] - b[1] + 1).collect();
    heights.sort_unstable();
    let row_tol = heights
        .get(heights.len() / 2)
        .copied()
        .unwrap_or(32)
        .max(16)
        / 3;
    boxes.sort_by_key(|b| (b[1], b[0]));
    let mut rows: Vec<(u32, Vec<[u32; 4]>)> = Vec::new();
    for b in boxes {
        if let Some(last) = rows.last_mut() {
            if b[1].saturating_sub(last.0) <= row_tol {
                last.1.push(b);
                continue;
            }
        }
        rows.push((b[1], vec![b]));
    }
    let mut ordered = Vec::new();
    for (_, mut row) in rows {
        row.sort_by_key(|b| b[0]);
        ordered.extend(row);
    }

    let max_h = ordered.iter().map(|b| b[3] - b[1] + 1).max().unwrap_or(1);
    ordered
        .into_iter()
        .enumerate()
        .map(|(i, bx)| {
            let ph = bx[3] - bx[1] + 1;
            let is_view = ph as f32 >= max_h as f32 * 0.72;
            SheetPanelSpec {
                id: format!("panel.{:02}", i + 1),
                kind: if is_view {
                    "view".into()
                } else {
                    "panel".into()
                },
                yaw_deg: None,
                authoritative: is_view,
                box_px: bx,
                ground_y: Some(bx[3]),
                engine_expr: None,
                crop_path: None,
                crop_sha256: None,
            }
        })
        .collect()
}

pub fn crop_panel_rgba(
    rgba: &[u8],
    w: u32,
    h: u32,
    box_px: [u32; 4],
    pad: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    if box_px[0] > box_px[2] || box_px[1] > box_px[3] || box_px[2] >= w || box_px[3] >= h {
        return Err(format!(
            "[PERIKSA] Kotak panel {:?} di luar batas gambar {w}x{h}",
            box_px
        ));
    }
    let x0 = box_px[0].saturating_sub(pad);
    let y0 = box_px[1].saturating_sub(pad);
    let x1 = (box_px[2] + pad).min(w - 1);
    let y1 = (box_px[3] + pad).min(h - 1);
    let cw = x1 - x0 + 1;
    let ch = y1 - y0 + 1;
    let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
    for row in 0..ch {
        let src_off = (((y0 + row) * w + x0) as usize) * 4;
        let dst_off = ((row * cw) as usize) * 4;
        let len = (cw as usize) * 4;
        out[dst_off..dst_off + len].copy_from_slice(&rgba[src_off..src_off + len]);
    }
    Ok((out, cw, ch))
}

/// Full workspace sheet ingestion: validates image, respects existing owner-edited `sheet.json`,
/// crops deterministic PNGs into `output_dir/panels/`, extracts OKLab palette via data rules,
/// and writes updated `output_dir/sheet.json`.
pub fn ingest_character_sheet(
    sheet_bytes: &[u8],
    source_rel_path: &str,
    char_id: &str,
    output_dir: &Path,
    rules: &PaletteSlotRules,
) -> Result<CharacterSheetSidecar, String> {
    let clean_id = char_id.trim();
    if clean_id.is_empty()
        || !clean_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("[PERIKSA] id karakter '{}' tidak valid", char_id));
    }
    let (rgba, w, h) = decode_sheet_image_checked(sheet_bytes)?;
    let src_sha = compute_sha256_hex(sheet_bytes);

    let sidecar_path = output_dir.join("sheet.json");
    let existing: Option<CharacterSheetSidecar> = if sidecar_path.is_file() {
        let raw = std::fs::read_to_string(&sidecar_path).map_err(|e| {
            format!(
                "[PERIKSA] Gagal baca sidecar '{}': {e}",
                sidecar_path.display()
            )
        })?;
        let parsed: CharacterSheetSidecar = serde_json::from_str(&raw).map_err(|e| {
            format!(
                "[PERIKSA] JSON sidecar '{}' tidak valid: {e}",
                sidecar_path.display()
            )
        })?;
        Some(parsed)
    } else {
        None
    };

    let matte = existing
        .as_ref()
        .map(|e| e.matte.clone())
        .unwrap_or_default();
    let mut panels = match existing {
        Some(ref ex) if !ex.panels.is_empty() => ex.panels.clone(),
        _ => detect_sheet_panels(&rgba, w, h, &matte),
    };
    if panels.is_empty() {
        return Err("[PERIKSA] Tidak ada panel karakter terdeteksi pada lembar".into());
    }

    let panels_dir = output_dir.join("panels");
    std::fs::create_dir_all(&panels_dir).map_err(|e| {
        format!(
            "[PERIKSA] Gagal membuat direktori '{}': {e}",
            panels_dir.display()
        )
    })?;

    let mut view_heights_px = Vec::new();
    for p in &mut panels {
        let (crop, cw, ch) = crop_panel_rgba(&rgba, w, h, p.box_px, 4)?;
        let png = crate::encode_rgba_png(cw, ch, crop)?;
        let safe_name: String =
            p.id.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
        let rel_crop = format!("panels/{safe_name}.png");
        std::fs::write(output_dir.join(&rel_crop), &png)
            .map_err(|e| format!("[PERIKSA] Gagal tulis crop '{rel_crop}': {e}"))?;
        p.crop_path = Some(rel_crop);
        p.crop_sha256 = Some(compute_sha256_hex(&png));
        if p.kind == "view" {
            view_heights_px.push(p.box_px[3] - p.box_px[1] + 1);
        }
    }

    let (mask, _) = extract_shadow_safe_mask(&rgba, w, h, &matte);
    let palette = extract_oklab_palette(&rgba, w, h, &mask, rules);

    let sidecar = CharacterSheetSidecar {
        schema: SHEET_SCHEMA_V1.to_string(),
        id: clean_id.to_string(),
        source: SheetSourceMeta {
            path: source_rel_path.to_string(),
            sha256: src_sha,
            width: w,
            height: h,
        },
        matte,
        panels,
        palette,
        measurements: SheetMeasurements {
            view_heights_px,
            head_neck_ratio: None,
            front_vs_mirror_back_iou: None,
        },
    };
    let json_txt = serde_json::to_string_pretty(&sidecar)
        .map_err(|e| format!("[PERIKSA] Gagal serialisasi sheet.json: {e}"))?;
    std::fs::write(&sidecar_path, json_txt)
        .map_err(|e| format!("[PERIKSA] Gagal tulis sheet.json: {e}"))?;
    Ok(sidecar)
}

#[cfg(test)]
#[path = "sheet_ingest_tests.rs"]
mod tests;
