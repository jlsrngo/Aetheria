//! Tahap 1D — Silhouette Guide & Auto-Fit Rig Proportions (`§0.4`).
//!
//! Takes any character image on a plain background, extracts a clean B&W silhouette mask,
//! measures anatomical band widths to auto-fit `RigProportions`, and computes a 256x256
//! visual diff overlay (green = match, red = missing vs ref, blue = excess vs ref) + IoU.

use crate::skeleton::RigProportions;
use crate::sprite_clip::{detect_corner_key_rgb, soft_matte_key_frame, RgbaFrame};
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct SilhouetteMask {
    pub width: u32,
    pub height: u32,
    pub fg: Vec<bool>,
    pub bbox: [u32; 4], // [x, y, w, h]
    pub fg_pixels: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SilhouetteProfile {
    pub bbox: [u32; 4],
    pub fg_pixels: usize,
    pub width_over_height: f32,
    pub head_width_frac: f32,
    pub shoulder_width_frac: f32,
    pub waist_width_frac: f32,
    pub hip_width_frac: f32,
    pub ankle_width_frac: f32,
    pub estimated_head_ratio: f32,
}

#[derive(Debug, Clone)]
pub struct SilhouetteDiff {
    pub iou_256: f32,
    pub missing_frac: f32,
    pub excess_frac: f32,
    pub overlay_rgba_256: Vec<u8>,
}

/// Extracts a binary foreground silhouette mask from an RGBA8 image on a plain background.
pub fn extract_silhouette_mask(rgba: &[u8], width: u32, height: u32) -> Result<SilhouetteMask, String> {
    if width < 16 || height < 16 || rgba.len() != (width as usize * height as usize * 4) {
        return Err(format!(
            "[PERIKSA] ukuran RGBA silhouette tidak valid ({}x{}, {} byte)",
            width,
            height,
            rgba.len()
        ));
    }
    let mut frame = RgbaFrame {
        width,
        height,
        rgba: rgba.to_vec(),
    };
    let key_rgb = detect_corner_key_rgb(&frame);
    soft_matte_key_frame(&mut frame, key_rgb, 0.18);

    let mut fg = vec![false; (width * height) as usize];
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut fg_pixels = 0usize;

    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            if frame.rgba[i * 4 + 3] >= 128 {
                fg[i] = true;
                fg_pixels += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    if fg_pixels == 0 || max_x < min_x || max_y < min_y {
        return Err("[PERIKSA] siluet kosong — tidak ditemukan foreground pada gambar".to_string());
    }

    Ok(SilhouetteMask {
        width,
        height,
        fg,
        bbox: [min_x, min_y, max_x - min_x + 1, max_y - min_y + 1],
        fg_pixels,
    })
}

impl SilhouetteMask {
    /// Renders the mask as a crisp high-contrast B&W RGBA8 silhouette image.
    pub fn to_bw_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.fg.len() * 4);
        for &is_fg in &self.fg {
            if is_fg {
                out.extend_from_slice(&[20, 20, 24, 255]);
            } else {
                out.extend_from_slice(&[244, 240, 228, 255]);
            }
        }
        out
    }

    /// Rasterizes the tight bounding box into a centered aspect-preserving 256x256 binary mask.
    pub fn rasterize_256(&self) -> Vec<bool> {
        let [bx, by, bw, bh] = self.bbox;
        let mut out = vec![false; 256 * 256];
        let scale = 236.0 / (bw.max(bh).max(1) as f32);
        let dst_w = (bw as f32 * scale).round().max(1.0) as u32;
        let dst_h = (bh as f32 * scale).round().max(1.0) as u32;
        let ox = (256u32.saturating_sub(dst_w)) / 2;
        let oy = (256u32.saturating_sub(dst_h)) / 2;

        for dy in 0..dst_h {
            let sy = by + ((dy as f32 / dst_h as f32) * bh as f32).floor().min((bh - 1) as f32) as u32;
            for dx in 0..dst_w {
                let sx = bx + ((dx as f32 / dst_w as f32) * bw as f32).floor().min((bw - 1) as f32) as u32;
                if self.fg[(sy * self.width + sx) as usize] {
                    out[((oy + dy) * 256 + (ox + dx)) as usize] = true;
                }
            }
        }
        out
    }
}

fn band_span_frac(mask: &SilhouetteMask, y_lo: f32, y_hi: f32) -> f32 {
    let [bx, by, bw, bh] = mask.bbox;
    let y0 = by + (bh as f32 * y_lo).floor() as u32;
    let y1 = (by + (bh as f32 * y_hi).ceil() as u32).min(by + bh);
    let mut sum_w = 0.0f32;
    let mut rows = 0usize;
    for y in y0..y1 {
        let mut lx = None;
        let mut rx = None;
        for x in bx..(bx + bw) {
            if mask.fg[(y * mask.width + x) as usize] {
                if lx.is_none() {
                    lx = Some(x);
                }
                rx = Some(x);
            }
        }
        if let (Some(l), Some(r)) = (lx, rx) {
            sum_w += (r - l + 1) as f32 / bh.max(1) as f32;
            rows += 1;
        }
    }
    if rows == 0 {
        0.15
    } else {
        sum_w / rows as f32
    }
}

