//! Planar convex-hull, polyline, and 2D segment distance helpers.
use super::prelude::*;

pub(crate) fn cross2(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

pub(crate) fn convex_hull_2d(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    sorted.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    if sorted.len() <= 2 {
        return sorted;
    }

    let mut lower = Vec::with_capacity(sorted.len());
    for &p in &sorted {
        while lower.len() >= 2 && cross2(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::with_capacity(sorted.len());
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross2(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

pub(crate) fn hull_area_2d(hull: &[(f64, f64)]) -> f64 {
    if hull.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..hull.len() {
        let p = hull[i];
        let q = hull[(i + 1) % hull.len()];
        a += p.0 * q.1 - q.0 * p.1;
    }
    0.5 * a.abs()
}

pub(crate) fn min_hull_caliper_width(hull: &[(f64, f64)]) -> f64 {
    if hull.len() < 3 {
        return 0.0;
    }
    let mut min_w = f64::INFINITY;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let ex = b.0 - a.0;
        let ey = b.1 - a.1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        // Inward/perpendicular unit normal (-ey, ex) / elen
        let nx = -ey / elen;
        let ny = ex / elen;
        let mut max_proj = 0.0f64;
        for &p in hull {
            let proj = ((p.0 - a.0) * nx + (p.1 - a.1) * ny).abs();
            if proj > max_proj {
                max_proj = proj;
            }
        }
        if max_proj < min_w {
            min_w = max_proj;
        }
    }
    if min_w.is_finite() {
        min_w
    } else {
        0.0
    }
}

pub(crate) fn point_in_convex_hull_2d(q: (f64, f64), hull: &[(f64, f64)], tol: f64) -> bool {
    if hull.len() < 3 {
        return false;
    }
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let ex = b.0 - a.0;
        let ey = b.1 - a.1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        // CCW hull: interior is on the left, signed distance = cross / elen >= -tol
        let dist = ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0)) / elen;
        if dist < -tol {
            return false;
        }
    }
    true
}

pub(crate) fn ortho_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_v = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let u = n.cross(ref_v).normalized();
    let v = n.cross(u).normalized();
    (u, v)
}

pub(crate) fn is_nearly_collinear_2d(pts: &[(f64, f64)], tol: f64) -> bool {
    if pts.len() <= 2 {
        return true;
    }
    let a = pts[0];
    let mut b = pts[pts.len() - 1];
    let mut max_d2 = (b.0 - a.0).powi(2) + (b.1 - a.1).powi(2);
    for &p in pts {
        let d2 = (p.0 - a.0).powi(2) + (p.1 - a.1).powi(2);
        if d2 > max_d2 {
            max_d2 = d2;
            b = p;
        }
    }
    let len = max_d2.sqrt();
    if len < 1e-6 {
        return true;
    }
    for &p in pts {
        let dist = ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)).abs() / len;
        if dist > tol {
            return false;
        }
    }
    true
}

pub(crate) fn min_dist_to_points_2d(p: (f64, f64), pts: &[(f64, f64)]) -> f64 {
    let mut best = f64::INFINITY;
    for &q in pts {
        let d = (p.0 - q.0).hypot(p.1 - q.1);
        if d < best {
            best = d;
        }
    }
    if best.is_finite() {
        best
    } else {
        0.0
    }
}

pub(crate) fn min_pt_to_polyline_2d(p: (f64, f64), poly: &[(f64, f64)]) -> f64 {
    if poly.is_empty() {
        return f64::INFINITY;
    }
    if poly.len() == 1 {
        return (p.0 - poly[0].0).hypot(p.1 - poly[0].1);
    }
    let mut best = f64::INFINITY;
    for i in 0..(poly.len() - 1) {
        let d = dist_pt_seg_2d(p, poly[i], poly[i + 1]);
        if d < best {
            best = d;
        }
    }
    best
}

pub(crate) fn chain_gap_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    // Symmetric minimum distance between polylines A and B
    let mut min_d = f64::INFINITY;
    for &p in a {
        min_d = min_d.min(min_pt_to_polyline_2d(p, b));
    }
    for &p in b {
        min_d = min_d.min(min_pt_to_polyline_2d(p, a));
    }
    min_d
}

pub(crate) fn dist_pt_seg_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let l2 = vx * vx + vy * vy;
    if l2 < 1e-12 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / l2).clamp(0.0, 1.0);
    let qx = a.0 + t * vx;
    let qy = a.1 + t * vy;
    (p.0 - qx).hypot(p.1 - qy)
}
