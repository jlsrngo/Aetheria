//! Fase D & Tahap 1D — Silhouette Guide, Proportions Auto-Fit & IoU Overlay (`silhouette_qa.rs`).
//!
//! Measures monochrome character silhouettes from reference artwork vs GPU render, auto-fits
//! `RigProportions`, computes IoU & 4-way edge deviations, and generates red-blue diff overlays.

use crate::skeleton::RigProportions;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilhouetteMeasurements {
    pub width: u32,
    pub height: u32,
    pub bbox: [u32; 4],
    pub coverage: f32,
    pub upper_width_ratio: f32,
    pub waist_width_ratio: f32,
    pub lower_width_ratio: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilhouetteCompareReport {
    pub iou: f32,
    pub precision: f32,
    pub recall: f32,
    pub edge_delta_norm: [f32; 4], // [top, bottom, left, right] signed normalized offset
    pub recommended_scale_xz: f32,
}

/// Extracts foreground silhouette mask from straight RGBA8 image (uses alpha when transparent, else
/// falls back to corner background key distance so opaque reference JPEGs/PNGs work seamlessly).
pub fn extract_silhouette_mask(rgba: &[u8], w: u32, h: u32) -> (Vec<bool>, [u32; 4]) {
    let n = (w as usize) * (h as usize);
    if w == 0 || h == 0 || rgba.len() < n * 4 {
        return (vec![false; n], [0, 0, 0, 0]);
    }
    let has_alpha = rgba.chunks_exact(4).any(|px| px[3] < 245);
    let corner_rgb = [rgba[0] as i32, rgba[1] as i32, rgba[2] as i32];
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
                let dr = (px[0] as i32 - corner_rgb[0]).abs();
                let dg = (px[1] as i32 - corner_rgb[1]).abs();
                let db = (px[2] as i32 - corner_rgb[2]).abs();
                dr + dg + db > 42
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

fn scan_row_span(mask: &[bool], w: u32, y: u32) -> f32 {
    let row = &mask[(y * w) as usize..((y + 1) * w) as usize];
    let first = row.iter().position(|&b| b);
    let last = row.iter().rposition(|&b| b);
    match (first, last) {
        (Some(a), Some(b)) => (b - a + 1) as f32,
        _ => 0.0,
    }
}

/// Measures coarse anatomical proportions directly from a front silhouette mask and suggests `RigProportions`.
pub fn auto_fit_proportions_from_silhouette(
    mask: &[bool],
    bbox: [u32; 4],
    w: u32,
    h: u32,
) -> (SilhouetteMeasurements, RigProportions) {
    let fg_count = mask.iter().filter(|&&b| b).count();
    let bh = (bbox[3].saturating_sub(bbox[1]) + 1).max(1) as f32;
    let bw = (bbox[2].saturating_sub(bbox[0]) + 1).max(1) as f32;
    let sample_at = |frac: f32| -> f32 {
        let y = (bbox[1] as f32 + frac * bh)
            .round()
            .clamp(0.0, (h.saturating_sub(1)) as f32) as u32;
        scan_row_span(mask, w, y) / bh
    };
    let upper = sample_at(0.28);
    let waist = sample_at(0.45);
    let lower = sample_at(0.62);

    let mut props = RigProportions::anime_hero();
    let aspect = (bw / bh).clamp(0.22, 0.72);
    props.shoulder_half_width = (props.shoulder_half_width * (aspect / 0.36)).clamp(0.11, 0.24);
    props.hip_half_width =
        (props.hip_half_width * (lower / 0.16).clamp(0.75, 1.35)).clamp(0.08, 0.16);
    props.head_radius =
        (props.head_radius * (sample_at(0.10) / 0.15).clamp(0.8, 1.45)).clamp(0.09, 0.18);

    let meas = SilhouetteMeasurements {
        width: w,
        height: h,
        bbox,
        coverage: fg_count as f32 / (w * h).max(1) as f32,
        upper_width_ratio: upper,
        waist_width_ratio: waist,
        lower_width_ratio: lower,
    };
    (meas, props)
}

/// Computes IoU + 4-edge deviation between `ref_rgba` and `render_rgba` (`w x h`), and outputs a red-blue diff overlay RGBA.
/// Red = only in reference (`under`), Blue = only in render (`over`), Neutral gray-white = overlap.
pub fn compare_silhouettes_with_overlay(
    ref_rgba: &[u8],
    render_rgba: &[u8],
    w: u32,
    h: u32,
) -> Result<(SilhouetteCompareReport, Vec<u8>), String> {
    let n = (w as usize) * (h as usize);
    if w == 0 || h == 0 || ref_rgba.len() < n * 4 || render_rgba.len() < n * 4 {
        return Err("[PERIKSA] silhouette compare buffer ukuran tidak cocok atau kosong".into());
    }
    let (m_ref, b_ref) = extract_silhouette_mask(ref_rgba, w, h);
    let (m_ren, b_ren) = extract_silhouette_mask(render_rgba, w, h);

    let mut inter = 0usize;
    let mut union = 0usize;
    let mut ref_cnt = 0usize;
    let mut ren_cnt = 0usize;
    let mut overlay = vec![0u8; n * 4];

    for i in 0..n {
        let a = m_ref[i];
        let b = m_ren[i];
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
            union += 1;
        }

        let px = match (a, b) {
            (true, true) => [224, 224, 228, 255],
            (true, false) => [235, 64, 64, 255], // Missing vs ref -> red
            (false, true) => [64, 128, 240, 255], // Excess vs ref -> blue
            (false, false) => [20, 22, 26, 255],
        };
        overlay[i * 4..i * 4 + 4].copy_from_slice(&px);
    }

    let iou = if union > 0 {
        inter as f32 / union as f32
    } else {
        0.0
    };
    let precision = if ren_cnt > 0 {
        inter as f32 / ren_cnt as f32
    } else {
        0.0
    };
    let recall = if ref_cnt > 0 {
        inter as f32 / ref_cnt as f32
    } else {
        0.0
    };
    let wf = w as f32;
    let hf = h as f32;
    let edge_delta_norm = [
        (b_ren[1] as f32 - b_ref[1] as f32) / hf,
        (b_ren[3] as f32 - b_ref[3] as f32) / hf,
        (b_ren[0] as f32 - b_ref[0] as f32) / wf,
        (b_ren[2] as f32 - b_ref[2] as f32) / wf,
    ];
    let ref_w = (b_ref[2].saturating_sub(b_ref[0]) + 1).max(1) as f32;
    let ren_w = (b_ren[2].saturating_sub(b_ren[0]) + 1).max(1) as f32;
    let recommended_scale_xz = (ref_w / ren_w).clamp(0.5, 2.0);

    Ok((
        SilhouetteCompareReport {
            iou,
            precision,
            recall,
            edge_delta_norm,
            recommended_scale_xz,
        },
        overlay,
    ))
}

/// Decodes arbitrary PNG/JPEG image bytes into a fixed-size `(w, h)` RGBA8 buffer for silhouette comparison.
pub fn decode_rgba_image_fit(bytes: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("[PERIKSA] Gagal decode gambar referensi/render: {}", e))?;
    Ok(img
        .resize_exact(w.max(8), h.max(8), image::imageops::FilterType::Triangle)
        .to_rgba8()
        .into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silhouette_iou_exact_on_identical_and_detects_shift() {
        let (w, h) = (32u32, 48u32);
        let mut a = vec![0u8; (w * h * 4) as usize];
        let mut b = vec![0u8; (w * h * 4) as usize];
        for y in 8..40 {
            for x in 10..22 {
                let ia = ((y * w + x) * 4) as usize;
                a[ia..ia + 4].copy_from_slice(&[255, 255, 255, 255]);
                let ib = ((y * w + (x + 2)) * 4) as usize;
                b[ib..ib + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let (same, _) = compare_silhouettes_with_overlay(&a, &a, w, h).unwrap();
        assert!((same.iou - 1.0).abs() < 1e-5);
        let (shifted, ov) = compare_silhouettes_with_overlay(&a, &b, w, h).unwrap();
        assert!(shifted.iou > 0.6 && shifted.iou < 0.8);
        assert_eq!(ov.len(), (w * h * 4) as usize);

        let (mask, bbox) = extract_silhouette_mask(&a, w, h);
        let (meas, props) = auto_fit_proportions_from_silhouette(&mask, bbox, w, h);
        assert!(meas.coverage > 0.1 && props.shoulder_half_width > 0.1);
    }
}
