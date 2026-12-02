//! Stage A (Grid Scale Detection + DP `FitCuts`) and Stage C2 (Gap-free Crack-Edge
//! Contour Tracing + Corner Split + Least-Squares Arc / Schneider Cubic Bézier Fitting).

use crate::oklab::{oklab_dist, srgb_u8_to_oklab, Oklab};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_GRID_SCALE: usize = 256;
pub const MAX_GRID_SPAN: usize = 640;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CubicSeg {
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    pub p3: [f32; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedBezierLoop {
    pub start: [f32; 2],
    pub segs: Vec<CubicSeg>,
    pub signed_area: f32,
}

#[derive(Debug, Clone)]
pub struct GridSnapResult {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub scale_x: f32,
    pub scale_y: f32,
    pub confidence: f32,
}

#[inline]
fn boundary_strength(
    lab_a: Option<Oklab>,
    lab_b: Option<Oklab>,
    lab_prev: Option<Oklab>,
    lab_next: Option<Oklab>,
) -> f32 {
    match (lab_a, lab_b) {
        (None, None) => 0.0,
        (Some(_), None) | (None, Some(_)) => 1.5,
        (Some(a), Some(b)) => {
            let d1 = oklab_dist(a, b);
            let d2 = match (lab_prev, lab_next) {
                (Some(p), Some(n)) => 0.7 * oklab_dist(p, n),
                _ => 0.0,
            };
            d1.max(d2)
        }
    }
}

fn adaptive_edge_threshold(samples: &[f32]) -> f32 {
    let mut bins = [0u32; 2048];
    let mut total = 0u32;
    for &s in samples {
        if s > 0.0 {
            let bin = ((s * 1000.0).round() as usize).min(2047);
            bins[bin] += 1;
            total += 1;
        }
    }
    if total < 4 {
        return 0.04;
    }
    let half = total / 2;
    let mut acc = 0u32;
    let mut median_bin = 0usize;
    for (i, &c) in bins.iter().enumerate() {
        acc += c;
        if acc >= half {
            median_bin = i;
            break;
        }
    }
    let mut devs = Vec::with_capacity(samples.len());
    for &s in samples {
        if s > 0.0 {
            let bin = ((s * 1000.0).round() as usize).min(2047) as f32;
            devs.push((bin - median_bin as f32).abs());
        }
    }
    devs.sort_by(|a, b| a.total_cmp(b));
    let mad = devs.get(devs.len() / 2).copied().unwrap_or(0.0);
    ((median_bin as f32 + 5.0 * 1.4826 * mad) / 1000.0).max(0.04)
}

fn outline_thickness_score(hist: &[f32], scale: f32) -> f32 {
    let total: f32 = hist.iter().sum();
    if total == 0.0 {
        return 0.0;
    }
    hist.iter().enumerate().skip(1).map(|(thickness, &count)| {
        let repeats = (thickness as f32 / scale).round().max(1.0);
        let sigma = (0.14 * scale * repeats.sqrt()).max(1.0);
        let diff = (thickness as f32 - repeats * scale) / sigma;
        count * (-0.5 * diff * diff).exp()
    }).sum::<f32>() / total
}

fn estimate_axis_scale(w: usize, h: usize, labs: &[Option<Oklab>], horizontal: bool) -> (f32, Vec<f32>) {
    let len = if horizontal { w } else { h };
    let ortho = if horizontal { h } else { w };
    let max_cell = (w.min(h) / 5).clamp(1, MAX_GRID_SCALE);
    if len < 12 || max_cell < 3 {
        return (1.0, vec![0.0; len]);
    }

    let get_lab = |u: isize, v: usize| -> Option<Oklab> {
        if u < 0 || (u as usize) >= len || v >= ortho {
            return None;
        }
        let (x, y) = if horizontal { (u as usize, v) } else { (v, u as usize) };
        labs[y * w + x]
    };

    let mut profile = vec![0.0f32; len];
    let mut even_samples = Vec::with_capacity((len / 2) * (ortho / 2 + 1));
    for v in (0..ortho).step_by(2) {
        for u in 1..len {
            let s = boundary_strength(
                get_lab(u as isize, v),
                get_lab(u as isize - 1, v),
                get_lab(u as isize - 2, v),
                get_lab(u as isize + 1, v),
            );
            profile[u] += s;
            if u % 2 == 0 {
                even_samples.push(s);
            }
        }
    }
    let norm = (ortho.div_ceil(2)).max(1) as f32;
    for p in &mut profile {
        *p /= norm;
    }

    let tau = adaptive_edge_threshold(&even_samples);
    let mut pair_hist = vec![0.0f32; MAX_GRID_SPAN + 1];
    let mut run_hist = vec![0.0f32; MAX_GRID_SPAN * 2 + 2];
    let mut outline_hist = vec![0.0f32; MAX_GRID_SPAN + 1];
    for v in 0..ortho {
        let mut run = 0usize;
        for u in 0..=len {
            if u < len && get_lab(u as isize, v).is_some_and(|lab| lab.l <= 0.24) {
                run += 1;
            } else if run > 0 {
                if run <= MAX_GRID_SPAN { outline_hist[run] += 1.0; }
                run = 0;
            }
        }
    }

    for v in 0..ortho {
        let mut last_edge: Option<usize> = None;
        let mut run_start: Option<usize> = None;
        let mut prev_s = 0.0f32;
        for u in 1..len {
            let s = boundary_strength(
                get_lab(u as isize, v),
                get_lab(u as isize - 1, v),
                get_lab(u as isize - 2, v),
                get_lab(u as isize + 1, v),
            );
            if u >= 2 {
                let s_next = s;
                let s_cur = prev_s;
                let s_prev = if u >= 3 {
                    boundary_strength(
                        get_lab(u as isize - 2, v),
                        get_lab(u as isize - 3, v),
                        get_lab(u as isize - 4, v),
                        get_lab(u as isize - 1, v),
                    )
                } else {
                    0.0
                };
                if s_cur >= tau && s_cur >= s_prev && s_cur >= s_next {
                    let pos = u - 1;
                    if let Some(prev_e) = last_edge {
                        let d = pos.saturating_sub(prev_e);
                        if (1..=MAX_GRID_SPAN).contains(&d) {
                            pair_hist[d] += 1.0;
                            if d > 2 {
                                let bin = (d * 2).min(run_hist.len() - 1);
                                run_hist[bin] += 1.0;
                            }
                        }
                    }
                    last_edge = Some(pos);
                    if run_start.is_none() {
                        run_start = Some(pos);
                    }
                }
            }
            prev_s = s;
        }
    }

    let mut candidates = Vec::new();
    let mut s = 3.0f32;
    while s <= max_cell as f32 {
        candidates.push(s);
        s += if s < 12.0 {
            0.25
        } else if s < 48.0 {
            0.5
        } else {
            1.0
        };
    }

    let pair_sum: f32 = pair_hist.iter().sum();
    if pair_sum < 8.0 || candidates.is_empty() {
        return (1.0, profile);
    }

    let mut best_scale = 1.0f32;
    let mut best_score = f32::NEG_INFINITY;
    let mut scored: Vec<(f32, f32)> = Vec::with_capacity(candidates.len());

    for &cand in &candidates {
        // Estimator 1: BlockScale cosine correlation on Pairs[d]
        let mut cos_acc = 0.0f32;
        for (d, &cnt) in pair_hist.iter().enumerate().skip(1) {
            if cnt > 0.0 {
                cos_acc += cnt * (std::f32::consts::TAU * d as f32 / cand).cos();
            }
        }
        let block_score = cos_acc / pair_sum;

        // Estimator 2: ColorEdges Gaussian run histogram score
        let sigma = 0.14f32;
        let mut run_score = 0.0f32;
        let mut run_sum = 0.0f32;
        for (bin, &cnt) in run_hist.iter().enumerate().skip(2) {
            if cnt > 0.0 {
                let r = bin as f32 * 0.5;
                let n = (r / cand).round().max(1.0);
                let sig = (sigma * cand * n.sqrt()).max(1.0);
                let diff = (r - n * cand).abs() / sig;
                run_score += cnt * (-0.5 * diff * diff).exp();
                run_sum += cnt;
            }
        }
        let color_edge_score = if run_sum > 0.0 { run_score / run_sum } else { 0.0 };

        let outline_score = outline_thickness_score(&outline_hist, cand);
        let combined = if outline_hist.iter().any(|&count| count > 0.0) {
            0.50 * block_score + 0.35 * color_edge_score + 0.15 * outline_score
        } else {
            0.60 * block_score + 0.40 * color_edge_score
        };
        scored.push((cand, combined));
        if combined > best_score {
            best_score = combined;
            best_scale = cand;
        }
    }

    // Integer multiple promotion k in {2, 3}
    for k in [2.0f32, 3.0f32] {
        let target = best_scale * k;
        if target <= max_cell as f32 {
            if let Some(&(s_cand, sc)) = scored
                .iter()
                .min_by(|a, b| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()))
            {
                if (s_cand - target).abs() <= 0.75 && sc >= best_score - 0.15 {
                    best_scale = s_cand;
                    best_score = sc;
                }
            }
        }
    }

    (best_scale, profile)
}

#[cfg(test)]
mod outline_thickness_tests {
    use super::outline_thickness_score;

    #[test]
    fn outline_thickness_estimator_prefers_matching_grid_scale() {
        let mut hist = vec![0.0; 65];
        hist[8] = 12.0;
        hist[16] = 4.0;
        assert!(outline_thickness_score(&hist, 8.0) > outline_thickness_score(&hist, 6.0));
        assert_eq!(outline_thickness_score(&[], 8.0), 0.0);
    }
}

/// DP `FitCuts(e, lo, hi, scale, jitter = 0.15)` finding optimal grid cuts along one axis.
pub fn fit_cuts_dp(e: &[f32], scale: f32, jitter: f32) -> (Vec<usize>, f32) {
    let n = e.len();
    if n < 6 || scale < 2.5 {
        return ((0..=n).collect(), 0.0);
    }
    let mut g = vec![0.0f32; n];
    for i in 0..n {
        let prev = e[i.saturating_sub(1)];
        let next = e[(i + 1).min(n - 1)];
        g[i] = 0.5 * e[i] + 0.25 * prev + 0.25 * next;
    }
    let mean = g.iter().sum::<f32>() / n as f32;
    let d_min = ((scale * (1.0 - jitter)).round() as usize).max(1);
    let d_max = ((scale * (1.0 + jitter)).round() as usize).max(d_min + 1).min(n);
    let lambda = 16.0 * mean.max(1e-6);

    let mut best = vec![f32::NEG_INFINITY; n + 1];
    let mut parent = vec![0usize; n + 1];
    best[0] = 0.0;

    for k in 1..=n {
        for d in d_min..=d_max {
            if k < d {
                break;
            }
            let prev = k - d;
            if !best[prev].is_finite() {
                continue;
            }
            let edge_val = if k < n { g[k] } else { mean };
            let ratio = (d as f32 - scale) / scale;
            let cand = best[prev] + (edge_val - mean) - lambda * ratio * ratio;
            if cand > best[k] {
                best[k] = cand;
                parent[k] = prev;
            }
        }
        // Fallback step if unreachable due to remainder
        if !best[k].is_finite() && best[k - 1].is_finite() {
            best[k] = best[k - 1] - lambda;
            parent[k] = k - 1;
        }
    }

    let mut cuts = Vec::new();
    let mut cur = n;
    cuts.push(n);
    while cur > 0 {
        cur = parent[cur];
        cuts.push(cur);
    }
    cuts.reverse();

    let mut cut_sum = 0.0f32;
    let mut cut_cnt = 0usize;
    for &c in &cuts {
        if c > 0 && c < n {
            cut_sum += g[c];
            cut_cnt += 1;
        }
    }
    let mean_cuts = if cut_cnt > 0 { cut_sum / cut_cnt as f32 } else { 0.0 };
    let conf = if mean_cuts > 1e-6 {
        ((mean_cuts - mean) / mean_cuts).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (cuts, conf)
}

/// Optional Stage A snap-grid downsampler for pixel/mixel AI art before quantization.
pub fn detect_and_snap_grid(w: u32, h: u32, rgba: &[u8]) -> GridSnapResult {
    let wu = w as usize;
    let hu = h as usize;
    let mut labs = vec![None; wu * hu];
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] > 24 {
            labs[i] = Some(srgb_u8_to_oklab([px[0], px[1], px[2]]));
        }
    }

    let (sx, prof_x) = estimate_axis_scale(wu, hu, &labs, true);
    let (sy, prof_y) = estimate_axis_scale(wu, hu, &labs, false);
    let scale = if (sx - sy).abs() <= 1.5 && sx >= 2.5 && sy >= 2.5 {
        0.5 * (sx + sy)
    } else {
        sx.max(sy)
    };
    if scale < 2.8 {
        return GridSnapResult {
            width: w,
            height: h,
            rgba: rgba.to_vec(),
            scale_x: 1.0,
            scale_y: 1.0,
            confidence: 0.0,
        };
    }

    let (cuts_x, conf_x) = fit_cuts_dp(&prof_x, scale, 0.15);
    let (cuts_y, conf_y) = fit_cuts_dp(&prof_y, scale, 0.15);
    let conf = 0.5 * (conf_x + conf_y);
    let gw = cuts_x.len().saturating_sub(1);
    let gh = cuts_y.len().saturating_sub(1);
    if conf < 0.25 || gw < 4 || gh < 4 || gw * 2 > wu {
        return GridSnapResult {
            width: w,
            height: h,
            rgba: rgba.to_vec(),
            scale_x: 1.0,
            scale_y: 1.0,
            confidence: conf,
        };
    }

    let mut snapped = vec![0u8; gw * gh * 4];
    for gy in 0..gh {
        let y0 = cuts_y[gy];
        let y1 = cuts_y[gy + 1].max(y0 + 1);
        for gx in 0..gw {
            let x0 = cuts_x[gx];
            let x1 = cuts_x[gx + 1].max(x0 + 1);
            let mut best_rgb = [0u8; 4];
            let mut opaque_cnt = 0usize;
            let mut total_cnt = 0usize;
            let mut counts: HashMap<u16, (usize, [u8; 3])> = HashMap::new();
            for y in y0..y1 {
                for x in x0..x1 {
                    total_cnt += 1;
                    let idx = (y * wu + x) * 4;
                    if rgba[idx + 3] >= 128 {
                        opaque_cnt += 1;
                        let key = (((rgba[idx] as u16) >> 3) << 10)
                            | (((rgba[idx + 1] as u16) >> 3) << 5)
                            | ((rgba[idx + 2] as u16) >> 3);
                        let e = counts.entry(key).or_insert((0, [rgba[idx], rgba[idx + 1], rgba[idx + 2]]));
                        e.0 += 1;
                        e.1 = [rgba[idx], rgba[idx + 1], rgba[idx + 2]];
                    }
                }
            }
            if opaque_cnt * 2 >= total_cnt.max(1) {
                if let Some((_, (_, rgb))) = counts.into_iter().max_by_key(|&(_, (c, _))| c) {
                    best_rgb = [rgb[0], rgb[1], rgb[2], 255];
                }
            }
            let dst = (gy * gw + gx) * 4;
            snapped[dst..dst + 4].copy_from_slice(&best_rgb);
        }
    }

    GridSnapResult {
        width: gw as u32,
        height: gh as u32,
        rgba: snapped,
        scale_x: w as f32 / gw as f32,
        scale_y: h as f32 / gh as f32,
        confidence: conf,
    }
}

