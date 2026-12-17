//! Polygon clipping, local plane subdivision, and triangle overlap primitives.
use super::prelude::*;
use super::*;

/// Compute the 1D interval `[min, max]` along `dir` where triangle `v` intersects a plane
/// given vertex signed distances `d` to that plane. Returns `None` if all vertices are
/// strictly on one side of the plane.
#[inline]
pub(crate) fn tri_plane_interval(
    v: &[Vec3; 3],
    d: [f64; 3],
    dir: Vec3,
    plane_eps: f64,
) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut any = false;
    for i in 0..3 {
        let di = d[i];
        if di.abs() <= plane_eps {
            let t = dir.dot(v[i]);
            lo = lo.min(t);
            hi = hi.max(t);
            any = true;
        }
        let j = (i + 1) % 3;
        let dj = d[j];
        if (di > plane_eps && dj < -plane_eps) || (di < -plane_eps && dj > plane_eps) {
            let s = (di / (di - dj)).clamp(0.0, 1.0);
            let p = v[i].lerp(v[j], s);
            let t = dir.dot(p);
            lo = lo.min(t);
            hi = hi.max(t);
            any = true;
        }
    }
    if any {
        Some((lo, hi))
    } else {
        None
    }
}

/// Fast 2D Separating Axis Test for two coplanar triangles sharing normal `n`.
#[inline]
pub(crate) fn coplanar_tris_overlap(ta: &Tri, tb: &Tri, plane_eps: f64) -> bool {
    let n = ta.normal;
    for (p, q) in [(ta, tb), (tb, ta)] {
        for i in 0..3 {
            let a = p.v[i];
            let b = p.v[(i + 1) % 3];
            let c = p.v[(i + 2) % 3];
            // Outward normal in plane
            let mut en = (b - a).cross(n);
            if en.dot(c - a) > 0.0 {
                en = -en;
            }
            let l = en.len();
            if l < 1e-12 {
                continue;
            }
            let en = en / l;
            let w = en.dot(a);
            if en.dot(q.v[0]) - w > plane_eps
                && en.dot(q.v[1]) - w > plane_eps
                && en.dot(q.v[2]) - w > plane_eps
            {
                return false;
            }
        }
    }
    true
}

/// Split a convex polygon (moved by value with cached AABB — zero clones when unsplit!) by plane
/// `(n, w)` ONLY IF its AABB overlaps `cut_aabb` AND its cut segment along `line_dir` overlaps
/// `[seg_lo, seg_hi]` (within `coplanar_eps`). Prevents O(k^2) distant shattering!
#[inline]
#[expect(
    clippy::too_many_arguments,
    reason = "hot inner-loop plane clipper taking precomputed plane, segment, AABB, and tolerance bounds"
)]
pub(crate) fn split_poly_by_plane_guarded(
    poly: PolyVerts,
    p_bb: Aabb,
    n: Vec3,
    w: f64,
    line_dir: Vec3,
    seg_lo: f64,
    seg_hi: f64,
    cut_aabb: &Aabb,
    plane_eps: f64,
    coplanar_eps: f64,
    out: &mut Vec<(PolyVerts, Aabb)>,
) {
    if !p_bb.overlaps(cut_aabb, coplanar_eps) {
        out.push((poly, p_bb));
        return;
    }
    let len = poly.len();
    let mut has_pos = false;
    let mut has_neg = false;
    let mut dists: SmallVec<[f64; 8]> = SmallVec::with_capacity(len);
    for &v in &poly {
        let d = n.dot(v) - w;
        dists.push(d);
        if d > plane_eps {
            has_pos = true;
        } else if d < -plane_eps {
            has_neg = true;
        }
    }
    if !(has_pos && has_neg) {
        out.push((poly, p_bb));
        return;
    }

    // Fast pre-check: compute the cut interval [p_lo, p_hi] AND cache crossing points so we never divide/lerp twice!
    let mut p_lo = f64::INFINITY;
    let mut p_hi = f64::NEG_INFINITY;
    let mut crossings: SmallVec<[(usize, Vec3); 2]> = SmallVec::new();
    for i in 0..len {
        let di = dists[i];
        if di.abs() <= plane_eps {
            let t = line_dir.dot(poly[i]);
            p_lo = p_lo.min(t);
            p_hi = p_hi.max(t);
        }
        let j = (i + 1) % len;
        let dj = dists[j];
        if (di > plane_eps && dj < -plane_eps) || (di < -plane_eps && dj > plane_eps) {
            let s = (di / (di - dj)).clamp(0.0, 1.0);
            let p = poly[i].lerp(poly[j], s);
            crossings.push((i, p));
            let t = line_dir.dot(p);
            p_lo = p_lo.min(t);
            p_hi = p_hi.max(t);
        }
    }
    if p_hi < seg_lo - coplanar_eps || p_lo > seg_hi + coplanar_eps {
        out.push((poly, p_bb));
        return;
    }

    let mut front: PolyVerts = SmallVec::with_capacity(len + 1);
    let mut back: PolyVerts = SmallVec::with_capacity(len + 1);
    let mut f_bb = Aabb::empty();
    let mut b_bb = Aabb::empty();
    let mut c_cursor = 0usize;
    for i in 0..len {
        let di = dists[i];
        let vi = poly[i];
        if di >= -plane_eps {
            front.push(vi);
            f_bb.include(vi);
        }
        if di <= plane_eps {
            back.push(vi);
            b_bb.include(vi);
        }
        if c_cursor < crossings.len() && crossings[c_cursor].0 == i {
            let p = crossings[c_cursor].1;
            c_cursor += 1;
            front.push(p);
            f_bb.include(p);
            back.push(p);
            b_bb.include(p);
        }
    }
    if front.len() >= 3 {
        out.push((front, f_bb));
    }
    if back.len() >= 3 {
        out.push((back, b_bb));
    }
}

