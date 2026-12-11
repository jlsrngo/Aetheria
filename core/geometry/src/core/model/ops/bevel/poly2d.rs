//! 2D polygon utilities for bevel footprints (simplify, offset, inset, clearance).
use super::super::*;

pub(crate) fn simplify_collinear_2d(pts: &[(f64, f64)], rel_eps: f64) -> Vec<(f64, f64)> {
    let mut cur: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if cur
            .last()
            .is_none_or(|&q| (p.0 - q.0).hypot(p.1 - q.1) > 1e-12)
        {
            cur.push(p);
        }
    }
    if cur.len() > 1
        && cur
            .last()
            .is_some_and(|&last| (cur[0].0 - last.0).hypot(cur[0].1 - last.1) <= 1e-12)
    {
        cur.pop();
    }
    let mut changed = true;
    while changed && cur.len() >= 3 {
        changed = false;
        let n = cur.len();
        let mut next_pts = Vec::with_capacity(n);
        for i in 0..n {
            let a = cur[(i + n - 1) % n];
            let b = cur[i];
            let c = cur[(i + 1) % n];
            let dx1 = b.0 - a.0;
            let dy1 = b.1 - a.1;
            let dx2 = c.0 - b.0;
            let dy2 = c.1 - b.1;
            let l1 = dx1.hypot(dy1);
            let l2 = dx2.hypot(dy2);
            if l1 < 1e-12 || l2 < 1e-12 {
                changed = true;
                continue;
            }
            let cross = (dx1 * dy2 - dy1 * dx2).abs();
            let dot = dx1 * dx2 + dy1 * dy2;
            if cross <= rel_eps * l1 * l2 && dot > 0.0 {
                changed = true;
                continue;
            }
            next_pts.push(b);
        }
        cur = next_pts;
    }
    cur
}

pub(crate) fn point_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > p.1) != (yj > p.1)) && (p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub(crate) fn poly_has_self_intersection_2d(poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segs_properly_intersect(a, b, poly[j], poly[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn loops_disjoint_and_contained(outer: &[(f64, f64)], hole: &[(f64, f64)]) -> bool {
    if hole.is_empty() || outer.len() < 3 {
        return false;
    }
    if !hole.iter().all(|&p| point_in_poly_2d(p, outer)) {
        return false;
    }
    let no = outer.len();
    let nh = hole.len();
    for i in 0..no {
        let a = outer[i];
        let b = outer[(i + 1) % no];
        for j in 0..nh {
            if segs_properly_intersect(a, b, hole[j], hole[(j + 1) % nh]) {
                return false;
            }
        }
    }
    true
}

/// Left-hand 2D polygon offset by `dist` (inward for CCW outer polygons, outward-into-solid for CW holes).
/// Trims locally inverted short edges (e.g. corner fillets with `radius <= dist`) cleanly.
pub(crate) fn offset_polygon_2d(pts: &[(f64, f64)], dist: f64) -> Option<Vec<(f64, f64)>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    // Each active line: (origin on offset line, unit direction vector)
    let mut lines: Vec<((f64, f64), (f64, f64))> = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        if len < 1e-12 {
            continue;
        }
        let dir = (dx / len, dy / len);
        let left_n = (-dir.1, dir.0);
        lines.push(((a.0 + left_n.0 * dist, a.1 + left_n.1 * dist), dir));
    }
    let orig_area = poly_area_2d(pts);

    for _iter in 0..=n {
        let m = lines.len();
        if m < 3 {
            return None;
        }
        let mut merged_parallel = false;
        let mut q: Vec<(f64, f64)> = Vec::with_capacity(m);
        for i in 0..m {
            let j = (i + 1) % m;
            let (o1, d1) = lines[i];
            let (o2, d2) = lines[j];
            let det = d1.0 * d2.1 - d1.1 * d2.0;
            if det.abs() < 1e-9 {
                if d1.0 * d2.0 + d1.1 * d2.1 > 0.0 {
                    lines.remove(j);
                    merged_parallel = true;
                    break;
                } else {
                    return None;
                }
            }
            let diff = (o2.0 - o1.0, o2.1 - o1.1);
            let t = (diff.0 * d2.1 - diff.1 * d2.0) / det;
            q.push((o1.0 + t * d1.0, o1.1 + t * d1.1));
        }
        if merged_parallel {
            continue;
        }

        let mut drop_idx = None;
        for i in 0..m {
            let p_start = q[(i + m - 1) % m];
            let p_end = q[i];
            let dir = lines[i].1;
            let proj = (p_end.0 - p_start.0) * dir.0 + (p_end.1 - p_start.1) * dir.1;
            if proj <= 1e-9 {
                drop_idx = Some(i);
                break;
            }
        }
        if let Some(idx) = drop_idx {
            lines.remove(idx);
            continue;
        }

        let ordered: Vec<(f64, f64)> = (0..m).map(|i| q[(i + m - 1) % m]).collect();
        let simp = simplify_collinear_2d(&ordered, 1e-7);
        if simp.len() < 3 {
            return None;
        }
        let new_area = poly_area_2d(&simp);
        if (orig_area > 0.0 && new_area <= 1e-12) || (orig_area < 0.0 && new_area >= -1e-12) {
            return None;
        }
        if poly_has_self_intersection_2d(&simp) {
            return None;
        }
        return Some(simp);
    }
    None
}

pub(crate) fn inset_ccw_poly(poly: &[(f64, f64)], inset_d: f64) -> Vec<(f64, f64)> {
    if inset_d <= 1e-9 {
        return poly.to_vec();
    }
    let n = poly.len();
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        // Inward normals for CCW polygon: (-ey, ex)
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            let mx = (n1.0 + n2.0) / denom;
            let my = (n1.1 + n2.1) / denom;
            out.push((curr.0 + mx * inset_d, curr.1 + my * inset_d));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            out.push((curr.0 + dx / dl * inset_d, curr.1 + dy / dl * inset_d));
        }
    }
    out
}

