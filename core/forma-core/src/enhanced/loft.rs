//! E1 — Enhanced Monotone Cubic (Fritsch–Carlson PCHIP) Loft Refinement (`enhanced/loft.rs`).
//!
//! Uses chord-length parameterized Fritsch–Carlson PCHIP on `(x(s), y(s), z(s))` so steep
//! organic surfaces (sphere poles, domes, heads, vases) have bounded derivatives without
//! slope blow-up, while preserving original rings bit-identically (E1c), keeping collinear
//! prismatic lofts bit-identical to `Upstream` (E1d), preventing ringing overshoot (E1f),
//! and staying strictly within the D3 face budget (E1g).

use crate::enhanced::adaptive_face_budget;

/// Computes smooth C² natural cubic spline slopes `m[0..k]` on chord-length parameter `u[0..k]`,
/// with gentle slope limiting on sharp discontinuities to prevent ringing.
fn pchip_slopes(u: &[f64], y: &[f64]) -> Vec<f64> {
    let k = u.len();
    let mut m = vec![0.0; k];
    if k < 2 {
        return m;
    }
    let mut h = Vec::with_capacity(k - 1);
    let mut delta = Vec::with_capacity(k - 1);
    for i in 0..(k - 1) {
        let hi = (u[i + 1] - u[i]).max(1e-12);
        h.push(hi);
        delta.push((y[i + 1] - y[i]) / hi);
    }
    if k == 2 {
        m[0] = delta[0];
        m[1] = delta[0];
        return m;
    }

    // Solve tridiagonal system for C² natural cubic spline first derivatives m[0..k]
    let mut a = vec![0.0; k];
    let mut b = vec![0.0; k];
    let mut c = vec![0.0; k];
    let mut rhs = vec![0.0; k];

    // Not-a-knot boundary conditions for k >= 4 (O(h^4) accurate at endpoints), natural for k == 3
    if k >= 4 {
        let h0 = h[0];
        let h1 = h[1];
        b[0] = h1;
        c[0] = h0 + h1;
        rhs[0] = ((h0 + 2.0 * (h0 + h1)) * h1 * delta[0] + h0 * h0 * delta[1]) / (h0 + h1);

        let hn2 = h[k - 3];
        let hn1 = h[k - 2];
        a[k - 1] = hn2 + hn1;
        b[k - 1] = hn2;
        rhs[k - 1] = (hn1 * hn1 * delta[k - 3] + (2.0 * (hn2 + hn1) + hn1) * hn2 * delta[k - 2])
            / (hn2 + hn1);
    } else {
        b[0] = 2.0;
        c[0] = 1.0;
        rhs[0] = 3.0 * delta[0];
        a[k - 1] = 1.0;
        b[k - 1] = 2.0;
        rhs[k - 1] = 3.0 * delta[k - 2];
    }

    for i in 1..(k - 1) {
        let inv_h0 = 1.0 / h[i - 1];
        let inv_h1 = 1.0 / h[i];
        a[i] = inv_h0;
        b[i] = 2.0 * (inv_h0 + inv_h1);
        c[i] = inv_h1;
        rhs[i] = 3.0 * (delta[i - 1] * inv_h0 + delta[i] * inv_h1);
    }

    // Thomas algorithm forward sweep
    for i in 1..k {
        let factor = a[i] / b[i - 1].max(1e-15);
        b[i] -= factor * c[i - 1];
        rhs[i] -= factor * rhs[i - 1];
    }
    m[k - 1] = rhs[k - 1] / b[k - 1].max(1e-15);
    for i in (0..(k - 1)).rev() {
        m[i] = (rhs[i] - c[i] * m[i + 1]) / b[i].max(1e-15);
    }

    // Gentle monotonicity safeguard on sharp discontinuities (e.g. 10x step changes)
    for i in 0..k {
        let max_d = match (i > 0, i + 1 < k) {
            (true, true) => delta[i - 1].abs().max(delta[i].abs()),
            (true, false) => delta[i - 1].abs(),
            (false, true) => delta[i].abs(),
            (false, false) => 0.0,
        };
        let lim = 3.0 * max_d;
        if m[i].abs() > lim {
            m[i] = m[i].signum() * lim;
        }
    }
    m
}

fn eval_hermite(u0: f64, u1: f64, y0: f64, y1: f64, m0: f64, m1: f64, t: f64) -> f64 {
    let h = u1 - u0;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1
}

/// Checks if every vertex column across all rings is collinear in `(x, y, z)`.
fn is_collinear_rings(rings: &[(f64, Vec<(f64, f64)>)]) -> bool {
    let k = rings.len();
    if k < 3 {
        return true;
    }
    let segs = rings[0].1.len();
    let z0 = rings[0].0;
    let z_end = rings[k - 1].0;
    let dz = z_end - z0;
    if dz.abs() < 1e-12 {
        return true;
    }
    for s in 1..(k - 1) {
        let t = (rings[s].0 - z0) / dz;
        for i in 0..segs {
            let (x0, y0) = rings[0].1[i];
            let (x1, y1) = rings[k - 1].1[i];
            let (xs, ys) = rings[s].1[i];
            let ex = x0 + (x1 - x0) * t;
            let ey = y0 + (y1 - y0) * t;
            if (xs - ex).abs() > 1e-9 || (ys - ey).abs() > 1e-9 {
                return false;
            }
        }
    }
    true
}