pub(crate) struct CutPlane {
    n: Vec3,
    w: f64,
    line_dir: Vec3,
    seg_lo: f64,
    seg_hi: f64,
    aabb: Aabb,
}

/// Clip a single triangle `ta` against ONLY the deduplicated local planes of opposing triangles
/// `other_tris[cand]` that ACTUALLY intersect `ta` in 3D (Möller 1997 interval test + plane merge).
#[expect(
    clippy::too_many_arguments,
    reason = "local triangle clip worker threading caller scratch buffers and tolerance configuration"
)]
pub(crate) fn subdivide_tri_local(
    ta: &Tri,
    cands: &[u32],
    other_tris: &[Tri],
    scratch_a: &mut Vec<(PolyVerts, Aabb)>,
    scratch_b: &mut Vec<(PolyVerts, Aabb)>,
    cuts: &mut Vec<CutPlane>,
    coplanar_cands: &mut Vec<u32>,
    tol: &BoolTolerances,
) -> bool {
    scratch_a.clear();
    cuts.clear();
    coplanar_cands.clear();
    let plane_eps = tol.plane_eps;
    let coplanar_eps = tol.coplanar_eps;

    for &ci in cands {
        let tb = &other_tris[ci as usize];
        let d0 = ta.normal.dot(tb.v[0]) - ta.w;
        let d1 = ta.normal.dot(tb.v[1]) - ta.w;
        let d2 = ta.normal.dot(tb.v[2]) - ta.w;
        if (d0 > plane_eps && d1 > plane_eps && d2 > plane_eps)
            || (d0 < -plane_eps && d1 < -plane_eps && d2 < -plane_eps)
        {
            continue;
        }
        let dot_n = ta.normal.dot(tb.normal).abs();
        if dot_n > 1.0 - 1e-6 {
            if !coplanar_tris_overlap(ta, tb, plane_eps) {
                continue;
            }
            coplanar_cands.push(ci);
            for ei in 0..3 {
                let va = tb.v[ei];
                let vb = tb.v[(ei + 1) % 3];
                let edge = vb - va;
                let elen = edge.len();
                if elen < 1e-12 {
                    continue;
                }
                let edge_dir = edge / elen;
                let en = edge.cross(tb.normal).normalized();
                if en.len_sq() < 1e-12 {
                    continue;
                }
                let ew = en.dot(va);
                let s0 = edge_dir.dot(va);
                let s1 = edge_dir.dot(vb);
                let (seg_lo, seg_hi) = if s0 <= s1 { (s0, s1) } else { (s1, s0) };
                let ebb = Aabb {
                    min: va.min(vb),
                    max: va.max(vb),
                };
                push_or_merge_cut(cuts, en, ew, edge_dir, seg_lo, seg_hi, ebb);
            }
        } else {
            let e0 = tb.normal.dot(ta.v[0]) - tb.w;
            let e1 = tb.normal.dot(ta.v[1]) - tb.w;
            let e2 = tb.normal.dot(ta.v[2]) - tb.w;
            if (e0 > plane_eps && e1 > plane_eps && e2 > plane_eps)
                || (e0 < -plane_eps && e1 < -plane_eps && e2 < -plane_eps)
            {
                continue;
            }
            let line_dir = ta.normal.cross(tb.normal);
            let llen = line_dir.len();
            if llen < 1e-12 {
                continue;
            }
            let line_dir = line_dir / llen;
            let Some((tb_lo, tb_hi)) = tri_plane_interval(&tb.v, [d0, d1, d2], line_dir, plane_eps)
            else {
                continue;
            };
            let Some((ta_lo, ta_hi)) = tri_plane_interval(&ta.v, [e0, e1, e2], line_dir, plane_eps)
            else {
                continue;
            };
            if ta_hi < tb_lo - coplanar_eps || tb_hi < ta_lo - coplanar_eps {
                continue;
            }
            push_or_merge_cut(cuts, tb.normal, tb.w, line_dir, tb_lo, tb_hi, tb.aabb);
        }
    }

    if cuts.is_empty() {
        return false;
    }

    let mut init: PolyVerts = SmallVec::new();
    init.extend_from_slice(&ta.v);
    scratch_a.push((init, ta.aabb));

    let mut did_split = false;
    for cut in cuts.iter() {
        // Hard OOM guard on pathological/self-intersecting fuzzed meshes
        if scratch_a.len() >= 4096 {
            break;
        }
        let prev_len = scratch_a.len();
        scratch_b.clear();
        for (p, p_bb) in scratch_a.drain(..) {
            split_poly_by_plane_guarded(
                p,
                p_bb,
                cut.n,
                cut.w,
                cut.line_dir,
                cut.seg_lo,
                cut.seg_hi,
                &cut.aabb,
                plane_eps,
                coplanar_eps,
                scratch_b,
            );
        }
        if scratch_b.len() > prev_len {
            did_split = true;
        }
        std::mem::swap(scratch_a, scratch_b);
    }
    did_split
}

