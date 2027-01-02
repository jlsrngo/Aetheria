use super::measure_image::{measure_slice_widths, DEFAULT_SLICE_FRACS};
use crate::tool::rig_studio::reference_analyzer::{
    build_foreground_mask, compare_reference_masks, compute_metrics,
};
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CRITIC_WORK_DIM: usize = 320;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticThresholds {
    pub min_iou: f64,
    pub max_aspect_delta: f64,
    pub max_slice_error: f64,
    pub max_landmark_error: f64,
}

impl Default for CriticThresholds {
    fn default() -> Self {
        Self {
            min_iou: 0.78,
            max_aspect_delta: 0.12,
            max_slice_error: 0.10,
            max_landmark_error: 0.08,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SliceDelta {
    pub z_frac: f64,
    pub reference_width_ratio: f64,
    pub render_width_ratio: f64,
    pub delta: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LandmarkError {
    pub name: String,
    pub reference: [f64; 2],
    pub render: [f64; 2],
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticReport {
    pub passed: bool,
    #[serde(rename = "silhouetteIoU")]
    pub silhouette_iou: f64,
    pub aspect_delta: f64,
    pub fill_delta: f64,
    pub max_slice_error: f64,
    pub mean_landmark_error: Option<f64>,
    pub slice_deltas: Vec<SliceDelta>,
    pub landmark_errors: Vec<LandmarkError>,
    pub hints: Vec<String>,
}

pub fn critique_render_images(
    ref_img: &DynamicImage,
    render_img: &DynamicImage,
    ref_landmarks: &BTreeMap<String, [f64; 2]>,
    render_landmarks: &BTreeMap<String, [f64; 2]>,
    thresholds: Option<CriticThresholds>,
) -> CriticReport {
    let th = thresholds.unwrap_or_default();
    let (r_rgba, r_fm) = build_foreground_mask(ref_img, CRITIC_WORK_DIM);
    let r_m = compute_metrics(&r_rgba, &r_fm);
    let (c_rgba, c_fm) = build_foreground_mask(render_img, CRITIC_WORK_DIM);
    let c_m = compute_metrics(&c_rgba, &c_fm);

    let cmp = compare_reference_masks(&r_fm, &r_m, &c_fm, &c_m);
    let iou = cmp["silhouetteIoU"].as_f64().unwrap_or(0.0);
    let aspect_delta = cmp["aspectRatioDelta"].as_f64().unwrap_or(0.0);
    let fill_delta = cmp["fillRatioDelta"].as_f64().unwrap_or(0.0);

    let r_slices = measure_slice_widths(&r_fm, &DEFAULT_SLICE_FRACS);
    let c_slices = measure_slice_widths(&c_fm, &DEFAULT_SLICE_FRACS);
    let mut slice_deltas = Vec::new();
    let mut max_slice_error = 0.0_f64;
    let mut hints = Vec::new();

    for rs in &r_slices {
        if let Some(cs) = c_slices.iter().find(|s| (s.z_frac - rs.z_frac).abs() < 1e-3) {
            let delta = ((cs.width_ratio - rs.width_ratio) * 10000.0).round() / 10000.0;
            max_slice_error = max_slice_error.max(delta.abs());
            if delta.abs() > th.max_slice_error {
                let dir = if delta > 0.0 { "narrow" } else { "widen" };
                hints.push(format!(
                    "{dir} profile at z={:.2} by {:.3} (render={:.3} vs ref={:.3})",
                    rs.z_frac,
                    delta.abs(),
                    cs.width_ratio,
                    rs.width_ratio
                ));
            }
            slice_deltas.push(SliceDelta {
                z_frac: rs.z_frac,
                reference_width_ratio: rs.width_ratio,
                render_width_ratio: cs.width_ratio,
                delta,
            });
        }
    }

    let mut landmark_errors = Vec::new();
    let mut lm_sum = 0.0_f64;
    for (name, &rp) in ref_landmarks {
        if let Some(&cp) = render_landmarks.get(name) {
            let dx = cp[0] - rp[0];
            let dy = cp[1] - rp[1];
            let dist = ((dx * dx + dy * dy).sqrt() * 10000.0).round() / 10000.0;
            lm_sum += dist;
            if dist > th.max_landmark_error {
                hints.push(format!(
                    "adjust landmark '{name}' by du={:+.3}, dv={:+.3} (err={:.3})",
                    -dx, -dy, dist
                ));
            }
            landmark_errors.push(LandmarkError {
                name: name.clone(),
                reference: rp,
                render: cp,
                distance: dist,
            });
        }
    }
    let mean_landmark_error = if landmark_errors.is_empty() {
        None
    } else {
        Some(((lm_sum / landmark_errors.len() as f64) * 10000.0).round() / 10000.0)
    };

    if iou < th.min_iou {
        hints.push(format!(
            "silhouette IoU {:.3} below threshold {:.3}",
            iou, th.min_iou
        ));
    }
    if aspect_delta.abs() > th.max_aspect_delta {
        let dir = if aspect_delta > 0.0 {
            "too wide"
        } else {
            "too tall"
        };
        hints.push(format!(
            "overall aspect ratio is {dir} (delta {:+.3})",
            aspect_delta
        ));
    }

    let lm_ok = mean_landmark_error.is_none_or(|e| e <= th.max_landmark_error);
    let passed = iou >= th.min_iou
        && aspect_delta.abs() <= th.max_aspect_delta
        && max_slice_error <= th.max_slice_error
        && lm_ok;

    CriticReport {
        passed,
        silhouette_iou: iou,
        aspect_delta,
        fill_delta,
        max_slice_error: (max_slice_error * 10000.0).round() / 10000.0,
        mean_landmark_error,
        slice_deltas,
        landmark_errors,
        hints,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn make_rect_silhouette(w: u32, h: u32, half_w: u32, half_h: u32) -> DynamicImage {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([16, 18, 24, 255]));
        let cx = w / 2;
        let cy = h / 2;
        for y in cy.saturating_sub(half_h)..=(cy + half_h).min(h - 1) {
            for x in cx.saturating_sub(half_w)..=(cx + half_w).min(w - 1) {
                img.put_pixel(x, y, Rgba([220, 220, 225, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn critic_passes_identical_and_flags_aspect_and_landmark_drift() {
        let ref_img = make_rect_silhouette(200, 200, 30, 80);
        let mut ref_lm = BTreeMap::new();
        ref_lm.insert("joint_a".into(), [0.50, 0.75]);
        ref_lm.insert("joint_b".into(), [0.50, 0.25]);

        let ok = critique_render_images(&ref_img, &ref_img, &ref_lm, &ref_lm, None);
        assert!(ok.passed, "identical images must pass critic: {ok:?}");
        assert!((ok.silhouette_iou - 1.0).abs() < 1e-3);
        assert_eq!(ok.mean_landmark_error, Some(0.0));

        let wide_img = make_rect_silhouette(200, 200, 75, 80);
        let mut shifted_lm = ref_lm.clone();
        shifted_lm.insert("joint_a".into(), [0.70, 0.75]);

        let bad = critique_render_images(&ref_img, &wide_img, &ref_lm, &shifted_lm, None);
        assert!(!bad.passed);
        assert!(bad.aspect_delta > 0.30);
        assert!(bad.max_slice_error > 0.30);
        assert!(bad.mean_landmark_error.unwrap_or(0.0) >= 0.09);
        assert!(bad.hints.iter().any(|h| h.contains("joint_a")));
    }
}