/// Traces gap-free crack-edge contours on `(w+1) x (h+1)` vertex grid for region label `target_label`.
pub fn trace_crack_contours(w: usize, h: usize, labels: &[u32], target_label: u32) -> Vec<(Vec<[f32; 2]>, f32)> {
    let mut adj: HashMap<(u32, u32), Vec<(u32, u32)>> = HashMap::new();
    let at = |x: isize, y: isize| -> u32 {
        if x < 0 || y < 0 || (x as usize) >= w || (y as usize) >= h {
            0
        } else {
            labels[y as usize * w + x as usize]
        }
    };

    for y in 0..h as isize {
        for x in 0..w as isize {
            if at(x, y) != target_label {
                continue;
            }
            let xu = x as u32;
            let yu = y as u32;
            if at(x, y - 1) != target_label {
                adj.entry((xu, yu)).or_default().push((xu + 1, yu));
            }
            if at(x + 1, y) != target_label {
                adj.entry((xu + 1, yu)).or_default().push((xu + 1, yu + 1));
            }
            if at(x, y + 1) != target_label {
                adj.entry((xu + 1, yu + 1)).or_default().push((xu, yu + 1));
            }
            if at(x - 1, y) != target_label {
                adj.entry((xu, yu + 1)).or_default().push((xu, yu));
            }
        }
    }

    let mut keys: Vec<(u32, u32)> = adj.keys().copied().collect();
    keys.sort_unstable();

    let mut loops = Vec::new();
    for start in keys {
        loop {
            let Some(first_next) = adj.get_mut(&start).and_then(|v| if v.is_empty() { None } else { Some(v.remove(0)) }) else {
                break;
            };
            let mut poly = vec![[start.0 as f32, start.1 as f32], [first_next.0 as f32, first_next.1 as f32]];
            let mut prev = start;
            let mut cur = first_next;
            let max_steps = (w + 1) * (h + 1) * 4;
            let mut steps = 0usize;
            while cur != start && steps < max_steps {
                steps += 1;
                let Some(nexts) = adj.get_mut(&cur) else {
                    break;
                };
                if nexts.is_empty() {
                    break;
                }
                // Prefer right-most turn when 2 edges meet at a checkerboard corner vertex
                let chosen_idx = if nexts.len() == 1 {
                    0
                } else {
                    let dx_in = cur.0 as i64 - prev.0 as i64;
                    let dy_in = cur.1 as i64 - prev.1 as i64;
                    let mut best_i = 0;
                    let mut best_cross = i64::MIN;
                    for (idx, &cand) in nexts.iter().enumerate() {
                        let dx_out = cand.0 as i64 - cur.0 as i64;
                        let dy_out = cand.1 as i64 - cur.1 as i64;
                        // In (x right, y down), negative cross = right turn
                        let turn_pref = -(dx_in * dy_out - dy_in * dx_out);
                        if turn_pref > best_cross {
                            best_cross = turn_pref;
                            best_i = idx;
                        }
                    }
                    best_i
                };
                let nxt = nexts.remove(chosen_idx);
                prev = cur;
                cur = nxt;
                if cur != start {
                    poly.push([cur.0 as f32, cur.1 as f32]);
                }
            }

            if poly.len() >= 3 {
                // Remove collinear intermediate crack vertices cleanly
                let mut simp = Vec::with_capacity(poly.len());
                let m = poly.len();
                for i in 0..m {
                    let a = poly[(i + m - 1) % m];
                    let b = poly[i];
                    let c = poly[(i + 1) % m];
                    let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
                    if cross.abs() > 1e-4 {
                        simp.push(b);
                    }
                }
                if simp.len() >= 3 {
                    let mut area2 = 0.0f32;
                    let sm = simp.len();
                    for i in 0..sm {
                        let p0 = simp[i];
                        let p1 = simp[(i + 1) % sm];
                        area2 += p0[0] * p1[1] - p1[0] * p0[1];
                    }
                    loops.push((simp, 0.5 * area2));
                }
            }
        }
    }
    loops
}