#[inline]
pub(crate) fn push_or_merge_cut(
    cuts: &mut Vec<CutPlane>,
    mut n: Vec3,
    mut w: f64,
    mut line_dir: Vec3,
    mut seg_lo: f64,
    mut seg_hi: f64,
    aabb: Aabb,
) {
    // Canonicalize normal sign so coplanar opposing tris merge cleanly
    let flip = if n.x.abs() > 1e-7 {
        n.x < 0.0
    } else if n.y.abs() > 1e-7 {
        n.y < 0.0
    } else {
        n.z < 0.0
    };
    if flip {
        n = -n;
        w = -w;
    }
    for c in cuts.iter_mut() {
        if c.n.dot(n) > 1.0 - 1e-8 && (c.w - w).abs() < 1e-6 {
            // Same plane! Align line_dir sign and merge interval if overlapping/adjacent
            let d = c.line_dir.dot(line_dir);
            if d.abs() > 1.0 - 1e-6 {
                if d < 0.0 {
                    let (lo, hi) = (-seg_hi, -seg_lo);
                    seg_lo = lo;
                    seg_hi = hi;
                    line_dir = -line_dir;
                }
                if seg_hi >= c.seg_lo - 1e-4 && seg_lo <= c.seg_hi + 1e-4 {
                    c.seg_lo = c.seg_lo.min(seg_lo);
                    c.seg_hi = c.seg_hi.max(seg_hi);
                    c.aabb.min = c.aabb.min.min(aabb.min);
                    c.aabb.max = c.aabb.max.max(aabb.max);
                    return;
                }
            }
        }
    }
    cuts.push(CutPlane {
        n,
        w,
        line_dir,
        seg_lo,
        seg_hi,
        aabb,
    });
}

