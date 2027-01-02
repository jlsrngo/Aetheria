use super::measure_image::{measure_slice_widths, DEFAULT_SLICE_FRACS};
use crate::tool::rig_studio::reference_analyzer::{
    build_foreground_mask, compare_reference_masks, compute_metrics, ReferenceMask,
    ReferenceMetrics,
};
use image::{DynamicImage, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CRITIC_WORK_DIM: usize = 320;
const CRITIC_DETAIL_GRID: usize = 64;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticThresholds {
    pub min_iou: f64,
    pub max_aspect_delta: f64,
    pub max_slice_error: f64,
    pub max_landmark_error: f64,
    #[serde(default)]
    pub min_color_similarity: Option<f64>,
    #[serde(default)]
    pub min_interior_edge_similarity: Option<f64>,
}

impl Default for CriticThresholds {
    fn default() -> Self {
        Self {
            min_iou: 0.78,
            max_aspect_delta: 0.12,
            max_slice_error: 0.10,
            max_landmark_error: 0.08,
            min_color_similarity: None,
            min_interior_edge_similarity: None,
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
    pub color_similarity: f64,
    pub zone_color_similarities: [f64; 3],
    pub interior_edge_similarity: Option<f64>,
    pub ref_interior_edge_density: f64,
    pub render_interior_edge_density: f64,
    pub slice_deltas: Vec<SliceDelta>,
    pub landmark_errors: Vec<LandmarkError>,
    pub hints: Vec<String>,
}

struct DetailGrid {
    rgb: Vec<[f64; 3]>,
    luma: Vec<f64>,
    inside: Vec<bool>,
    eroded: Vec<bool>,
}

fn build_aligned_detail_grid(
    rgba: &RgbaImage,
    fm: &ReferenceMask,
    m: &ReferenceMetrics,
) -> DetailGrid {
    let g = CRITIC_DETAIL_GRID;
    let total = g * g;
    let mut rgb = vec![[0.0; 3]; total];
    let mut luma = vec![0.0; total];
    let mut inside = vec![false; total];
    let w = fm.width;
    let h = fm.height;
    let bx0 = m.bbox[0] as f64;
    let by0 = m.bbox[1] as f64;
    let bw = (m.bbox[2] as f64 - bx0).max(1e-4);
    let bh = (m.bbox[3] as f64 - by0).max(1e-4);

    for gy in 0..g {
        let v = (gy as f64 + 0.5) / g as f64;
        let ny = by0 + v * bh;
        let py = ((ny * h as f64).floor() as isize).max(0).min(h as isize - 1) as usize;
        for gx in 0..g {
            let u = (gx as f64 + 0.5) / g as f64;
            let nx = bx0 + u * bw;
            let px = ((nx * w as f64).floor() as isize).max(0).min(w as isize - 1) as usize;
            let idx = gy * g + gx;
            if fm.mask[py * w + px] {
                inside[idx] = true;
                let p = rgba.get_pixel(px as u32, py as u32);
                let r = p[0] as f64 / 255.0;
                let gr = p[1] as f64 / 255.0;
                let b = p[2] as f64 / 255.0;
                rgb[idx] = [r, gr, b];
                luma[idx] = 0.299 * r + 0.587 * gr + 0.114 * b;
            }
        }
    }

    let mut eroded = vec![false; total];
    for gy in 2..(g - 2) {
        for gx in 2..(g - 2) {
            let mut all_in = true;
            for dy in -2_isize..=2 {
                for dx in -2_isize..=2 {
                    let ny = (gy as isize + dy) as usize;
                    let nx = (gx as isize + dx) as usize;
                    if !inside[ny * g + nx] {
                        all_in = false;
                        break;
                    }
                }
                if !all_in {
                    break;
                }
            }
            eroded[gy * g + gx] = all_in;
        }
    }

    DetailGrid {
        rgb,
        luma,
        inside,
        eroded,
    }
}

fn compute_interior_edges(grid: &DetailGrid) -> (Vec<bool>, usize, usize) {
    let g = CRITIC_DETAIL_GRID;
    let mut edges = vec![false; g * g];
    let mut edge_count = 0usize;
    let mut interior_count = 0usize;
    for gy in 2..(g - 2) {
        for gx in 2..(g - 2) {
            let idx = gy * g + gx;
            if !grid.eroded[idx] {
                continue;
            }
            interior_count += 1;
            let tl = grid.luma[(gy - 1) * g + (gx - 1)];
            let tc = grid.luma[(gy - 1) * g + gx];
            let tr = grid.luma[(gy - 1) * g + (gx + 1)];
            let ml = grid.luma[gy * g + (gx - 1)];
            let mr = grid.luma[gy * g + (gx + 1)];
            let bl = grid.luma[(gy + 1) * g + (gx - 1)];
            let bc = grid.luma[(gy + 1) * g + gx];
            let br = grid.luma[(gy + 1) * g + (gx + 1)];
            let sx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
            let sy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            let mag = (sx * sx + sy * sy).sqrt() * 0.25;
            if mag > 0.11 {
                edges[idx] = true;
                edge_count += 1;
            }
        }
    }
    (edges, edge_count, interior_count)
}

fn has_edge_within_radius(edges: &[bool], g: usize, gx: usize, gy: usize, rad: isize) -> bool {
    let y0 = (gy as isize - rad).max(0) as usize;
    let y1 = (gy as isize + rad).min(g as isize - 1) as usize;
    let x0 = (gx as isize - rad).max(0) as usize;
    let x1 = (gx as isize + rad).min(g as isize - 1) as usize;
    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if edges[ny * g + nx] {
                return true;
            }
        }
    }
    false
}

struct DetailComparison {
    color_similarity: f64,
    zone_color_similarities: [f64; 3],
    interior_edge_similarity: Option<f64>,
    ref_interior_edge_density: f64,
    render_interior_edge_density: f64,
}

fn compute_detail_comparison(
    r_rgba: &RgbaImage,
    r_fm: &ReferenceMask,
    r_m: &ReferenceMetrics,
    c_rgba: &RgbaImage,
    c_fm: &ReferenceMask,
    c_m: &ReferenceMetrics,
) -> DetailComparison {
    let r_grid = build_aligned_detail_grid(r_rgba, r_fm, r_m);
    let c_grid = build_aligned_detail_grid(c_rgba, c_fm, c_m);
    let g = CRITIC_DETAIL_GRID;
    let inv_sqrt3 = 1.0 / 3.0_f64.sqrt();

    let mut color_sum = 0.0_f64;
    let mut color_cnt = 0usize;
    let mut zone_sums = [0.0_f64; 3];
    let mut zone_cnts = [0usize; 3];

    for gy in 0..g {
        let z_from_bottom = 1.0 - (gy as f64 + 0.5) / g as f64;
        let zone = if z_from_bottom < 0.3333 {
            0
        } else if z_from_bottom < 0.6667 {
            1
        } else {
            2
        };
        for gx in 0..g {
            let idx = gy * g + gx;
            if r_grid.inside[idx] && c_grid.inside[idx] {
                let dr = r_grid.rgb[idx][0] - c_grid.rgb[idx][0];
                let dg = r_grid.rgb[idx][1] - c_grid.rgb[idx][1];
                let db = r_grid.rgb[idx][2] - c_grid.rgb[idx][2];
                let sim = (1.0 - (dr * dr + dg * dg + db * db).sqrt() * inv_sqrt3).max(0.0);
                color_sum += sim;
                color_cnt += 1;
                zone_sums[zone] += sim;
                zone_cnts[zone] += 1;
            }
        }
    }

    let r4 = |v: f64| (v * 10000.0).round() / 10000.0;
    let color_similarity = if color_cnt > 0 {
        r4(color_sum / color_cnt as f64)
    } else {
        0.0
    };
    let mut zone_color_similarities = [0.0_f64; 3];
    for z in 0..3 {
        zone_color_similarities[z] = if zone_cnts[z] > 0 {
            r4(zone_sums[z] / zone_cnts[z] as f64)
        } else {
            color_similarity
        };
    }

    let (r_edges, r_ec, r_ic) = compute_interior_edges(&r_grid);
    let (c_edges, c_ec, c_ic) = compute_interior_edges(&c_grid);
    let ref_density = if r_ic > 0 { r_ec as f64 / r_ic as f64 } else { 0.0 };
    let render_density = if c_ic > 0 { c_ec as f64 / c_ic as f64 } else { 0.0 };

    let interior_edge_similarity = if r_ec < 8 {
        None
    } else if c_ec == 0 {
        Some(0.0)
    } else {
        let mut r_matched = 0usize;
        let mut c_matched = 0usize;
        for gy in 2..(g - 2) {
            for gx in 2..(g - 2) {
                let idx = gy * g + gx;
                if r_edges[idx] && has_edge_within_radius(&c_edges, g, gx, gy, 2) {
                    r_matched += 1;
                }
                if c_edges[idx] && has_edge_within_radius(&r_edges, g, gx, gy, 2) {
                    c_matched += 1;
                }
            }
        }
        let rec = r_matched as f64 / r_ec as f64;
        let prec = c_matched as f64 / c_ec as f64;
        let f1 = if prec + rec > 1e-9 {
            2.0 * prec * rec / (prec + rec)
        } else {
            0.0
        };
        Some(r4(f1))
    };

    DetailComparison {
        color_similarity,
        zone_color_similarities,
        interior_edge_similarity,
        ref_interior_edge_density: r4(ref_density),
        render_interior_edge_density: r4(render_density),
    }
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
    let detail = compute_detail_comparison(&r_rgba, &r_fm, &r_m, &c_rgba, &c_fm, &c_m);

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

    let color_ok = match th.min_color_similarity {
        Some(min_c) => {
            if detail.color_similarity < min_c {
                let zone_names = ["lower", "middle", "upper"];
                let worst = detail
                    .zone_color_similarities
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(i, v)| format!("{}={:.3}", zone_names[i], v))
                    .unwrap_or_default();
                hints.push(format!(
                    "color-region similarity {:.3} below threshold {:.3} (worst zone {worst})",
                    detail.color_similarity, min_c
                ));
                false
            } else {
                true
            }
        }
        None => true,
    };

    let edge_ok = match (th.min_interior_edge_similarity, detail.interior_edge_similarity) {
        (Some(min_e), Some(edge_sim)) => {
            if edge_sim < min_e {
                hints.push(format!(
                    "interior edge similarity {:.3} below threshold {:.3} (ref density {:.3} vs render {:.3})",
                    edge_sim,
                    min_e,
                    detail.ref_interior_edge_density,
                    detail.render_interior_edge_density
                ));
                false
            } else {
                true
            }
        }
        _ => true,
    };

    if th.min_interior_edge_similarity.is_none() {
        if let Some(edge_sim) = detail.interior_edge_similarity {
            if detail.ref_interior_edge_density >= 0.05 && edge_sim < 0.40 {
                hints.push(format!(
                    "interior detail/edge similarity {:.3} is low vs detailed reference (density {:.3} vs {:.3})",
                    edge_sim,
                    detail.render_interior_edge_density,
                    detail.ref_interior_edge_density
                ));
            }
        }
    }

    let lm_ok = mean_landmark_error.is_none_or(|e| e <= th.max_landmark_error);
    let passed = iou >= th.min_iou
        && aspect_delta.abs() <= th.max_aspect_delta
        && max_slice_error <= th.max_slice_error
        && lm_ok
        && color_ok
        && edge_ok;

    CriticReport {
        passed,
        silhouette_iou: iou,
        aspect_delta,
        fill_delta,
        max_slice_error: (max_slice_error * 10000.0).round() / 10000.0,
        mean_landmark_error,
        color_similarity: detail.color_similarity,
        zone_color_similarities: detail.zone_color_similarities,
        interior_edge_similarity: detail.interior_edge_similarity,
        ref_interior_edge_density: detail.ref_interior_edge_density,
        render_interior_edge_density: detail.render_interior_edge_density,
        slice_deltas,
        landmark_errors,
        hints,
    }
}