#[inline]
fn v2_sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
fn v2_add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

#[inline]
fn v2_scale(a: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] * s, a[1] * s]
}

#[inline]
fn v2_dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn v2_norm(a: [f32; 2]) -> [f32; 2] {
    let l = (a[0] * a[0] + a[1] * a[1]).sqrt();
    if l > 1e-6 { [a[0] / l, a[1] / l] } else { [0.0, 0.0] }
}

#[inline]
fn eval_cubic(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    [
        uu * u * p0[0] + 3.0 * uu * t * p1[0] + 3.0 * u * tt * p2[0] + tt * t * p3[0],
        uu * u * p0[1] + 3.0 * uu * t * p1[1] + 3.0 * u * tt * p2[1] + tt * t * p3[1],
    ]
}

/// Least-Squares circular arc check (algebraic fit, R in [1.2, 10000]).
fn try_fit_arc_cubic(pts: &[[f32; 2]], err_tol: f32) -> Option<CubicSeg> {
    if pts.len() < 5 {
        return None;
    }
    let n = pts.len() as f64;
    let (mut sx, mut sy, mut sx2, mut sy2, mut sxy, mut sx3, mut sy3, mut sx2y, mut sxy2) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let x = p[0] as f64;
        let y = p[1] as f64;
        let x2 = x * x;
        let y2 = y * y;
        sx += x;
        sy += y;
        sx2 += x2;
        sy2 += y2;
        sxy += x * y;
        sx3 += x2 * x;
        sy3 += y2 * y;
        sx2y += x2 * y;
        sxy2 += x * y2;
    }
    let c = n * sx2 - sx * sx;
    let d = n * sxy - sx * sy;
    let e = n * sx3 + n * sxy2 - (sx2 + sy2) * sx;
    let g = n * sy2 - sy * sy;
    let h = n * sx2y + n * sy3 - (sx2 + sy2) * sy;
    let denom = 2.0 * (c * g - d * d);
    if denom.abs() < 1e-6 {
        return None;
    }
    let cx = ((g * e - d * h) / denom) as f32;
    let cy = ((c * h - d * e) / denom) as f32;
    let r = (pts.iter().map(|p| ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)) as f64).sum::<f64>() / n).sqrt() as f32;
    if !(1.2..=10000.0).contains(&r) {
        return None;
    }
    let tol = err_tol.max(0.25);
    for p in pts {
        let dist = ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt();
        if (dist - r).abs() > tol {
            return None;
        }
    }
    let p0 = pts[0];
    let p3 = pts[pts.len() - 1];
    let a0 = (p0[1] - cy).atan2(p0[0] - cx);
    let a1 = (p3[1] - cy).atan2(p3[0] - cx);
    let mut delta = a1 - a0;
    while delta > std::f32::consts::PI { delta -= std::f32::consts::TAU; }
    while delta < -std::f32::consts::PI { delta += std::f32::consts::TAU; }
    if delta.abs() > std::f32::consts::FRAC_PI_2 * 1.05 {
        return None;
    }
    let kappa = (4.0 / 3.0) * (delta * 0.25).tan();
    let t0 = [-(p0[1] - cy), p0[0] - cx];
    let t3 = [-(p3[1] - cy), p3[0] - cx];
    Some(CubicSeg {
        p1: v2_add(p0, v2_scale(t0, kappa)),
        p2: v2_sub(p3, v2_scale(t3, kappa)),
        p3,
    })
}