#[inline]
pub(crate) fn point_in_tri_3d(p: Vec3, t: &Tri) -> bool {
    let e0 = t.v[1] - t.v[0];
    let e1 = t.v[2] - t.v[1];
    let e2 = t.v[0] - t.v[2];
    // Exact edge-side signs (kernel K7): orient2d on the dominant-axis
    // projection replaces cross . normalized-normal. Every edge orient must
    // share the triangle's own projected orientation sign (or be zero);
    // this is the caller-visible contract for near-plane points.
    let n = t.normal;
    let proj = |q: Vec3| -> (f64, f64) {
        if n.x.abs() >= n.y.abs() && n.x.abs() >= n.z.abs() {
            (q.y, q.z)
        } else if n.y.abs() >= n.z.abs() {
            (q.z, q.x)
        } else {
            (q.x, q.y)
        }
    };
    let base = orient2d_sign(proj(t.v[0]), proj(t.v[1]), proj(t.v[2]));
    if base != 0 {
        let inside = (0..3).all(|i| {
            let s = orient2d_sign(
                proj(t.v[i]),
                proj(t.v[(i + 1) % 3]),
                proj(p),
            );
            s == 0 || s == base
        });
        if inside {
            return true;
        }
    }
    // Outside, `p` is in when within 1e-7 of an edge, the edge itself and not its line: past a
    // needle's sharp corner both long edges' lines stay that close for far longer than the needle.
    let q = p - t.normal * (t.normal.dot(p) - t.w);
    [(t.v[0], e0), (t.v[1], e1), (t.v[2], e2)]
        .into_iter()
        .any(|(a, e)| {
            let s = (q - a).dot(e) / e.len_sq().max(1e-300);
            (q - (a + e * s.clamp(0.0, 1.0))).len_sq() <= 1e-14
        })
}

#[inline]
pub(crate) fn clip_poly_2d_halfplane(
    poly: &[(f64, f64)],
    a: (f64, f64),
    b: (f64, f64),
) -> SmallVec<[(f64, f64); 8]> {
    let mut out: SmallVec<[(f64, f64); 8]> = SmallVec::new();
    let n = poly.len();
    if n == 0 {
        return out;
    }
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let side = |p: (f64, f64)| -> f64 { dx * (p.1 - a.1) - dy * (p.0 - a.0) };
    let mut prev = poly[n - 1];
    let mut prev_s = side(prev);
    for &curr in poly {
        let curr_s = side(curr);
        // Exact in/out decision via orient2d (kernel K7); the f64 side values
        // only parameterize the crossing point (clamped to the segment).
        let prev_in = orient2d_sign(a, b, prev) >= 0;
        let curr_in = orient2d_sign(a, b, curr) >= 0;
        if curr_in {
            if !prev_in {
                let denom = prev_s - curr_s;
                if denom.abs() > 1e-18 {
                    let t = (prev_s / denom).clamp(0.0, 1.0);
                    out.push((
                        prev.0 + (curr.0 - prev.0) * t,
                        prev.1 + (curr.1 - prev.1) * t,
                    ));
                }
            }
            out.push(curr);
        } else if prev_in {
            let denom = prev_s - curr_s;
            if denom.abs() > 1e-18 {
                let t = (prev_s / denom).clamp(0.0, 1.0);
                out.push((
                    prev.0 + (curr.0 - prev.0) * t,
                    prev.1 + (curr.1 - prev.1) * t,
                ));
            }
        }
        prev = curr;
        prev_s = curr_s;
    }
    out
}

pub(crate) fn coplanar_tris_overlap_area(a: &[Vec3; 3], b: &[Vec3; 3], n: Vec3) -> f64 {
    let drop_axis = if n.x.abs() >= n.y.abs() && n.x.abs() >= n.z.abs() {
        0
    } else if n.y.abs() >= n.z.abs() {
        1
    } else {
        2
    };
    let proj = |p: Vec3| -> (f64, f64) {
        match drop_axis {
            0 => (p.y, p.z),
            1 => (p.z, p.x),
            _ => (p.x, p.y),
        }
    };
    let mut pa = [proj(a[0]), proj(a[1]), proj(a[2])];
    let mut pb = [proj(b[0]), proj(b[1]), proj(b[2])];
    if orient2d_sign(pa[0], pa[1], pa[2]) < 0 {
        pa.swap(1, 2);
    }
    if orient2d_sign(pb[0], pb[1], pb[2]) < 0 {
        pb.swap(1, 2);
    }
    let mut poly: SmallVec<[(f64, f64); 8]> = SmallVec::from_slice(&pa);
    for i in 0..3 {
        poly = clip_poly_2d_halfplane(&poly, pb[i], pb[(i + 1) % 3]);
        if poly.len() < 3 {
            return 0.0;
        }
    }
    let mut area2 = 0.0;
    for i in 0..poly.len() {
        let p0 = poly[i];
        let p1 = poly[(i + 1) % poly.len()];
        area2 += p0.0 * p1.1 - p1.0 * p0.1;
    }
    0.5 * area2.abs()
}

