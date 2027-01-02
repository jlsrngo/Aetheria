use crate::engine::universal_construction::{
    MeasureDoc, PairRatioSample, PaletteSwatch, SliceWidthSample,
};
use crate::tool::rig_studio::reference_analyzer::{
    build_foreground_mask, compute_metrics, extract_dominant_palette, ReferenceMask,
};
use image::DynamicImage;
use std::collections::BTreeMap;

pub const DEFAULT_SLICE_FRACS: [f64; 5] = [0.15, 0.30, 0.50, 0.70, 0.85];
const PERCEPTION_WORK_DIM: usize = 320;

pub fn mask_foreground_bbox(fm: &ReferenceMask) -> Option<(usize, usize, usize, usize)> {
    let w = fm.width;
    let h = fm.height;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if fm.mask[y * w + x] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if any {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

pub fn measure_slice_widths(fm: &ReferenceMask, fracs: &[f64]) -> Vec<SliceWidthSample> {
    let Some((min_x, min_y, max_x, max_y)) = mask_foreground_bbox(fm) else {
        return Vec::new();
    };
    let bh = (max_y - min_y + 1) as f64;
    let cx = 0.5 * (min_x as f64 + max_x as f64);
    let mut out = Vec::new();
    for &z_frac in fracs {
        if !z_frac.is_finite() || z_frac <= 0.0 || z_frac >= 1.0 {
            continue;
        }
        let target_y = (max_y as f64 - z_frac * (bh - 1.0))
            .round()
            .clamp(min_y as f64, max_y as f64) as usize;
        let y_lo = target_y.saturating_sub(1).max(min_y);
        let y_hi = (target_y + 1).min(max_y);
        let mut row_min = fm.width;
        let mut row_max = 0usize;
        let mut hit = false;
        for y in y_lo..=y_hi {
            for x in min_x..=max_x {
                if fm.mask[y * fm.width + x] {
                    hit = true;
                    row_min = row_min.min(x);
                    row_max = row_max.max(x);
                }
            }
        }
        if hit && row_max >= row_min {
            let width_ratio = ((row_max - row_min + 1) as f64 / bh * 10000.0).round() / 10000.0;
            let row_cx = 0.5 * (row_min as f64 + row_max as f64);
            let center_x_offset = ((row_cx - cx) / bh * 10000.0).round() / 10000.0;
            out.push(SliceWidthSample {
                z_frac,
                width_ratio,
                center_x_offset,
            });
        }
    }
    out
}

fn dist_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

pub fn measure_dynamic_image_to_doc(
    img: &DynamicImage,
    source: &str,
    reference_height_m: f64,
    slice_fracs: Option<&[f64]>,
    landmarks: BTreeMap<String, [f64; 2]>,
    pair_specs: &[(String, [String; 2], [String; 2], Option<f64>)],
    default_tolerance: f64,
) -> MeasureDoc {
    let (rgba, fm) = build_foreground_mask(img, PERCEPTION_WORK_DIM);
    let m = compute_metrics(&rgba, &fm);
    let fracs = slice_fracs.unwrap_or(&DEFAULT_SLICE_FRACS);
    let slice_widths = measure_slice_widths(&fm, fracs);

    let raw_palette = extract_dominant_palette(&rgba, &fm, 5);
    let mut palette = Vec::new();
    for entry in raw_palette {
        let Some(rgb_arr) = entry.get("rgb").and_then(|v| v.as_array()) else {
            continue;
        };
        if rgb_arr.len() != 3 {
            continue;
        }
        let rgb = [
            rgb_arr[0].as_f64().unwrap_or(0.5),
            rgb_arr[1].as_f64().unwrap_or(0.5),
            rgb_arr[2].as_f64().unwrap_or(0.5),
        ];
        let share = entry.get("share").and_then(|v| v.as_f64()).unwrap_or(0.0);
        palette.push(PaletteSwatch { rgb, share });
    }

    let mut pair_ratios = Vec::new();
    for (id, num, den, tol) in pair_specs {
        let (Some(&na), Some(&nb), Some(&da), Some(&db)) = (
            landmarks.get(&num[0]),
            landmarks.get(&num[1]),
            landmarks.get(&den[0]),
            landmarks.get(&den[1]),
        ) else {
            continue;
        };
        let d_num = dist_2d(na, nb);
        let d_den = dist_2d(da, db);
        if d_den > 1e-6 && d_num > 1e-6 {
            let ratio = ((d_num / d_den) * 10000.0).round() / 10000.0;
            pair_ratios.push(PairRatioSample {
                id: id.clone(),
                num: num.clone(),
                den: den.clone(),
                axis: None,
                ratio,
                tolerance: *tol,
            });
        }
    }

    let r4 = |v: f64| (v * 10000.0).round() / 10000.0;
    MeasureDoc {
        version: 1,
        source: source.to_string(),
        reference_height_m: reference_height_m.max(0.01),
        aspect_ratio: r4((m.aspect_ratio as f64).max(0.05)),
        depth_ratio: None,
        symmetry_x: Some(r4(m.symmetry_x as f64)),
        slice_widths,
        landmarks,
        pair_ratios,
        palette,
        default_tolerance: if default_tolerance.is_finite()
            && default_tolerance > 0.0
            && default_tolerance < 0.5
        {
            default_tolerance
        } else {
            0.08
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn make_tapered_silhouette_png(w: u32, h: u32, top_half_w: f32, bot_half_w: f32) -> DynamicImage {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([20, 24, 30, 255]));
        let y0 = 20u32;
        let y1 = h - 20;
        let cx = w as f32 * 0.5;
        let span_y = (y1 - y0) as f32;
        for y in y0..=y1 {
            let z_frac = (y1 - y) as f32 / span_y;
            let half_w = bot_half_w + (top_half_w - bot_half_w) * z_frac;
            let x_lo = (cx - half_w).round().max(0.0) as u32;
            let x_hi = (cx + half_w).round().min((w - 1) as f32) as u32;
            for x in x_lo..=x_hi {
                img.put_pixel(x, y, Rgba([230, 210, 190, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn measures_analytic_trapezoid_silhouette_slice_widths_and_landmarks() {
        let img = make_tapered_silhouette_png(240, 240, 30.0, 60.0);
        let mut lms = BTreeMap::new();
        lms.insert("top".into(), [0.5, 1.0]);
        lms.insert("bot".into(), [0.5, 0.0]);
        lms.insert("mid_l".into(), [0.25, 0.5]);
        lms.insert("mid_r".into(), [0.75, 0.5]);
        let pairs = vec![(
            "mid_to_height".into(),
            ["mid_l".into(), "mid_r".into()],
            ["bot".into(), "top".into()],
            Some(0.05),
        )];
        let doc = measure_dynamic_image_to_doc(
            &img,
            "trap.png",
            1.0,
            Some(&[0.25, 0.50, 0.75]),
            lms,
            &pairs,
            0.08,
        );
        assert!(doc.symmetry_x.unwrap_or(0.0) >= 0.95);
        assert!((doc.aspect_ratio - 0.60).abs() <= 0.03, "aspect={}", doc.aspect_ratio);
        assert_eq!(doc.slice_widths.len(), 3);
        assert!(
            (doc.slice_widths[0].width_ratio - 0.525).abs() <= 0.03,
            "z=0.25 width={}",
            doc.slice_widths[0].width_ratio
        );
        assert!(
            (doc.slice_widths[1].width_ratio - 0.45).abs() <= 0.03,
            "z=0.50 width={}",
            doc.slice_widths[1].width_ratio
        );
        assert!(
            (doc.slice_widths[2].width_ratio - 0.375).abs() <= 0.03,
            "z=0.75 width={}",
            doc.slice_widths[2].width_ratio
        );
        assert_eq!(doc.pair_ratios.len(), 1);
        assert!((doc.pair_ratios[0].ratio - 0.50).abs() <= 1e-4);
    }
}
