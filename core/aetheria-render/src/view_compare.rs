//! Multi-view aspect-preserving silhouette comparison with shadow-safe matte,
//! height-band IoU (`head`, `body`, `legs`), consistency ceiling, and Red/Blue/Gray overlays
//! (Prompt 24 M1, gate T3).

use crate::sheet_ingest::{extract_shadow_safe_mask, MatteConfig};
use serde::{Deserialize, Serialize};

pub const VIEW_COMPARE_SCHEMA_V1: &str = "aetheria.view_compare.v1";
pub const MAX_VIEW_COMPARE_JSON_BYTES: usize = 4096;

/// Class-B normalized comparison canvas dimensions and target figure height.
pub const NORM_W: u32 = 256;
pub const NORM_H: u32 = 256;
pub const NORM_FIG_HEIGHT: f32 = 224.0;
pub const NORM_GROUND_Y: f32 = 240.0;
pub const NORM_CENTER_X: f32 = 128.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlignmentMethod {
    #[serde(rename = "feetBottom+bboxCenter")]
    FeetBottomBboxCenter,
    #[serde(rename = "feetBottom+medianTorsoX")]
    FeetBottomMedianTorsoX,
}

impl AlignmentMethod {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("feetBottom+bboxCenter") => Ok(Self::FeetBottomBboxCenter),
            Some("feetBottom+medianTorsoX") => Ok(Self::FeetBottomMedianTorsoX),
            Some(other) => Err(format!(
                "[PERIKSA] alignment '{}' tidak dikenal (nilai valid: [feetBottom+bboxCenter, feetBottom+medianTorsoX])",
                other
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FeetBottomBboxCenter => "feetBottom+bboxCenter",
            Self::FeetBottomMedianTorsoX => "feetBottom+medianTorsoX",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BandIouScores {
    pub head: f32,
    pub body: f32,
    pub legs: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewCompareEntry {
    pub panel: String,
    pub yaw_deg: f32,
    pub iou: f32,
    pub precision: f32,
    pub recall: f32,
    pub bands: BandIouScores,
    /// Normalized signed edge deltas `[top, bottom, left, right]` (`render - reference`).
    pub edge_delta: [f32; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiViewCompareReport {
    pub schema: String,
    pub alignment: String,
    pub views: Vec<ViewCompareEntry>,
    pub mean_iou: f32,
    pub min_iou: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<f32>,
    #[serde(default)]
    pub overlay_paths: Vec<String>,
}

fn r4(v: f32) -> f32 {
    (v * 10000.0).round() / 10000.0
}

fn compute_anchor_x(mask: &[bool], bbox: [u32; 4], w: u32, alignment: AlignmentMethod) -> f32 {
    let center = 0.5 * (bbox[0] as f32 + bbox[2] as f32 + 1.0);
    if alignment == AlignmentMethod::FeetBottomBboxCenter {
        return center;
    }
    let bh = (bbox[3].saturating_sub(bbox[1]) + 1).max(1) as f32;
    let y0 = (bbox[1] as f32 + 0.25 * bh).floor() as u32;
    let y1 = (bbox[1] as f32 + 0.65 * bh).ceil() as u32;
    let mut xs = Vec::new();
    for y in y0.min(bbox[3])..=y1.min(bbox[3]) {
        for x in bbox[0]..=bbox[2] {
            if mask[(y * w + x) as usize] {
                xs.push(x);
            }
        }
    }
    if xs.is_empty() {
        return center;
    }
    xs.sort_unstable();
    let mid = xs.len() / 2;
    if xs.len() % 2 == 1 {
        xs[mid] as f32 + 0.5
    } else {
        0.5 * (xs[mid - 1] as f32 + xs[mid] as f32) + 0.5
    }
}

fn sample_cov_bilinear(cov: &[f32], w: u32, h: u32, u: f32, v: f32) -> f32 {
    let x0 = u.floor() as i32;
    let y0 = v.floor() as i32;
    let fx = u - x0 as f32;
    let fy = v - y0 as f32;
    let get = |x: i32, y: i32| -> f32 {
        if x >= 0 && x < w as i32 && y >= 0 && y < h as i32 {
            cov[(y as u32 * w + x as u32) as usize]
        } else {
            0.0
        }
    };
    let a = get(x0, y0) * (1.0 - fx) + get(x0 + 1, y0) * fx;
    let b = get(x0, y0 + 1) * (1.0 - fx) + get(x0 + 1, y0 + 1) * fx;
    a * (1.0 - fy) + b * fy
}

/// Estimates continuous `[0, 1]` boundary coverage from a shadow-safe binary mask so anti-aliased
/// paper-background edges do not dilate outward when resampled across 0.5x/1.5x scales.
fn compute_soft_coverage(rgba: &[u8], w: u32, h: u32, mask: &[bool]) -> Vec<f32> {
    let n = (w as usize) * (h as usize);
    let mut cov = vec![0.0f32; n];
    if w == 0 || h == 0 || rgba.len() < n * 4 {
        return cov;
    }
    let has_alpha = rgba.chunks_exact(4).any(|px| px[3] < 245);
    if has_alpha {
        for i in 0..n {
            if mask[i] || rgba[i * 4 + 3] > 8 {
                cov[i] = rgba[i * 4 + 3] as f32 / 255.0;
            }
        }
        return cov;
    }
    let bg = crate::sheet_ingest::estimate_border_bg_rgb(rgba, w, h);
    let l1_at = |idx: usize| -> f32 {
        let p = &rgba[idx * 4..idx * 4 + 4];
        ((p[0] as i32 - bg[0] as i32).abs()
            + (p[1] as i32 - bg[1] as i32).abs()
            + (p[2] as i32 - bg[2] as i32).abs()) as f32
    };
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            if !mask[idx] {
                continue;
            }
            let touches_bg = (x > 0 && !mask[idx - 1])
                || (x + 1 < w && !mask[idx + 1])
                || (y > 0 && !mask[idx - w as usize])
                || (y + 1 < h && !mask[idx + w as usize]);
            if !touches_bg {
                cov[idx] = 1.0;
                continue;
            }
            let cur_l1 = l1_at(idx);
            let mut max_n_l1 = cur_l1;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let ni = (ny * w + nx) as usize;
                    if mask[ni] {
                        max_n_l1 = max_n_l1.max(l1_at(ni));
                    }
                }
            }
            cov[idx] = if max_n_l1 > 1.0 {
                (cur_l1 / max_n_l1).clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
    }
    cov
}

fn normalize_coverage_mask(
    cov: &[f32],
    mask: &[bool],
    bbox: [u32; 4],
    w: u32,
    h: u32,
    alignment: AlignmentMethod,
    mirror_x: bool,
) -> Vec<bool> {
    let n = (NORM_W as usize) * (NORM_H as usize);
    let mut out = vec![false; n];
    if w == 0 || h == 0 || bbox[2] < bbox[0] || bbox[3] < bbox[1] || !mask.iter().any(|&b| b) {
        return out;
    }
    let fig_h = (bbox[3] - bbox[1] + 1).max(1) as f32;
    let scale = NORM_FIG_HEIGHT / fig_h;
    let anchor_x = compute_anchor_x(mask, bbox, w, alignment);
    let ground_y = bbox[3] as f32 + 1.0;

    for cy in 0..NORM_H {
        for cx in 0..NORM_W {
            let mut acc = 0.0f32;
            for sy_off in [0.25f32, 0.75f32] {
                let src_y = ground_y - ((NORM_GROUND_Y - (cy as f32 + sy_off)) / scale);
                for sx_off in [0.25f32, 0.75f32] {
                    let dx = (cx as f32 + sx_off) - NORM_CENTER_X;
                    let signed_dx = if mirror_x { -dx } else { dx };
                    let src_x = anchor_x + (signed_dx / scale);
                    acc += sample_cov_bilinear(cov, w, h, src_x - 0.5, src_y - 0.5);
                }
            }
            out[(cy * NORM_W + cx) as usize] = acc >= 2.0;
        }
    }
    out
}

/// Normalizes a binary foreground mask onto `NORM_W x NORM_H` using **uniform** height scaling
/// (`NORM_FIG_HEIGHT / fig_h`, preserving aspect ratio) and registered feet+X alignment.
pub fn normalize_silhouette_mask(
    mask: &[bool],
    bbox: [u32; 4],
    w: u32,
    h: u32,
    alignment: AlignmentMethod,
    mirror_x: bool,
) -> Vec<bool> {
    let cov: Vec<f32> = mask.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
    normalize_coverage_mask(&cov, mask, bbox, w, h, alignment, mirror_x)
}

fn mask_bbox(mask: &[bool], w: u32, h: u32) -> [u32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if mask[(y * w + x) as usize] {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if any {
        [x0, y0, x1, y1]
    } else {
        [0, 0, 0, 0]
    }
}

fn band_iou(ref_m: &[bool], ren_m: &[bool], y_start: u32, y_end: u32) -> f32 {
    let (mut inter, mut uni) = (0usize, 0usize);
    for y in y_start.min(NORM_H)..y_end.min(NORM_H) {
        let row = (y * NORM_W) as usize;
        for x in 0..NORM_W as usize {
            let a = ref_m[row + x];
            let b = ren_m[row + x];
            if a && b {
                inter += 1;
            }
            if a || b {
                uni += 1;
            }
        }
    }
    if uni == 0 {
        1.0
    } else {
        r4(inter as f32 / uni as f32)
    }
}

/// Compares one reference panel RGBA against one rendered frame RGBA on the uniform normalized canvas.
/// Returns `(ViewCompareEntry, overlay_rgba_256x256)` where Red=ref-only, Blue=render-only, Gray=match.
pub fn compare_view_pair(
    panel_id: &str,
    yaw_deg: f32,
    ref_rgba: &[u8],
    ref_w: u32,
    ref_h: u32,
    ren_rgba: &[u8],
    ren_w: u32,
    ren_h: u32,
    alignment: AlignmentMethod,
    matte: &MatteConfig,
) -> Result<(ViewCompareEntry, Vec<u8>), String> {
    let (ref_raw, ref_bb) = extract_shadow_safe_mask(ref_rgba, ref_w, ref_h, matte);
    let (ren_raw, ren_bb) = extract_shadow_safe_mask(ren_rgba, ren_w, ren_h, matte);
    if !ref_raw.iter().any(|&b| b) {
        return Err(format!(
            "[PERIKSA] Panel referensi '{panel_id}' tidak memiliki foreground"
        ));
    }
    if !ren_raw.iter().any(|&b| b) {
        return Err(format!(
            "[PERIKSA] Render untuk '{panel_id}' tidak memiliki foreground"
        ));
    }
    let ref_cov = compute_soft_coverage(ref_rgba, ref_w, ref_h, &ref_raw);
    let ren_cov = compute_soft_coverage(ren_rgba, ren_w, ren_h, &ren_raw);
    let ref_m = normalize_coverage_mask(&ref_cov, &ref_raw, ref_bb, ref_w, ref_h, alignment, false);
    let ren_m = normalize_coverage_mask(&ren_cov, &ren_raw, ren_bb, ren_w, ren_h, alignment, false);

    let mut inter = 0usize;
    let mut uni = 0usize;
    let mut ref_cnt = 0usize;
    let mut ren_cnt = 0usize;
    let mut overlay = vec![0u8; (NORM_W as usize) * (NORM_H as usize) * 4];
    for i in 0..ref_m.len() {
        let a = ref_m[i];
        let b = ren_m[i];
        if a {
            ref_cnt += 1;
        }
        if b {
            ren_cnt += 1;
        }
        if a && b {
            inter += 1;
        }
        if a || b {
            uni += 1;
        }
        let px = &mut overlay[i * 4..i * 4 + 4];
        match (a, b) {
            (true, true) => px.copy_from_slice(&[152, 158, 168, 255]), // gray intersection
            (true, false) => px.copy_from_slice(&[228, 64, 64, 255]),  // red ref-only
            (false, true) => px.copy_from_slice(&[56, 128, 232, 255]), // blue render-only
            (false, false) => px.copy_from_slice(&[0, 0, 0, 0]),
        }
    }

    let top_y = (NORM_GROUND_Y - NORM_FIG_HEIGHT).round() as u32; // 16
    let b_head_end = top_y + (NORM_FIG_HEIGHT * 0.25).round() as u32; // 72
    let b_body_end = top_y + (NORM_FIG_HEIGHT * 0.55).round() as u32; // 139
    let b_legs_end = (NORM_GROUND_Y.round() as u32 + 1).min(NORM_H);

    let r_bb = mask_bbox(&ref_m, NORM_W, NORM_H);
    let n_bb = mask_bbox(&ren_m, NORM_W, NORM_H);
    let edge_delta = [
        r4((n_bb[1] as f32 - r_bb[1] as f32) / NORM_FIG_HEIGHT),
        r4((n_bb[3] as f32 - r_bb[3] as f32) / NORM_FIG_HEIGHT),
        r4((n_bb[0] as f32 - r_bb[0] as f32) / NORM_W as f32),
        r4((n_bb[2] as f32 - r_bb[2] as f32) / NORM_W as f32),
    ];

    let iou = if uni == 0 {
        0.0
    } else {
        r4(inter as f32 / uni as f32)
    };
    let precision = if ren_cnt == 0 {
        0.0
    } else {
        r4(inter as f32 / ren_cnt as f32)
    };
    let recall = if ref_cnt == 0 {
        0.0
    } else {
        r4(inter as f32 / ref_cnt as f32)
    };
    let bands = BandIouScores {
        head: band_iou(&ref_m, &ren_m, top_y, b_head_end),
        body: band_iou(&ref_m, &ren_m, b_head_end, b_body_end),
        legs: band_iou(&ref_m, &ren_m, b_body_end, b_legs_end),
    };

    Ok((
        ViewCompareEntry {
            panel: panel_id.to_string(),
            yaw_deg,
            iou,
            precision,
            recall,
            bands,
            edge_delta,
        },
        overlay,
    ))
}

/// Computes sheet self-consistency ceiling `IoU(front, mirror_x(back))` on the uniform normalized canvas.
pub fn compute_consistency_ceiling(
    front_rgba: &[u8],
    fw: u32,
    fh: u32,
    back_rgba: &[u8],
    bw: u32,
    bh: u32,
    alignment: AlignmentMethod,
    matte: &MatteConfig,
) -> f32 {
    let (fm_raw, fbb) = extract_shadow_safe_mask(front_rgba, fw, fh, matte);
    let (bm_raw, bbb) = extract_shadow_safe_mask(back_rgba, bw, bh, matte);
    let f_cov = compute_soft_coverage(front_rgba, fw, fh, &fm_raw);
    let b_cov = compute_soft_coverage(back_rgba, bw, bh, &bm_raw);
    let fm = normalize_coverage_mask(&f_cov, &fm_raw, fbb, fw, fh, alignment, false);
    let bm = normalize_coverage_mask(&b_cov, &bm_raw, bbb, bw, bh, alignment, true);
    band_iou(&fm, &bm, 0, NORM_H)
}

pub fn build_multi_view_report(
    alignment: AlignmentMethod,
    views: Vec<ViewCompareEntry>,
    ceiling: Option<f32>,
    overlay_paths: Vec<String>,
) -> MultiViewCompareReport {
    let mean_iou = if views.is_empty() {
        0.0
    } else {
        r4(views.iter().map(|v| v.iou).sum::<f32>() / views.len() as f32)
    };
    let min_iou = views.iter().map(|v| v.iou).fold(f32::INFINITY, f32::min);
    let min_iou = if min_iou.is_finite() {
        r4(min_iou)
    } else {
        0.0
    };
    MultiViewCompareReport {
        schema: VIEW_COMPARE_SCHEMA_V1.to_string(),
        alignment: alignment.as_str().to_string(),
        views,
        mean_iou,
        min_iou,
        ceiling: ceiling.map(r4),
        overlay_paths,
    }
}

#[derive(Debug, Clone)]
pub struct BlindSheetPair {
    pub label: String,
    pub ref_rgba: Vec<u8>,
    pub ref_w: u32,
    pub ref_h: u32,
    pub ren_rgba: Vec<u8>,
    pub ren_w: u32,
    pub ren_h: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlindSheetRowKey {
    pub row: usize,
    pub label: String,
    pub left: String,
    pub right: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlindSheetKey {
    pub schema: String,
    pub seed: u64,
    pub rows: Vec<BlindSheetRowKey>,
}

fn fit_rgba_aspect_tile(rgba: &[u8], w: u32, h: u32, tile: u32) -> Vec<u8> {
    let mut out = vec![235u8; (tile as usize) * (tile as usize) * 4];
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    if w == 0 || h == 0 {
        return out;
    }
    let inner = tile.saturating_sub(8).max(1) as f32;
    let scale = (inner / w as f32).min(inner / h as f32);
    let dw = ((w as f32 * scale).round() as u32).clamp(1, tile);
    let dh = ((h as f32 * scale).round() as u32).clamp(1, tile);
    let ox = (tile - dw) / 2;
    let oy = (tile - dh) / 2;
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) / dh as f32 * h as f32)
            .floor()
            .clamp(0.0, (h - 1) as f32) as u32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) / dw as f32 * w as f32)
                .floor()
                .clamp(0.0, (w - 1) as f32) as u32;
            let si = ((sy * w + sx) as usize) * 4;
            let di = (((oy + y) * tile + (ox + x)) as usize) * 4;
            let a = rgba[si + 3] as f32 / 255.0;
            for c in 0..3 {
                out[di + c] = (rgba[si + c] as f32 * a + 235.0 * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            out[di + 3] = 255;
        }
    }
    out
}

/// Builds a randomized side-by-side blind evaluation sheet (owner QA) plus separate answer key JSON.
pub fn build_blind_comparison_sheet(
    pairs: &[BlindSheetPair],
    seed: u64,
) -> Result<(Vec<u8>, u32, u32, BlindSheetKey), String> {
    if pairs.is_empty() {
        return Err("[PERIKSA] blind comparison sheet butuh >= 1 pasangan panel".into());
    }
    let tile = 256u32;
    let pad = 16u32;
    let out_w = pad * 3 + tile * 2;
    let out_h = pad + (pairs.len() as u32) * (tile + pad);
    let mut canvas = vec![245u8; (out_w as usize) * (out_h as usize) * 4];
    for px in canvas.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    let mut rows = Vec::with_capacity(pairs.len());
    for (idx, pair) in pairs.iter().enumerate() {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let swap = ((z ^ (z >> 31)) & 1) == 1;

        let ref_tile = fit_rgba_aspect_tile(&pair.ref_rgba, pair.ref_w, pair.ref_h, tile);
        let ren_tile = fit_rgba_aspect_tile(&pair.ren_rgba, pair.ren_w, pair.ren_h, tile);
        let (left_tile, right_tile, left_lbl, right_lbl) = if swap {
            (&ren_tile, &ref_tile, "render", "reference")
        } else {
            (&ref_tile, &ren_tile, "reference", "render")
        };

        let row_y = pad + (idx as u32) * (tile + pad);
        for (tx, src) in [(pad, left_tile), (pad * 2 + tile, right_tile)] {
            for y in 0..tile {
                let s_off = (y * tile) as usize * 4;
                let d_off = ((row_y + y) * out_w + tx) as usize * 4;
                canvas[d_off..d_off + (tile as usize) * 4]
                    .copy_from_slice(&src[s_off..s_off + (tile as usize) * 4]);
            }
        }
        rows.push(BlindSheetRowKey {
            row: idx + 1,
            label: pair.label.clone(),
            left: left_lbl.to_string(),
            right: right_lbl.to_string(),
        });
    }

    Ok((
        canvas,
        out_w,
        out_h,
        BlindSheetKey {
            schema: "aetheria.blind_sheet_key.v1".to_string(),
            seed,
            rows,
        },
    ))
}

#[cfg(test)]
#[path = "view_compare_tests.rs"]
mod tests;