pub(crate) fn tri_plane_overlap_interval(
    tri: &[Vec3; 3],
    dists: [f64; 3],
    line_dir: Vec3,
    eps: f64,
) -> Option<(f64, f64)> {
    let mut tmin = f64::INFINITY;
    let mut tmax = f64::NEG_INFINITY;
    let mut count = 0usize;
    for k in 0..3 {
        if dists[k].abs() <= eps {
            let t = tri[k].dot(line_dir);
            tmin = tmin.min(t);
            tmax = tmax.max(t);
            count += 1;
        }
        let kn = (k + 1) % 3;
        if (dists[k] > eps && dists[kn] < -eps) || (dists[k] < -eps && dists[kn] > eps) {
            let frac = dists[k] / (dists[k] - dists[kn]);
            let p = tri[k] + (tri[kn] - tri[k]) * frac;
            let t = p.dot(line_dir);
            tmin = tmin.min(t);
            tmax = tmax.max(t);
            count += 1;
        }
    }
    if count > 0 {
        Some((tmin, tmax))
    } else {
        None
    }
}

pub(crate) fn tris_overlap_3d(a: &Tri, b: &Tri, scale: f64) -> bool {
    let s = scale.max(1e-9);
    let plane_eps = 1e-7 * s;
    let da = [
        b.normal.dot(a.v[0]) - b.w,
        b.normal.dot(a.v[1]) - b.w,
        b.normal.dot(a.v[2]) - b.w,
    ];
    if (da[0] > plane_eps && da[1] > plane_eps && da[2] > plane_eps)
        || (da[0] < -plane_eps && da[1] < -plane_eps && da[2] < -plane_eps)
    {
        return false;
    }
    let db = [
        a.normal.dot(b.v[0]) - a.w,
        a.normal.dot(b.v[1]) - a.w,
        a.normal.dot(b.v[2]) - a.w,
    ];
    if (db[0] > plane_eps && db[1] > plane_eps && db[2] > plane_eps)
        || (db[0] < -plane_eps && db[1] < -plane_eps && db[2] < -plane_eps)
    {
        return false;
    }
    let line_dir = a.normal.cross(b.normal);
    if line_dir.len_sq() < 1e-6 {
        // Parallel or nearly parallel planes: only count as overlapping if genuinely coplanar
        // and their 2D projections share positive area.
        if da.iter().any(|d| d.abs() > plane_eps) || db.iter().any(|d| d.abs() > plane_eps) {
            return false;
        }
        let area = coplanar_tris_overlap_area(&a.v, &b.v, a.normal);
        let area_eps = 1e-10 * s * s;
        return area > area_eps;
    }
    // Non-parallel planes: a triangle strictly on one side of the other's plane cannot intersect it.
    // Exact signs (kernel K7) evaluated incrementally to short-circuit as soon as a side separates.
    let sa0 = orient3d_sign(b.v[0], b.v[1], b.v[2], a.v[0]);
    if sa0 != 0 {
        let sa1 = orient3d_sign(b.v[0], b.v[1], b.v[2], a.v[1]);
        if sa1 == sa0 && orient3d_sign(b.v[0], b.v[1], b.v[2], a.v[2]) == sa0 {
            return false;
        }
    }
    let sb0 = orient3d_sign(a.v[0], a.v[1], a.v[2], b.v[0]);
    if sb0 != 0 {
        let sb1 = orient3d_sign(a.v[0], a.v[1], a.v[2], b.v[1]);
        if sb1 == sb0 && orient3d_sign(a.v[0], a.v[1], a.v[2], b.v[2]) == sb0 {
            return false;
        }
    }
    let d = line_dir.normalized();
    let exact_eps = 1e-12 * s;
    let Some((ta0, ta1)) = tri_plane_overlap_interval(&a.v, da, d, exact_eps) else {
        return false;
    };
    let Some((tb0, tb1)) = tri_plane_overlap_interval(&b.v, db, d, exact_eps) else {
        return false;
    };
    ta0.max(tb0) < ta1.min(tb1) - plane_eps
}