/// Philip Schneider Least-Squares Cubic Bézier curve fitter with recursive split.
fn fit_cubic_span(
    pts: &[[f32; 2]],
    t_hat1: [f32; 2],
    t_hat2: [f32; 2],
    err_tol: f32,
    depth: u8,
    out: &mut Vec<CubicSeg>,
) {
    let n = pts.len();
    if n <= 2 || depth >= 6 {
        let p0 = pts[0];
        let p3 = pts[n - 1];
        let dist = ((p3[0] - p0[0]).powi(2) + (p3[1] - p0[1]).powi(2)).sqrt() / 3.0;
        out.push(CubicSeg {
            p1: v2_add(p0, v2_scale(t_hat1, dist)),
            p2: v2_add(p3, v2_scale(t_hat2, dist)),
            p3,
        });
        return;
    }

    if let Some(arc_seg) = try_fit_arc_cubic(pts, err_tol) {
        out.push(arc_seg);
        return;
    }

    let mut u = vec![0.0f32; n];
    for i in 1..n {
        let d = v2_sub(pts[i], pts[i - 1]);
        u[i] = u[i - 1] + (d[0] * d[0] + d[1] * d[1]).sqrt();
    }
    let total_len = u[n - 1].max(1e-5);
    for ui in &mut u {
        *ui /= total_len;
    }

    let p0 = pts[0];
    let p3 = pts[n - 1];
    let mut c = [[0.0f32; 2]; 2];
    let mut x = [0.0f32; 2];
    for (i, &t) in u.iter().enumerate() {
        let inv = 1.0 - t;
        let b0 = inv * inv * inv;
        let b1 = 3.0 * inv * inv * t;
        let b2 = 3.0 * inv * t * t;
        let b3 = t * t * t;
        let a1 = v2_scale(t_hat1, b1);
        let a2 = v2_scale(t_hat2, b2);
        c[0][0] += v2_dot(a1, a1);
        c[0][1] += v2_dot(a1, a2);
        c[1][0] = c[0][1];
        c[1][1] += v2_dot(a2, a2);
        let tmp = v2_sub(pts[i], v2_add(v2_scale(p0, b0 + b1), v2_scale(p3, b2 + b3)));
        x[0] += v2_dot(a1, tmp);
        x[1] += v2_dot(a2, tmp);
    }

    let det = c[0][0] * c[1][1] - c[0][1] * c[1][0];
    let chord = ((p3[0] - p0[0]).powi(2) + (p3[1] - p0[1]).powi(2)).sqrt();
    let (mut alpha1, mut alpha2) = if det.abs() > 1e-6 {
        (
            (x[0] * c[1][1] - c[0][1] * x[1]) / det,
            (c[0][0] * x[1] - x[0] * c[1][0]) / det,
        )
    } else {
        (chord / 3.0, chord / 3.0)
    };
    let eps = 1e-3 * chord;
    if alpha1 < eps || alpha2 < eps {
        alpha1 = chord / 3.0;
        alpha2 = chord / 3.0;
    }

    let p1 = v2_add(p0, v2_scale(t_hat1, alpha1));
    let p2 = v2_add(p3, v2_scale(t_hat2, alpha2));

    let mut max_err = 0.0f32;
    let mut split_idx = n / 2;
    for (i, &t) in u.iter().enumerate() {
        let q = eval_cubic(p0, p1, p2, p3, t);
        let d = v2_sub(pts[i], q);
        let err = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if err > max_err {
            max_err = err;
            split_idx = i;
        }
    }

    if max_err <= err_tol || n <= 3 {
        out.push(CubicSeg { p1, p2, p3 });
    } else {
        let split = split_idx.clamp(1, n - 2);
        let t_center = v2_norm(v2_sub(pts[split + 1], pts[split - 1]));
        let t_rev = [-t_center[0], -t_center[1]];
        fit_cubic_span(&pts[..=split], t_hat1, t_rev, err_tol, depth + 1, out);
        fit_cubic_span(&pts[split..], t_center, t_hat2, err_tol, depth + 1, out);
    }
}

