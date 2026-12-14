//! Stroke boolean operations (kernel K-GP21): Union / Intersection /
//! Difference / Xor over closed loops projected onto their Newell
//! plane. Implementation: split both rings at proper intersections,
//! classify each sub-segment by midpoint containment, keep directed
//! edges per the operation truth table, and stitch them back into
//! loops. Deviasi v1: coplanar loops assumed; collinear overlapping
//! edges and vertex-on-edge degeneracies are not split (classification
//! by midpoint still applies).

use crate::core::math::Vec3;
use std::collections::HashMap;

/// Boolean operation over two closed loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpBooleanOp {
    Union,
    Intersection,
    Difference,
    Xor,
}

fn signed_area(pts: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..pts.len() {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % pts.len()];
        a += x1 * y2 - x2 * y1;
    }
    a * 0.5
}

fn point_in_polygon(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Proper segment intersection; returns `(point, s, t)` with params on
/// segments a->b and c->d. Endpoint touches kept only when the other
/// parameter is strictly interior.
fn seg_intersect(
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    d: (f64, f64),
) -> Option<((f64, f64), f64, f64)> {
    let r = (b.0 - a.0, b.1 - a.1);
    let s = (d.0 - c.0, d.1 - c.1);
    let denom = r.0 * s.1 - r.1 * s.0;
    if denom.abs() < 1e-14 {
        return None;
    }
    let qp = (c.0 - a.0, c.1 - a.1);
    let t = (qp.0 * s.1 - qp.1 * s.0) / denom;
    let u = (qp.0 * r.1 - qp.1 * r.0) / denom;
    let eps = 1e-9;
    let s_in = (-eps..=1.0 + eps).contains(&t);
    let t_in = (-eps..=1.0 + eps).contains(&u);
    if !s_in || !t_in {
        return None;
    }
    let s_interior = t > eps && t < 1.0 - eps;
    let t_interior = u > eps && u < 1.0 - eps;
    if !s_interior && !t_interior {
        return None;
    }
    let tc = t.clamp(0.0, 1.0);
    Some(((a.0 + r.0 * tc, a.1 + r.1 * tc), tc, u.clamp(0.0, 1.0)))
}

#[derive(Clone, Copy)]
struct SubSeg {
    from: (f64, f64),
    to: (f64, f64),
}

fn split_ring(
    ring: &[(f64, f64)],
    cuts: &mut HashMap<(usize, i64, i64), Vec<(f64, (f64, f64))>>,
    self_idx: usize,
    other: &[(f64, f64)],
) {
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        for j in 0..other.len() {
            let c = other[j];
            let d = other[(j + 1) % other.len()];
            if let Some((p, s, _t)) = seg_intersect(a, b, c, d) {
                let key = (i, (p.0 * 1e9).round() as i64, (p.1 * 1e9).round() as i64);
                let _ = self_idx;
                cuts.entry(key).or_default().push((s, p));
            }
        }
    }
}

fn build_subsegs(
    ring: &[(f64, f64)],
    cuts: &HashMap<(usize, i64, i64), Vec<(f64, (f64, f64))>>,
) -> Vec<SubSeg> {
    let n = ring.len();
    let mut out = Vec::new();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        let mut splits: Vec<(f64, (f64, f64))> = Vec::new();
        for (&(ei, _, _), pts) in cuts.iter() {
            if ei == i {
                for &(s, p) in pts {
                    if s > 1e-9 && s < 1.0 - 1e-9 {
                        splits.push((s, p));
                    }
                }
            }
        }
        splits.sort_by(|x, y| x.0.total_cmp(&y.0));
        splits.dedup_by(|x, y| (x.0 - y.0).abs() < 1e-9);
        let mut prev = a;
        for (_, p) in splits {
            out.push(SubSeg { from: prev, to: p });
            prev = p;
        }
        out.push(SubSeg { from: prev, to: b });
    }
    out
}

fn qkey(p: (f64, f64)) -> (i64, i64) {
    ((p.0 * 1e9).round() as i64, (p.1 * 1e9).round() as i64)
}

fn stitch(edges: Vec<SubSeg>) -> Vec<Vec<(f64, f64)>> {
    let mut by_start: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        by_start.entry(qkey(e.from)).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for start in 0..edges.len() {
        if used[start] {
            continue;
        }
        let mut cur = start;
        let mut ring: Vec<(f64, f64)> = Vec::new();
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            ring.push(edges[cur].from);
            let end_key = qkey(edges[cur].to);
            match by_start.get(&end_key).and_then(|v| v.iter().copied().find(|&i| !used[i])) {
                Some(next) => {
                    if next == start {
                        break;
                    }
                    cur = next;
                }
                None => break,
            }
            if ring.len() > edges.len() + 2 {
                break;
            }
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }
    loops
}