/// Compute a conservative upper bound on inward 2D polygon inset distance so opposite edges
/// cannot cross and no edge can invert during `try_bevel_z_rims`.
pub(crate) fn max_safe_poly_inset(poly: &[(f64, f64)]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    // Precompute miter directions matching `inset_ccw_poly`
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;

    let mut miters = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            miters.push(((n1.0 + n2.0) / denom, (n1.1 + n2.1) / denom));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            miters.push((dx / dl, dy / dl));
        }
    }

    let mut max_d = f64::INFINITY;
    // 1. Edge-collapse bound: keep every edge >= 10% of its original length
    for i in 0..n {
        let j = (i + 1) % n;
        let ex = poly[j].0 - poly[i].0;
        let ey = poly[j].1 - poly[i].1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        let tx = ex / elen;
        let ty = ey / elen;
        let shrink_rate =
            (miters[i].0 * tx + miters[i].1 * ty) - (miters[j].0 * tx + miters[j].1 * ty);
        if shrink_rate > 1e-9 {
            max_d = max_d.min(0.9 * elen / shrink_rate);
        }
    }

    // 2. Opposite-edge clearance bound: prevent vertex/edge collisions across thin walls & rods
    let point_seg_dist = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - a.0).hypot(p.1 - a.1);
        }
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
        let qx = a.0 + dx * t;
        let qy = a.1 + dy * t;
        (p.0 - qx).hypot(p.1 - qy)
    };
    if n <= 128 {
        for i in 0..n {
            let p = poly[i];
            let mi = miters[i];
            let prev_edge = (i + n - 1) % n;
            for e in 0..n {
                if e == i || e == prev_edge {
                    continue;
                }
                let a = poly[e];
                let b = poly[(e + 1) % n];
                let ex = b.0 - a.0;
                let ey = b.1 - a.1;
                let el = ex.hypot(ey);
                if el < 1e-12 {
                    continue;
                }
                // Only check opposing walls (whose inward normal faces opposite to vertex miter)
                let ne = (-ey / el, ex / el);
                if mi.0 * ne.0 + mi.1 * ne.1 >= -0.1 {
                    continue;
                }
                let dist = point_seg_dist(p, a, b);
                // Two opposite walls approach each other at speed ~2*d, so clamp at 0.45 * clearance
                max_d = max_d.min(0.45 * dist);
            }
        }
    } else {
        // O(n) fallback for very dense polygons: distance from centroid to each edge
        for e in 0..n {
            let dist = point_seg_dist((cx, cy), poly[e], poly[(e + 1) % n]);
            max_d = max_d.min(0.9 * dist);
        }
    }

    if max_d.is_finite() {
        max_d.max(0.0)
    } else {
        0.0
    }
}

/// Minimum 2D Euclidean distance between two closed polygons `a` and `b`.
pub(crate) fn min_poly_clearance_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let point_seg_dist = |p: (f64, f64), s0: (f64, f64), s1: (f64, f64)| -> f64 {
        let dx = s1.0 - s0.0;
        let dy = s1.1 - s0.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - s0.0).hypot(p.1 - s0.1);
        }
        let t = (((p.0 - s0.0) * dx + (p.1 - s0.1) * dy) / l2).clamp(0.0, 1.0);
        (p.0 - (s0.0 + dx * t)).hypot(p.1 - (s0.1 + dy * t))
    };
    let mut best = f64::INFINITY;
    for &p in a {
        for j in 0..b.len() {
            best = best.min(point_seg_dist(p, b[j], b[(j + 1) % b.len()]));
        }
    }
    for &p in b {
        for j in 0..a.len() {
            best = best.min(point_seg_dist(p, a[j], a[(j + 1) % a.len()]));
        }
    }
    best
}