pub fn validate_critic_thresholds(th: CriticThresholds) -> Result<CriticThresholds, String> {
    if !th.min_iou.is_finite()
        || !th.max_aspect_delta.is_finite()
        || !th.max_slice_error.is_finite()
        || !th.max_landmark_error.is_finite()
    {
        return Err("[CHECK] critic thresholds must be finite".into());
    }
    if th.min_iou < 0.50 || th.min_iou > 1.0 {
        return Err(format!(
            "[CHECK] critic minIoU {:.3} out of strict bounds [0.50, 1.00]",
            th.min_iou
        ));
    }
    if th.max_aspect_delta <= 0.0 || th.max_aspect_delta > 0.35 {
        return Err(format!(
            "[CHECK] critic maxAspectDelta {:.3} out of strict bounds (0.00, 0.35]",
            th.max_aspect_delta
        ));
    }
    if th.max_slice_error <= 0.0 || th.max_slice_error > 0.30 {
        return Err(format!(
            "[CHECK] critic maxSliceError {:.3} out of strict bounds (0.00, 0.30]",
            th.max_slice_error
        ));
    }
    if th.max_landmark_error <= 0.0 || th.max_landmark_error > 0.25 {
        return Err(format!(
            "[CHECK] critic maxLandmarkError {:.3} out of strict bounds (0.00, 0.25]",
            th.max_landmark_error
        ));
    }
    if let Some(mc) = th.min_color_similarity {
        if !mc.is_finite() || mc < 0.30 || mc > 1.0 {
            return Err(format!(
                "[CHECK] critic minColorSimilarity {:.3} out of strict bounds [0.30, 1.00]",
                mc
            ));
        }
    }
    if let Some(me) = th.min_interior_edge_similarity {
        if !me.is_finite() || me < 0.15 || me > 1.0 {
            return Err(format!(
                "[CHECK] critic minInteriorEdgeSimilarity {:.3} out of strict bounds [0.15, 1.00]",
                me
            ));
        }
    }
    Ok(th)
}