/// Converts a raw closed polyline loop into corner-split smooth cubic Bézier segments.
pub fn fit_closed_polyline_to_beziers(
    poly: &[[f32; 2]],
    signed_area: f32,
    corner_angle_deg: f32,
    bezier_error_px: f32,
    scale_x: f32,
    scale_y: f32,
) -> ClosedBezierLoop {
    let scaled: Vec<[f32; 2]> = poly.iter().map(|p| [p[0] * scale_x, p[1] * scale_y]).collect();
    let n = scaled.len();
    if n < 3 {
        return ClosedBezierLoop {
            start: scaled.first().copied().unwrap_or([0.0, 0.0]),
            segs: Vec::new(),
            signed_area: signed_area * scale_x * scale_y,
        };
    }

    // Detect sharp corners exceeding `corner_angle_deg` (default 40 deg)
    let cos_thresh = corner_angle_deg.to_radians().cos();
    let mut corners = Vec::new();
    for i in 0..n {
        let v_prev = v2_norm(v2_sub(scaled[i], scaled[(i + n - 1) % n]));
        let v_next = v2_norm(v2_sub(scaled[(i + 1) % n], scaled[i]));
        if v2_dot(v_prev, v_next) < cos_thresh {
            corners.push(i);
        }
    }
    if corners.is_empty() {
        corners.push(0);
    }

    let mut segs = Vec::new();
    let m = corners.len();
    for ci in 0..m {
        let i0 = corners[ci];
        let i1 = corners[(ci + 1) % m];
        let mut span = Vec::new();
        let mut idx = i0;
        loop {
            span.push(scaled[idx]);
            if idx == i1 && span.len() > 1 {
                break;
            }
            idx = (idx + 1) % n;
            if span.len() > n + 1 {
                break;
            }
        }
        if span.len() >= 2 {
            let t1 = v2_norm(v2_sub(span[1], span[0]));
            let len_s = span.len();
            let t2 = v2_norm(v2_sub(span[len_s - 2], span[len_s - 1]));
            fit_cubic_span(&span, t1, t2, bezier_error_px.max(0.25), 0, &mut segs);
        }
    }

    ClosedBezierLoop {
        start: scaled[corners[0]],
        segs,
        signed_area: signed_area * scale_x * scale_y,
    }
}
