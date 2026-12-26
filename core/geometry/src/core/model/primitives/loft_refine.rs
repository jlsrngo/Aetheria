
use super::*;
use super::tube_loft::catmull_rom_vec3;

pub(super) fn rodrigues(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

pub(super) fn pchip_slopes(u: &[f64], y: &[f64]) -> Vec<f64> {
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

    let mut a = vec![0.0; k];
    let mut b = vec![0.0; k];
    let mut c = vec![0.0; k];
    let mut rhs = vec![0.0; k];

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

    for i in 1..k {
        let factor = a[i] / b[i - 1].max(1e-15);
        b[i] -= factor * c[i - 1];
        rhs[i] -= factor * rhs[i - 1];
    }
    m[k - 1] = rhs[k - 1] / b[k - 1].max(1e-15);
    for i in (0..(k - 1)).rev() {
        m[i] = (rhs[i] - c[i] * m[i + 1]) / b[i].max(1e-15);
    }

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

pub(super) fn eval_hermite(u0: f64, u1: f64, y0: f64, y1: f64, m0: f64, m1: f64, t: f64) -> f64 {
    let h = u1 - u0;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1
}

pub(super) fn is_collinear_rings(rings: &[(f64, Vec<(f64, f64)>)]) -> bool {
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

pub(super) fn ring_centroid(ring: &[(f64, f64)]) -> (f64, f64) {
    let n = ring.len().max(1) as f64;
    let (sx, sy) = ring.iter().fold((0.0, 0.0), |(ax, ay), &(x, y)| (ax + x, ay + y));
    (sx / n, sy / n)
}

pub(super) fn ring_max_radius(ring: &[(f64, f64)], cx: f64, cy: f64) -> f64 {
    ring.iter()
        .map(|&(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt())
        .fold(0.0f64, f64::max)
}

pub(super) fn refine_loft_rings(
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

    let mut mz = pchip_slopes(&u, &z);
    for i in 0..(k - 1) {
        let hi = (u[i + 1] - u[i]).max(1e-12);
        let d = (z[i + 1] - z[i]) / hi;
        if d.abs() <= 1e-15 {
            mz[i] = 0.0;
            mz[i + 1] = 0.0;
        } else {
            if mz[i] * d < 0.0 {
                mz[i] = 0.0;
            }
            if mz[i + 1] * d < 0.0 {
                mz[i + 1] = 0.0;
            }
            let alpha = mz[i] / d;
            let beta = mz[i + 1] / d;
            let r2 = alpha * alpha + beta * beta;
            if r2 > 9.0 {
                let tau = 3.0 / r2.sqrt();
                mz[i] = tau * alpha * d;
                mz[i + 1] = tau * beta * d;
            }
        }
    }
    let mut mx = vec![vec![0.0; k]; segs];
    let mut my = vec![vec![0.0; k]; segs];
    for i in 0..segs {
        let xs: Vec<f64> = rings.iter().map(|(_, r)| r[i].0).collect();
        let ys: Vec<f64> = rings.iter().map(|(_, r)| r[i].1).collect();
        mx[i] = pchip_slopes(&u, &xs);
        my[i] = pchip_slopes(&u, &ys);
    }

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
        span_angles[s] = max_turn.max(12.0);
    }

    let faces_per_stack = if is_walled { 2 * segs } else { segs };
    let cap_faces = if is_walled { 2 * segs } else { 2 };
    let upstream_faces = (k - 1) * faces_per_stack + cap_faces;
    let budget = crate::verify::adaptive_face_budget(upstream_faces, max_faces_per_part);
    let max_total_stacks = (budget.saturating_sub(cap_faces) / faces_per_stack.max(1)).max(k - 1);

    let mut subs: Vec<usize> = span_angles
        .iter()
        .map(|&ang| ((ang / 4.0).ceil() as usize).clamp(2, 12))
        .collect();

    let mut warning = None;
    let mut total_stacks: usize = subs.iter().sum();
    if total_stacks > max_total_stacks {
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
            "loft: adaptive refinement capped at {} faces (budget {})",
            total_stacks * faces_per_stack + cap_faces,
            budget
        ));
    }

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

pub(super) fn is_bilinear_grid(grid: &[Vec<Vec3>], wrap_u: bool) -> bool {
    let rows = grid.len();
    if rows < 2 {
        return true;
    }
    let cols = grid[0].len();
    if cols < 2 {
        return true;
    }
    if wrap_u && cols >= 3 {
        return false;
    }
    for row in grid {
        for c in 1..(cols.saturating_sub(1)) {
            let mid = (row[c - 1] + row[c + 1]) * 0.5;
            if (row[c] - mid).len() > 1e-9 {
                return false;
            }
        }
    }
    for r in 1..(rows.saturating_sub(1)) {
        for c in 0..cols {
            let mid = (grid[r - 1][c] + grid[r + 1][c]) * 0.5;
            if (grid[r][c] - mid).len() > 1e-9 {
                return false;
            }
        }
    }
    true
}

pub(super) fn refine_sheet_grid(
    grid: &[Vec<Vec3>],
    wrap_u: bool,
    max_faces_per_part: usize,
) -> (Vec<Vec<Vec3>>, Option<String>) {
    let rows = grid.len();
    if rows < 2 || grid[0].len() < 2 || is_bilinear_grid(grid, wrap_u) {
        return (grid.to_vec(), None);
    }
    let cols = grid[0].len();
    if grid.iter().any(|r| r.len() != cols) {
        return (grid.to_vec(), None);
    }

    let u_spans = if wrap_u { cols } else { cols - 1 };
    let v_spans = rows - 1;
    let upstream_quads = u_spans * v_spans;
    let upstream_faces = 2 * upstream_quads + 2 * (u_spans + v_spans);
    let budget = crate::verify::adaptive_face_budget(upstream_faces, max_faces_per_part);

    let mut u_bend = 0.0f64;
    for row in grid {
        for c in 0..u_spans {
            if !wrap_u && (c == 0 || c + 1 >= cols) {
                continue;
            }
            let prev = row[(c + cols - 1) % cols];
            let next = row[(c + 1) % cols];
            u_bend = u_bend.max((row[c] - (prev + next) * 0.5).len());
        }
    }
    let mut v_bend = 0.0f64;
    for r in 1..(rows.saturating_sub(1)) {
        for c in 0..cols {
            v_bend = v_bend.max((grid[r][c] - (grid[r - 1][c] + grid[r + 1][c]) * 0.5).len());
        }
    }

    let fits = |su: usize, sv: usize| -> bool {
        let q = (u_spans * su) * (v_spans * sv);
        let rim = if wrap_u { 2 * (u_spans * su) } else { 2 * (u_spans * su + v_spans * sv) };
        2 * q + rim <= budget
    };

    let (sub_u, sub_v, warning) = if v_bend < 1e-6 && u_bend >= 1e-6 {
        let mut su = 4usize;
        while su > 1 && !fits(su, 1) {
            su -= 1;
        }
        (su, 1usize, None)
    } else if u_bend < 1e-6 && v_bend >= 1e-6 {
        let mut sv = 4usize;
        while sv > 1 && !fits(1, sv) {
            sv -= 1;
        }
        (1usize, sv, None)
    } else if fits(2, 2) {
        (2usize, 2usize, None)
    } else if fits(2, 1) {
        (
            2,
            1,
            Some(format!(
                "sheet: bicubic refinement capped to 2x1 within budget {budget}"
            )),
        )
    } else {
        (
            1,
            1,
            Some(format!(
                "sheet: skipped refinement to stay within budget {budget}"
            )),
        )
    };

    if sub_u == 1 && sub_v == 1 {
        return (grid.to_vec(), warning);
    }

    let mut row_refined: Vec<Vec<Vec3>> = Vec::with_capacity(rows);
    for row in grid {
        let mut new_row = Vec::with_capacity(if wrap_u {
            cols * sub_u
        } else {
            (cols - 1) * sub_u + 1
        });
        for c in 0..u_spans {
            new_row.push(row[c]);
            let p0 = if wrap_u {
                row[(c + cols - 1) % cols]
            } else if c == 0 {
                if cols >= 3 {
                    row[0] * 3.0 - row[1] * 3.0 + row[2]
                } else {
                    row[0] * 2.0 - row[1]
                }
            } else {
                row[c - 1]
            };
            let p1 = row[c];
            let p2 = row[(c + 1) % cols];
            let p3 = if wrap_u {
                row[(c + 2) % cols]
            } else if c + 2 >= cols {
                if cols >= 3 {
                    row[cols - 1] * 3.0 - row[cols - 2] * 3.0 + row[cols - 3]
                } else {
                    row[cols - 1] * 2.0 - row[cols - 2]
                }
            } else {
                row[c + 2]
            };
            for s in 1..sub_u {
                let t = (s as f64) / (sub_u as f64);
                new_row.push(catmull_rom_vec3(p0, p1, p2, p3, t));
            }
        }
        if !wrap_u {
            new_row.push(row[cols - 1]);
        }
        row_refined.push(new_row);
    }

    if sub_v == 1 {
        return (row_refined, warning);
    }

    let new_cols = row_refined[0].len();
    let mut out: Vec<Vec<Vec3>> = Vec::with_capacity((rows - 1) * sub_v + 1);
    for r in 0..v_spans {
        out.push(row_refined[r].clone());
        for s in 1..sub_v {
            let t = (s as f64) / (sub_v as f64);
            let mut interp_row = Vec::with_capacity(new_cols);
            for c in 0..new_cols {
                let p0 = if r == 0 {
                    if rows >= 3 {
                        row_refined[0][c] * 3.0 - row_refined[1][c] * 3.0 + row_refined[2][c]
                    } else {
                        row_refined[0][c] * 2.0 - row_refined[1][c]
                    }
                } else {
                    row_refined[r - 1][c]
                };
                let p1 = row_refined[r][c];
                let p2 = row_refined[r + 1][c];
                let p3 = if r + 2 >= rows {
                    if rows >= 3 {
                        row_refined[rows - 1][c] * 3.0 - row_refined[rows - 2][c] * 3.0
                            + row_refined[rows - 3][c]
                    } else {
                        row_refined[rows - 1][c] * 2.0 - row_refined[rows - 2][c]
                    }
                } else {
                    row_refined[r + 2][c]
                };
                interp_row.push(catmull_rom_vec3(p0, p1, p2, p3, t));
            }
            out.push(interp_row);
        }
    }
    out.push(row_refined[rows - 1].clone());

    (out, warning)
}

#[cfg(test)]
mod tests {
    use super::refine_loft_rings;

    #[test]
    fn refine_loft_rings_preserves_monotonic_z_across_steep_profile_jumps() {
        let ring = |r: f64| -> Vec<(f64, f64)> {
            (0..12)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64) / 12.0;
                    (r * a.cos(), r * a.sin())
                })
                .collect()
        };
        let rings = vec![
            (0.110, ring(0.08)),
            (0.112, ring(0.08)),
            (0.114, ring(0.064)),
            (0.116, ring(0.064)),
            (0.118, ring(0.08)),
            (0.120, ring(0.08)),
        ];
        let (refined, _) = refine_loft_rings(&rings, 50_000, false);
        assert!(refined.len() > rings.len());
        for w in refined.windows(2) {
            assert!(w[1].0 > w[0].0, "non-monotone refined z: {} <= {}", w[1].0, w[0].0);
        }
    }
}