/// Measures vertical anatomical band proportions from a B&W silhouette mask.
pub fn measure_silhouette_profile(mask: &SilhouetteMask) -> SilhouetteProfile {
    let [_, _, bw, bh] = mask.bbox;
    let head_w = band_span_frac(mask, 0.04, 0.17);
    let shoulder_w = band_span_frac(mask, 0.22, 0.32);
    let waist_w = band_span_frac(mask, 0.38, 0.48);
    let hip_w = band_span_frac(mask, 0.50, 0.62);
    let ankle_w = band_span_frac(mask, 0.80, 0.88);
    // Estimate head-to-body ratio from head width (anime heads are roughly ~0.92 width/height)
    let est_head_h_frac = (head_w * 1.05).clamp(0.11, 0.28);
    let estimated_head_ratio = (1.0 / est_head_h_frac).clamp(3.6, 7.5);

    SilhouetteProfile {
        bbox: mask.bbox,
        fg_pixels: mask.fg_pixels,
        width_over_height: bw as f32 / bh.max(1) as f32,
        head_width_frac: head_w,
        shoulder_width_frac: shoulder_w,
        waist_width_frac: waist_w,
        hip_width_frac: hip_w,
        ankle_width_frac: ankle_w,
        estimated_head_ratio,
    }
}

/// Automatically computes `RigProportions` from a measured `SilhouetteProfile` and target height (m).
pub fn auto_fit_rig_proportions(profile: &SilhouetteProfile, target_height_m: f32) -> RigProportions {
    let h = target_height_m.clamp(0.9, 2.2);
    let head_h = (h / profile.estimated_head_ratio).clamp(0.16, 0.34);
    let body_h = (h - head_h).max(0.6);

    let pelvis_h = body_h * 0.56;
    let torso_total = body_h - pelvis_h;
    let ankle_h = (pelvis_h * 0.08).clamp(0.05, 0.09);
    let leg_h = pelvis_h - ankle_h;

    let mut props = RigProportions::anime_hero();
    props.pelvis_height = pelvis_h;
    props.ankle_height = ankle_h;
    props.thigh_len = leg_h * 0.49;
    props.shin_len = leg_h * 0.51;
    props.spine_lower_len = torso_total * 0.36;
    props.spine_upper_len = torso_total * 0.48;
    props.neck_len = torso_total * 0.16;
    props.head_radius = (head_h * 0.34).clamp(0.075, 0.14);
    props.shoulder_half_width = (profile.shoulder_width_frac * h * 0.42).clamp(0.12, 0.22);
    props.hip_half_width = (profile.hip_width_frac * h * 0.28).clamp(0.085, 0.16);
    props.upper_arm_len = torso_total * 0.52;
    props.fore_arm_len = torso_total * 0.48;
    props
}

/// Computes normalized 256x256 IoU and generates a visual diff overlay RGBA:
/// - Green `[72, 178, 96]`  = matched silhouette
/// - Red   `[218, 74, 70]`  = missing vs reference
/// - Blue  `[72, 128, 224]` = excess vs reference
pub fn compare_silhouettes_256(ref_mask: &SilhouetteMask, ren_mask: &SilhouetteMask) -> SilhouetteDiff {
    let a = ref_mask.rasterize_256();
    let b = ren_mask.rasterize_256();
    let mut inter = 0usize;
    let mut uni = 0usize;
    let mut missing = 0usize;
    let mut excess = 0usize;
    let mut overlay = Vec::with_capacity(256 * 256 * 4);

    for i in 0..(256 * 256) {
        match (a[i], b[i]) {
            (true, true) => {
                inter += 1;
                uni += 1;
                overlay.extend_from_slice(&[72, 178, 96, 255]);
            }
            (true, false) => {
                missing += 1;
                uni += 1;
                overlay.extend_from_slice(&[218, 74, 70, 255]);
            }
            (false, true) => {
                excess += 1;
                uni += 1;
                overlay.extend_from_slice(&[72, 128, 224, 255]);
            }
            (false, false) => {
                overlay.extend_from_slice(&[240, 236, 222, 255]);
            }
        }
    }

    let uni_f = uni.max(1) as f32;
    SilhouetteDiff {
        iou_256: inter as f32 / uni_f,
        missing_frac: missing as f32 / uni_f,
        excess_frac: excess as f32 / uni_f,
        overlay_rgba_256: overlay,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_person_rgba(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                // Plain cream background
                rgba[i..i + 4].copy_from_slice(&[238, 232, 212, 255]);
                // Centered dark figure occupying y in [10%..90%], x in [35%..65%]
                let fx = x as f32 / w as f32;
                let fy = y as f32 / h as f32;
                if fy >= 0.10 && fy <= 0.90 && (fx - 0.5).abs() <= 0.14 {
                    rgba[i..i + 4].copy_from_slice(&[50, 65, 80, 255]);
                }
            }
        }
        rgba
    }

    #[test]
    fn silhouette_extract_autofit_and_identical_iou() {
        let img = synthetic_person_rgba(128, 256);
        let m1 = extract_silhouette_mask(&img, 128, 256).expect("mask 1");
        let m2 = extract_silhouette_mask(&img, 128, 256).expect("mask 2");
        assert_eq!(m1.fg, m2.fg, "G1: mask extraction must be deterministic");
        assert!(m1.fg_pixels > 1000);

        let prof = measure_silhouette_profile(&m1);
        let props = auto_fit_rig_proportions(&prof, 1.45);
        assert!(props.pelvis_height > 0.4 && props.pelvis_height < 1.1);
        assert!(props.shoulder_half_width >= 0.12);

        let diff = compare_silhouettes_256(&m1, &m2);
        assert!((diff.iou_256 - 1.0).abs() < 1e-5, "Identical masks must have IoU 1.0");
        assert_eq!(diff.overlay_rgba_256.len(), 256 * 256 * 4);
    }

    #[test]
    fn g2_rejects_empty_silhouette() {
        let blank = vec![235u8; 64 * 64 * 4];
        assert!(extract_silhouette_mask(&blank, 64, 64)
            .unwrap_err()
            .contains("[PERIKSA]"));
    }
}