/// Boolean over two closed 3D loops (coplanar assumed). Returns
/// result mother loops in 3D (holes appear as nested loops).
pub fn gp_boolean_loops(
    a_in: &[Vec3],
    b_in: &[Vec3],
    op: GpBooleanOp,
) -> Vec<Vec<Vec3>> {
    let clean = |pts: &[Vec3]| {
        let mut v: Vec<Vec3> = Vec::new();
        for p in pts {
            if v.last().is_some_and(|l: &Vec3| (*l - *p).len_sq() < 1e-18) {
                continue;
            }
            v.push(*p);
        }
        if v.len() > 1 && (v[0] - *v.last().unwrap()).len_sq() < 1e-18 {
            v.pop();
        }
        v
    };
    let a3 = clean(a_in);
    let b3 = clean(b_in);
    if a3.len() < 3 || b3.len() < 3 {
        return Vec::new();
    }
    // Plane basis from A's Newell normal.
    let mut normal = Vec3::ZERO;
    for i in 0..a3.len() {
        normal = normal + a3[i].cross(a3[(i + 1) % a3.len()]);
    }
    if normal.len_sq() < 1e-24 {
        return Vec::new();
    }
    let normal = normal.normalized();
    let origin = a3[0];
    let seed = if normal.z.abs() < 0.9 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = seed.cross(normal).normalized();
    let v = normal.cross(u);
    let proj = |p: &Vec3| {
        let rel = *p - origin;
        (rel.dot(u), rel.dot(v))
    };
    let mut a2: Vec<(f64, f64)> = a3.iter().map(proj).collect();
    let mut b2: Vec<(f64, f64)> = b3.iter().map(proj).collect();
    if signed_area(&a2) < 0.0 {
        a2.reverse();
    }
    if signed_area(&b2) < 0.0 {
        b2.reverse();
    }

    let mut cuts_a: HashMap<(usize, i64, i64), Vec<(f64, (f64, f64))>> = HashMap::new();
    let mut cuts_b: HashMap<(usize, i64, i64), Vec<(f64, (f64, f64))>> = HashMap::new();
    split_ring(&a2, &mut cuts_a, 0, &b2);
    split_ring(&b2, &mut cuts_b, 1, &a2);
    let segs_a = build_subsegs(&a2, &cuts_a);
    let segs_b = build_subsegs(&b2, &cuts_b);

    let mid = |s: &SubSeg| ((s.from.0 + s.to.0) * 0.5, (s.from.1 + s.to.1) * 0.5);
    let mut edges: Vec<SubSeg> = Vec::new();
    for s in &segs_a {
        let in_b = point_in_polygon(mid(s), &b2);
        let keep = match op {
            GpBooleanOp::Union => !in_b,
            GpBooleanOp::Intersection => in_b,
            GpBooleanOp::Difference => !in_b,
            GpBooleanOp::Xor => true,
        };
        if keep {
            if op == GpBooleanOp::Xor && in_b {
                edges.push(SubSeg { from: s.to, to: s.from });
            } else {
                edges.push(*s);
            }
        }
    }
    for s in &segs_b {
        let in_a = point_in_polygon(mid(s), &a2);
        let keep = match op {
            GpBooleanOp::Union => !in_a,
            GpBooleanOp::Intersection => in_a,
            GpBooleanOp::Difference => in_a,
            GpBooleanOp::Xor => true,
        };
        if keep {
            let reversed = (op == GpBooleanOp::Difference && in_a)
                || (op == GpBooleanOp::Xor && in_a);
            if reversed {
                edges.push(SubSeg { from: s.to, to: s.from });
            } else {
                edges.push(*s);
            }
        }
    }
    stitch(edges)
        .into_iter()
        .map(|ring| {
            ring.iter()
                .map(|&(x, y)| origin + u * x + v * y)
                .collect()
        })
        .collect()
}

/// Carver: `stroke - cutter` (difference).
pub fn gp_carver(stroke: &[Vec3], cutter: &[Vec3]) -> Vec<Vec<Vec3>> {
    gp_boolean_loops(stroke, cutter, GpBooleanOp::Difference)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(cx: f64, cy: f64, h: f64) -> Vec<Vec3> {
        vec![
            Vec3::new(cx - h, cy - h, 0.0),
            Vec3::new(cx + h, cy - h, 0.0),
            Vec3::new(cx + h, cy + h, 0.0),
            Vec3::new(cx - h, cy + h, 0.0),
        ]
    }

    fn area2(ring: &[Vec3]) -> f64 {
        let pts: Vec<(f64, f64)> = ring.iter().map(|p| (p.x, p.y)).collect();
        signed_area(&pts).abs()
    }

    fn total_area(loops: &[Vec<Vec3>]) -> f64 {
        loops.iter().map(|l| area2(l)).sum()
    }

    #[test]
    fn boolean_overlapping_squares_areas() {
        let a = sq(0.0, 0.0, 1.0); // area 4
        let b = sq(1.0, 1.0, 1.0); // overlap 1x1 = 1
        let union = gp_boolean_loops(&a, &b, GpBooleanOp::Union);
        assert!((total_area(&union) - 7.0).abs() < 1e-6, "union={:?}", union.len());
        let inter = gp_boolean_loops(&a, &b, GpBooleanOp::Intersection);
        assert!((total_area(&inter) - 1.0).abs() < 1e-6, "intersection");
        let diff = gp_boolean_loops(&a, &b, GpBooleanOp::Difference);
        assert!((total_area(&diff) - 3.0).abs() < 1e-6, "difference");
        let xor = gp_boolean_loops(&a, &b, GpBooleanOp::Xor);
        assert!((total_area(&xor) - 6.0).abs() < 1e-6, "xor");
        let carve = gp_carver(&a, &b);
        assert!((total_area(&carve) - 3.0).abs() < 1e-6, "carver = difference");
    }

    #[test]
    fn boolean_disjoint_and_contained() {
        let a = sq(0.0, 0.0, 1.0);
        let far = sq(10.0, 0.0, 1.0);
        let union = gp_boolean_loops(&a, &far, GpBooleanOp::Union);
        assert_eq!(union.len(), 2);
        assert!((total_area(&union) - 8.0).abs() < 1e-6);
        let inter = gp_boolean_loops(&a, &far, GpBooleanOp::Intersection);
        assert!(inter.is_empty());
        // B fully inside A: difference = outer + hole loop.
        let inner = sq(0.0, 0.0, 0.5);
        let diff = gp_boolean_loops(&a, &inner, GpBooleanOp::Difference);
        assert_eq!(diff.len(), 2, "outer + hole: {diff:?}");
        assert!((total_area(&diff) - 5.0).abs() < 1e-6, "4+1 boundary loops");
    }
}