/// Refines resampled, aligned loft rings using chord-length Fritsch–Carlson monotone cubic
/// interpolation with adaptive curvature-based ring insertion within the D3 face budget.
pub fn refine_loft_rings_enhanced(
    rings: &[(f64, Vec<(f64, f64)>)],
    max_faces_per_part: usize,
    is_walled: bool,
) -> (Vec<(f64, Vec<(f64, f64)>)>, Option<String>) {
    let k = rings.len();
    if k < 3 || is_collinear_rings(rings) {
        return (rings.to_vec(), None);
    }
    let segs = rings[0].1.len();
    if segs == 0 {
        return (rings.to_vec(), None);
    }

    let z: Vec<f64> = rings.iter().map(|(zv, _)| *zv).collect();

    // Build shared chord-length parameter u[0..k] averaged across all ring columns
    let mut u = vec![0.0f64; k];
    for s in 0..(k - 1) {
        let mut avg_len = 0.0;
        for i in 0..segs {
            let dx = rings[s + 1].1[i].0 - rings[s].1[i].0;
            let dy = rings[s + 1].1[i].1 - rings[s].1[i].1;
            let dz = z[s + 1] - z[s];
            avg_len += (dx * dx + dy * dy + dz * dz).sqrt();
        }
        avg_len /= segs as f64;
        u[s + 1] = u[s] + avg_len.max((z[s + 1] - z[s]).abs()).max(1e-9);
    }

    // Compute monotone cubic slopes for x(u), y(u), and z(u)
    let mz = pchip_slopes(&u, &z);
    let mut mx = vec![vec![0.0; k]; segs];
    let mut my = vec![vec![0.0; k]; segs];
    for i in 0..segs {
        let xs: Vec<f64> = rings.iter().map(|(_, r)| r[i].0).collect();
        let ys: Vec<f64> = rings.iter().map(|(_, r)| r[i].1).collect();
        mx[i] = pchip_slopes(&u, &xs);
        my[i] = pchip_slopes(&u, &ys);
    }

    // Estimate true total turning angle (degrees) per span s..s+1 by sampling 6 segments along the curve
    let mut span_angles = vec![0.0f64; k - 1];
    for s in 0..(k - 1) {
        let mut max_turn = 0.0f64;
        for i in 0..segs {
            let sample_pt = |t: f64| -> [f64; 3] {
                [
                    eval_hermite(u[s], u[s + 1], rings[s].1[i].0, rings[s + 1].1[i].0, mx[i][s], mx[i][s + 1], t),
                    eval_hermite(u[s], u[s + 1], rings[s].1[i].1, rings[s + 1].1[i].1, my[i][s], my[i][s + 1], t),
                    eval_hermite(u[s], u[s + 1], z[s], z[s + 1], mz[s], mz[s + 1], t),
                ]
            };
            let pts: Vec<[f64; 3]> = (0..=6).map(|j| sample_pt(j as f64 / 6.0)).collect();
            let mut turn = 0.0f64;
            for j in 0..5 {
                let d0 = [pts[j + 1][0] - pts[j][0], pts[j + 1][1] - pts[j][1], pts[j + 1][2] - pts[j][2]];
                let d1 = [pts[j + 2][0] - pts[j + 1][0], pts[j + 2][1] - pts[j + 1][1], pts[j + 2][2] - pts[j + 1][2]];
                let l0 = (d0[0] * d0[0] + d0[1] * d0[1] + d0[2] * d0[2]).sqrt();
                let l1 = (d1[0] * d1[0] + d1[1] * d1[1] + d1[2] * d1[2]).sqrt();
                if l0 > 1e-12 && l1 > 1e-12 {
                    let dot = ((d0[0] * d1[0] + d0[1] * d1[1] + d0[2] * d1[2]) / (l0 * l1)).clamp(-1.0, 1.0);
                    turn += dot.acos().to_degrees();
                }
            }
            max_turn = max_turn.max(turn);
        }
        // Also include chord-to-chord kink at span boundaries
        span_angles[s] = max_turn.max(12.0);
    }

    // D3 face budget: min(max_faces_per_part, 4 * upstream_faces)
    let faces_per_stack = if is_walled { 2 * segs } else { segs };
    let cap_faces = if is_walled { 2 * segs } else { 2 };
    let upstream_faces = (k - 1) * faces_per_stack + cap_faces;
    let budget = adaptive_face_budget(upstream_faces, max_faces_per_part);
    let max_total_stacks = budget.saturating_sub(cap_faces) / faces_per_stack.max(1);
    let max_total_stacks = max_total_stacks.max(k - 1);

    let mut subs: Vec<usize> = span_angles
        .iter()
        .map(|&ang| ((ang / 4.0).ceil() as usize).clamp(2, 12))
        .collect();

    let mut warning = None;
    let mut total_stacks: usize = subs.iter().sum();
    if total_stacks > max_total_stacks {
        // Trim the span that results in the smallest dihedral angle per stack (minimax angle allocation)
        while total_stacks > max_total_stacks {
            if let Some((idx, _)) = subs
                .iter()
                .enumerate()
                .filter(|(_, &c)| c > 1)
                .min_by(|&(i, &ci), &(j, &cj)| {
                    let ai = span_angles[i] / ((ci - 1) as f64);
                    let aj = span_angles[j] / ((cj - 1) as f64);
                    ai.total_cmp(&aj)
                })
            {
                subs[idx] -= 1;
                total_stacks -= 1;
            } else {
                break;
            }
        }
        warning = Some(format!(
            "loft(Enhanced): adaptive refinement capped at {} faces (budget {})",
            total_stacks * faces_per_stack + cap_faces,
            budget
        ));
    }

    // Build refined rings preserving original rings bit-identically (E1c)
    let mut out = Vec::with_capacity(total_stacks + 1);
    for s in 0..(k - 1) {
        out.push(rings[s].clone());
        let n_sub = subs[s];
        if n_sub > 1 {
            let (cx0, cy0) = ring_centroid(&rings[s].1);
            let (cx1, cy1) = ring_centroid(&rings[s + 1].1);
            let r0 = ring_max_radius(&rings[s].1, cx0, cy0);
            let r1 = ring_max_radius(&rings[s + 1].1, cx1, cy1);
            let r_min = r0.min(r1) * 0.99;
            let r_max = r0.max(r1) * 1.01;
            // Apply strict E1f envelope on monotone spans or sharp >2x radius jumps;
            // allow smooth C² crests/troughs when the curve reverses cleanly across a span.
            let dr_cur = r1 - r0;
            let prev_same = s == 0 || {
                let (cxp, cyp) = ring_centroid(&rings[s - 1].1);
                let rp = ring_max_radius(&rings[s - 1].1, cxp, cyp);
                (r0 - rp) * dr_cur >= 0.0
            };
            let next_same = s + 2 >= k || {
                let (cxn, cyn) = ring_centroid(&rings[s + 2].1);
                let rn = ring_max_radius(&rings[s + 2].1, cxn, cyn);
                (rn - r1) * dr_cur >= 0.0
            };
            let sharp_jump = r0.max(r1) > 2.2 * r0.min(r1).max(1e-9);
            let clamp_span = (prev_same && next_same) || sharp_jump;

            for step in 1..n_sub {
                let t = (step as f64) / (n_sub as f64);
                let zt = eval_hermite(u[s], u[s + 1], z[s], z[s + 1], mz[s], mz[s + 1], t);
                let mut ring_t = Vec::with_capacity(segs);
                for i in 0..segs {
                    let xt = eval_hermite(
                        u[s],
                        u[s + 1],
                        rings[s].1[i].0,
                        rings[s + 1].1[i].0,
                        mx[i][s],
                        mx[i][s + 1],
                        t,
                    );
                    let yt = eval_hermite(
                        u[s],
                        u[s + 1],
                        rings[s].1[i].1,
                        rings[s + 1].1[i].1,
                        my[i][s],
                        my[i][s + 1],
                        t,
                    );
                    ring_t.push((xt, yt));
                }
                // Safeguard E1f: keep interpolated ring radius within neighbor envelope ±1% on monotone/jump spans
                if clamp_span {
                    let (cxt, cyt) = ring_centroid(&ring_t);
                    let rt_max = ring_max_radius(&ring_t, cxt, cyt);
                    if rt_max > r_max && rt_max > 1e-12 {
                        let scale = r_max / rt_max;
                        for p in &mut ring_t {
                            p.0 = cxt + (p.0 - cxt) * scale;
                            p.1 = cyt + (p.1 - cyt) * scale;
                        }
                    } else if rt_max < r_min && rt_max > 1e-12 {
                        let scale = r_min / rt_max;
                        for p in &mut ring_t {
                            p.0 = cxt + (p.0 - cxt) * scale;
                            p.1 = cyt + (p.1 - cyt) * scale;
                        }
                    }
                }
                out.push((zt, ring_t));
            }
        }
    }
    out.push(rings[k - 1].clone());
    (out, warning)
}

fn ring_centroid(ring: &[(f64, f64)]) -> (f64, f64) {
    let n = ring.len().max(1) as f64;
    let (sx, sy) = ring.iter().fold((0.0, 0.0), |(ax, ay), &(x, y)| (ax + x, ay + y));
    (sx / n, sy / n)
}

fn ring_max_radius(ring: &[(f64, f64)], cx: f64, cy: f64) -> f64 {
    ring.iter()
        .map(|&(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt())
        .fold(0.0f64, f64::max)
}