pub fn critic_composite_score(report: &CriticReport) -> f64 {
    let mut raw = report.silhouette_iou
        - 0.5 * report.aspect_delta.abs()
        - report.max_slice_error
        - report.mean_landmark_error.unwrap_or(0.0)
        + 0.25 * report.color_similarity;
    if let Some(edge_sim) = report.interior_edge_similarity {
        raw += 0.25 * edge_sim;
    }
    (raw * 10000.0).round() / 10000.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriticConvergenceStatus {
    Converged,
    Stalled,
    MaxIterations,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticConvergenceStep {
    pub iteration: usize,
    pub score: f64,
    pub score_delta: Option<f64>,
    pub passed: bool,
    pub report: CriticReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticConvergenceReport {
    pub status: CriticConvergenceStatus,
    pub iterations_run: usize,
    pub best_iteration: usize,
    pub best_score: f64,
    pub tolerance_locked: bool,
    pub initial_report: CriticReport,
    pub final_report: CriticReport,
    pub steps: Vec<CriticConvergenceStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticTurnDecision {
    pub score: f64,
    pub score_delta: Option<f64>,
    pub improved: bool,
    pub recommendation: String,
}

pub fn evaluate_critic_turn(
    report: &CriticReport,
    previous_score: Option<f64>,
    min_improvement: f64,
) -> CriticTurnDecision {
    let score = critic_composite_score(report);
    let min_imp = if min_improvement.is_finite() && min_improvement >= 0.0 {
        min_improvement
    } else {
        0.005
    };
    let score_delta = previous_score.map(|p| ((score - p) * 10000.0).round() / 10000.0);
    let improved = score_delta.is_none_or(|d| d >= min_imp);
    let recommendation = if report.passed {
        "CONVERGED"
    } else if let Some(d) = score_delta {
        if d < -min_imp {
            "ROLLBACK_REGRESSION"
        } else if d < min_imp {
            "STOP_NO_IMPROVEMENT"
        } else {
            "CONTINUE"
        }
    } else {
        "CONTINUE"
    };
    CriticTurnDecision {
        score,
        score_delta,
        improved,
        recommendation: recommendation.to_string(),
    }
}

pub fn run_bounded_critic_loop<F>(
    ref_img: &DynamicImage,
    ref_landmarks: &BTreeMap<String, [f64; 2]>,
    max_iterations: usize,
    min_improvement: f64,
    thresholds: Option<CriticThresholds>,
    mut step_fn: F,
) -> Result<CriticConvergenceReport, String>
where
    F: FnMut(usize, Option<&CriticReport>) -> Result<(DynamicImage, BTreeMap<String, [f64; 2]>), String>,
{
    let locked_th = validate_critic_thresholds(thresholds.unwrap_or_default())?;
    let limit = max_iterations.max(1).min(12);
    let min_imp = if min_improvement.is_finite() && min_improvement >= 0.0 {
        min_improvement
    } else {
        0.005
    };

    let mut steps: Vec<CriticConvergenceStep> = Vec::with_capacity(limit);
    let mut best_iteration = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    let mut status = CriticConvergenceStatus::MaxIterations;

    for iter in 0..limit {
        let prev_report = steps.last().map(|s| &s.report);
        let (cand_img, cand_lm) = step_fn(iter, prev_report)?;
        let report = critique_render_images(ref_img, &cand_img, ref_landmarks, &cand_lm, Some(locked_th));
        let score = critic_composite_score(&report);
        let score_delta = if iter == 0 {
            None
        } else {
            Some(((score - best_score) * 10000.0).round() / 10000.0)
        };
        let passed = report.passed;
        let improved = iter == 0 || (score - best_score) >= min_imp;
        if iter == 0 || score > best_score {
            best_score = score;
            best_iteration = iter;
        }
        steps.push(CriticConvergenceStep {
            iteration: iter,
            score,
            score_delta,
            passed,
            report,
        });
        if passed {
            status = CriticConvergenceStatus::Converged;
            break;
        }
        if iter > 0 && !improved {
            status = CriticConvergenceStatus::Stalled;
            break;
        }
    }

    let initial_report = steps
        .first()
        .map(|s| s.report.clone())
        .ok_or_else(|| "critic loop produced zero steps".to_string())?;
    let final_report = steps
        .last()
        .map(|s| s.report.clone())
        .ok_or_else(|| "critic loop produced zero steps".to_string())?;

    Ok(CriticConvergenceReport {
        status,
        iterations_run: steps.len(),
        best_iteration,
        best_score,
        tolerance_locked: true,
        initial_report,
        final_report,
        steps,
    })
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

    #[test]
    fn bounded_critic_loop_converges_detects_stall_and_locks_tolerances() {
        let ref_img = make_rect_silhouette(200, 200, 32, 80);
        let empty = BTreeMap::new();

        let widths = [74u32, 50u32, 33u32];
        let conv = run_bounded_critic_loop(&ref_img, &empty, 5, 0.01, None, |iter, _| {
            let hw = widths[iter.min(widths.len() - 1)];
            Ok((make_rect_silhouette(200, 200, hw, 80), BTreeMap::new()))
        })
        .expect("convergent critic loop");
        assert_eq!(conv.status, CriticConvergenceStatus::Converged);
        assert_eq!(conv.iterations_run, 3);
        assert_eq!(conv.best_iteration, 2);
        assert!(conv.tolerance_locked);
        assert!(!conv.initial_report.passed);
        assert!(conv.final_report.passed);
        assert!(conv.best_score > critic_composite_score(&conv.initial_report));

        let stalled = run_bounded_critic_loop(&ref_img, &empty, 5, 0.02, None, |iter, _| {
            let hw = if iter == 0 { 70 } else { 71 };
            Ok((make_rect_silhouette(200, 200, hw, 80), BTreeMap::new()))
        })
        .expect("stalled critic loop");
        assert_eq!(stalled.status, CriticConvergenceStatus::Stalled);
        assert_eq!(stalled.iterations_run, 2);
        assert_eq!(stalled.best_iteration, 0);
        assert!(!stalled.final_report.passed);

        let loosened = CriticThresholds {
            min_iou: 0.20,
            ..CriticThresholds::default()
        };
        let err = validate_critic_thresholds(loosened)
            .expect_err("loosened min_iou must be rejected");
        assert!(err.contains("minIoU"));

        let dec_reg = evaluate_critic_turn(&stalled.final_report, Some(0.80), 0.01);
        assert_eq!(dec_reg.recommendation, "ROLLBACK_REGRESSION");
        let dec_ok = evaluate_critic_turn(&conv.final_report, Some(0.60), 0.01);
        assert_eq!(dec_ok.recommendation, "CONVERGED");
    }

    fn make_detailed_multicolor_rect(w: u32, h: u32, half_w: u32, half_h: u32) -> DynamicImage {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([248, 248, 250, 255]));
        let cx = w / 2;
        let cy = h / 2;
        let x0 = cx.saturating_sub(half_w);
        let x1 = (cx + half_w).min(w - 1);
        let y0 = cy.saturating_sub(half_h);
        let y1 = (cy + half_h).min(h - 1);
        let span_y = (y1 - y0).max(1);
        for y in y0..=y1 {
            let fy = (y - y0) as f32 / span_y as f32;
            for x in x0..=x1 {
                let mut col = if fy < 0.33 {
                    Rgba([70, 120, 65, 255])
                } else if fy < 0.66 {
                    Rgba([210, 140, 85, 255])
                } else {
                    Rgba([55, 65, 110, 255])
                };
                if (y - y0) % 18 == 9 || (x == cx && fy > 0.2 && fy < 0.8) {
                    col = Rgba([24, 20, 18, 255]);
                }
                img.put_pixel(x, y, col);
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn critic_rejects_flat_blockout_against_detailed_multicolor_reference() {
        let detailed_ref = make_detailed_multicolor_rect(220, 220, 52, 84);
        let mut flat_blockout = RgbaImage::from_pixel(220, 220, Rgba([248, 248, 250, 255]));
        for y in (110 - 84)..=(110 + 84) {
            for x in (110 - 52)..=(110 + 52) {
                flat_blockout.put_pixel(x, y, Rgba([160, 160, 160, 255]));
            }
        }
        let flat_img = DynamicImage::ImageRgba8(flat_blockout);
        let strict_3m = CriticThresholds {
            min_color_similarity: Some(0.80),
            min_interior_edge_similarity: Some(0.50),
            ..CriticThresholds::default()
        };
        let empty = BTreeMap::new();

        let flat_rep = critique_render_images(&detailed_ref, &flat_img, &empty, &empty, Some(strict_3m));
        assert!(flat_rep.silhouette_iou > 0.95);
        assert!(
            !flat_rep.passed,
            "flat solid blockout must FAIL 3-metric critic even with identical outer silhouette: {flat_rep:?}"
        );
        assert!(
            flat_rep.interior_edge_similarity.unwrap_or(1.0) < 0.20,
            "flat blockout must have near-zero interior edge similarity: {:?}",
            flat_rep.interior_edge_similarity
        );
        assert!(flat_rep.hints.iter().any(|h| h.contains("interior edge")));

        let matched_rep = critique_render_images(&detailed_ref, &detailed_ref, &empty, &empty, Some(strict_3m));
        assert!(matched_rep.passed, "detailed matching render must PASS 3-metric critic: {matched_rep:?}");
        assert!(matched_rep.color_similarity > 0.99);
        assert!(matched_rep.interior_edge_similarity.unwrap_or(0.0) > 0.99);
    }
}

