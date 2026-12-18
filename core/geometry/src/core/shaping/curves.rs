//! Curves & 2D Sketch Extrusion with Holes:
//! - Bezier & clamped uniform B-Spline / NURBS 3D curve evaluators (Cox-de Boor)
//! - 2D polygon extrusion with arbitrary inner holes (mutual-visibility bridge + ear-clipping)
//! - Variable-scale & twist 3D rail sweep (`make_sweep_advanced`)

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::{smallvec, SmallVec};

/// Single cubic Bezier control point matching Blender `BezTriple` (`C15`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BezTriple {
    pub handle_left: Vec3,
    pub co: Vec3,
    pub handle_right: Vec3,
}

/// Evaluate a multi-segment cubic Bezier spline from Blender `BezTriple`s (`C15`).
pub fn eval_bezier_poly_curve(
    triples: &[BezTriple],
    cyclic: bool,
    resolution_per_span: usize,
) -> Result<Vec<Vec3>, String> {
    if triples.len() < 2 {
        return Err("[CHECK] bezier poly curve requires at least 2 control points".into());
    }
    if resolution_per_span == 0 || resolution_per_span > 256 {
        return Err(format!(
            "[CHECK] bezier resolution_per_span {resolution_per_span} must be within 1..=256"
        ));
    }
    for bt in triples {
        if !bt.co.is_finite() || !bt.handle_left.is_finite() || !bt.handle_right.is_finite() {
            return Err("[CHECK] bezier control points and handles must be finite".into());
        }
    }
    let spans = if cyclic { triples.len() } else { triples.len() - 1 };
    let mut out = Vec::with_capacity(spans * resolution_per_span + 1);
    for s in 0..spans {
        let a = &triples[s];
        let b = &triples[(s + 1) % triples.len()];
        let p0 = a.co;
        let p1 = a.handle_right;
        let p2 = b.handle_left;
        let p3 = b.co;
        let steps = if s + 1 == spans {
            resolution_per_span
        } else {
            resolution_per_span - 1
        };
        for i in 0..=steps {
            let t = i as f64 / resolution_per_span as f64;
            let mt = 1.0 - t;
            let mt2 = mt * mt;
            let t2 = t * t;
            out.push(
                p0 * (mt2 * mt)
                    + p1 * (3.0 * mt2 * t)
                    + p2 * (3.0 * mt * t2)
                    + p3 * (t2 * t),
            );
        }
    }
    Ok(out)
}

/// Knot vector family for NURBS evaluation (`C12`/`C14`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NurbsKnotMode {
    #[default]
    ClampedUniform,
    Uniform,
    Bezier,
    Custom,
}

/// Full NURBS curve options supporting cyclic periodic splines, arbitrary knot modes,
/// and per-span resolution (`C12–C14`).
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsCurveOptions {
    pub degree: usize,
    pub resolution_per_span: usize,
    pub cyclic: bool,
    pub knot_mode: NurbsKnotMode,
    pub custom_knots: Vec<f64>,
}

impl Default for NurbsCurveOptions {
    fn default() -> Self {
        Self {
            degree: 3,
            resolution_per_span: 12,
            cyclic: false,
            knot_mode: NurbsKnotMode::ClampedUniform,
            custom_knots: Vec::new(),
        }
    }
}

fn nurbs_build_knots(
    n: usize,
    p: usize,
    mode: NurbsKnotMode,
    cyclic: bool,
    custom: &[f64],
) -> Result<Vec<f64>, String> {
    let m = n + p + 1;
    if cyclic {
        if mode == NurbsKnotMode::Custom
            && custom.len() == m
            && custom.iter().all(|v| v.is_finite())
            && custom.windows(2).all(|w| w[0] <= w[1])
            && custom[n] > custom[p]
        {
            return Ok(custom.to_vec());
        }
        // Uniform periodic spacing so cyclic wrap evaluates cleanly over [knots[p], knots[n]].
        return Ok((0..m).map(|i| i as f64).collect());
    }
    match mode {
        NurbsKnotMode::ClampedUniform => {
            let mut knots = vec![0.0f64; m];
            let internal = (n - p).max(1);
            for (i, knot) in knots.iter_mut().enumerate() {
                if i <= p {
                    *knot = 0.0;
                } else if i >= n {
                    *knot = 1.0;
                } else {
                    *knot = ((i - p) as f64) / (internal as f64);
                }
            }
            Ok(knots)
        }
        NurbsKnotMode::Uniform => Ok((0..m).map(|i| i as f64 / (m - 1).max(1) as f64).collect()),
        NurbsKnotMode::Bezier => {
            // Endpoint-clamped piecewise Bezier knots (multiplicity p at interior segment joins).
            let mut knots = Vec::with_capacity(m);
            for _ in 0..=p {
                knots.push(0.0);
            }
            let interior = n.saturating_sub(p + 1);
            let num_segs = ((interior + p - 1) / p.max(1)).max(1);
            let mut seg = 1usize;
            let mut rep = 0usize;
            for _ in 0..interior {
                knots.push(seg as f64 / (num_segs + 1) as f64);
                rep += 1;
                if rep >= p {
                    rep = 0;
                    seg += 1;
                }
            }
            for _ in 0..=p {
                knots.push(1.0);
            }
            while knots.len() < m {
                knots.push(1.0);
            }
            Ok(knots)
        }
        NurbsKnotMode::Custom => {
            if custom.len() != m {
                return Err(format!(
                    "[CHECK] nurbs custom knots length {} != required n + degree + 1 ({m})",
                    custom.len()
                ));
            }
            if custom.iter().any(|k| !k.is_finite()) {
                return Err("[CHECK] nurbs custom knots must be finite".into());
            }
            for w in custom.windows(2) {
                if w[1] < w[0] {
                    return Err("[CHECK] nurbs custom knots must be non-decreasing".into());
                }
            }
            if (custom[n] - custom[p]).abs() <= 1e-15 {
                return Err("[CHECK] nurbs custom knots domain [u_p, u_n] is degenerate".into());
            }
            Ok(custom.to_vec())
        }
    }
}

pub(crate) fn nurbs_basis_with_knots(n: usize, p: usize, knots: &[f64], u: f64) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    let u_lo = knots[p];
    let u_hi = knots[n];
    let u = u.clamp(u_lo, u_hi);
    if (u - u_hi).abs() <= 1e-14 && (u_hi - knots[n - 1]).abs() > 1e-14 {
        let mut b = vec![0.0f64; n];
        b[n - 1] = 1.0;
        return b;
    }
    let mut basis = vec![0.0f64; n];
    for i in 0..n {
        if u >= knots[i] && (u < knots[i + 1] || ((u - u_hi).abs() <= 1e-14 && knots[i + 1] == u_hi))
        {
            basis[i] = 1.0;
        }
    }
    for d in 1..=p {
        let mut next = vec![0.0f64; n];
        for i in 0..n {
            let d1 = knots[i + d] - knots[i];
            let t1 = if d1.abs() > 1e-14 {
                ((u - knots[i]) / d1) * basis[i]
            } else {
                0.0
            };
            let t2 = if i + 1 < n {
                let d2 = knots[i + d + 1] - knots[i + 1];
                if d2.abs() > 1e-14 {
                    ((knots[i + d + 1] - u) / d2) * basis[i + 1]
                } else {
                    0.0
                }
            } else {
                0.0
            };
            next[i] = t1 + t2;
        }
        basis = next;
    }
    basis
}

pub(crate) fn eval_nurbs_with_knots_core(
    ctrl: &[Vec3],
    weights: &[f64],
    p: usize,
    knots: &[f64],
    total_segments: usize,
    include_endpoint: bool,
) -> Vec<Vec3> {
    let n = ctrl.len();
    let u_lo = knots[p];
    let u_hi = knots[n];
    let count = if include_endpoint {
        total_segments + 1
    } else {
        total_segments
    };
    let mut out = Vec::with_capacity(count);
    for s in 0..count {
        let frac = (s as f64) / (total_segments.max(1) as f64);
        let u = if include_endpoint && s == total_segments {
            u_hi - 1e-12 * (u_hi - u_lo).max(1.0)
        } else {
            u_lo + (u_hi - u_lo) * frac
        };
        let basis = nurbs_basis_with_knots(n, p, knots, u);
        let mut num = Vec3::ZERO;
        let mut den = 0.0f64;
        for i in 0..n {
            let bw = basis[i] * weights[i];
            num += ctrl[i] * bw;
            den += bw;
        }
        out.push(if den.abs() > 1e-14 {
            num / den
        } else {
            ctrl[n - 1]
        });
    }
    out
}

/// Evaluate a Bezier curve (De Casteljau) across `segs` segments.
pub fn eval_bezier_3d(ctrl: &[Vec3], segs: usize) -> Result<Vec<Vec3>, String> {
    if ctrl.len() < 2 {
        return Err("bezier requires at least 2 control points".into());
    }
    if ctrl.len() > 64 {
        return Err("bezier exceeds 64 control points".into());
    }
    let segs = segs.clamp(4, 128);
    let mut out = Vec::with_capacity(segs + 1);
    let mut work = Vec::with_capacity(ctrl.len());
    for i in 0..=segs {
        let t = (i as f64) / (segs as f64);
        work.clear();
        work.extend_from_slice(ctrl);
        let mut n = work.len();
        while n > 1 {
            for j in 0..(n - 1) {
                work[j] = work[j] * (1.0 - t) + work[j + 1] * t;
            }
            n -= 1;
        }
        out.push(work[0]);
    }
    Ok(out)
}

fn eval_nurbs_core(ctrl: &[Vec3], weights: &[f64], p: usize, total_segments: usize) -> Vec<Vec3> {
    let knots = nurbs_build_knots(ctrl.len(), p, NurbsKnotMode::ClampedUniform, false, &[])
        .expect("clamped uniform knots always valid");
    let mut out = eval_nurbs_with_knots_core(ctrl, weights, p, &knots, total_segments, true);
    if let Some(last) = out.last_mut() {
        *last = ctrl[ctrl.len() - 1];
    }
    out
}

/// Evaluate a clamped uniform B-Spline / NURBS curve (Cox-de Boor) of `degree` (1..=5).
/// Weights must be finite and positive; legacy segments clamp remains on [`eval_nurbs_3d`],
/// whereas [`eval_nurbs_3d_opts`] supports cyclic periodic curves, custom/uniform/Bezier
/// knots, and arbitrary positive per-span resolution (`C12–C14`).
pub fn eval_nurbs_3d(ctrl: &[Vec3], weights: Option<&[f64]>, degree: usize, segs: usize) -> Result<Vec<Vec3>, String> {
    let n = ctrl.len();
    if n < 2 {
        return Err("nurbs requires at least 2 control points".into());
    }
    if n > 128 {
        return Err("nurbs exceeds 128 control points".into());
    }
    if ctrl.iter().any(|c| !c.is_finite()) {
        return Err("[CHECK] nurbs control points must be finite".into());
    }
    let p = degree.clamp(1, (n - 1).min(5));
    let segs = segs.clamp(4, 128);
    let resolved: Vec<f64> = match weights {
        None => vec![1.0; n],
        Some(ws) => {
            if ws.len() != n {
                return Err(format!(
                    "[CHECK] nurbs weights length {} does not match control point count {n}",
                    ws.len()
                ));
            }
            if ws.iter().any(|w| !w.is_finite() || *w <= 0.0) {
                return Err("[CHECK] nurbs weights must be finite and > 0".into());
            }
            ws.to_vec()
        }
    };
    Ok(eval_nurbs_core(ctrl, &resolved, p, segs))
}

/// Full Blender-parity NURBS evaluator supporting cyclic periodic curves, uniform /
/// clamped-uniform / Bezier / custom knot vectors, validated finite positive weights,
/// and per-span resolution (`C12–C14`).
pub fn eval_nurbs_3d_opts(
    ctrl: &[Vec3],
    weights: Option<&[f64]>,
    opts: &NurbsCurveOptions,
) -> Result<Vec<Vec3>, String> {
    let n = ctrl.len();
    if n < 2 {
        return Err("[CHECK] nurbs requires at least 2 control points".into());
    }
    if n > 512 {
        return Err("[CHECK] nurbs exceeds 512 control points".into());
    }
    if ctrl.iter().any(|c| !c.is_finite()) {
        return Err("[CHECK] nurbs control points must be finite".into());
    }
    if opts.degree == 0 || opts.degree >= n {
        return Err(format!(
            "[CHECK] nurbs degree {} must be within 1..{n}",
            opts.degree
        ));
    }
    if opts.resolution_per_span == 0 || opts.resolution_per_span > 256 {
        return Err(format!(
            "[CHECK] nurbs resolution_per_span {} must be within 1..=256",
            opts.resolution_per_span
        ));
    }
    let base_w: Vec<f64> = match weights {
        None => vec![1.0; n],
        Some(ws) => {
            if ws.len() != n {
                return Err(format!(
                    "[CHECK] nurbs weights length {} does not match control point count {n}",
                    ws.len()
                ));
            }
            if ws.iter().any(|w| !w.is_finite() || *w <= 0.0) {
                return Err("[CHECK] nurbs weights must be finite and > 0".into());
            }
            ws.to_vec()
        }
    };
    let (eff_ctrl, eff_w): (Vec<Vec3>, Vec<f64>) = if opts.cyclic {
        let mut c = ctrl.to_vec();
        let mut w = base_w;
        for i in 0..opts.degree {
            c.push(ctrl[i % n]);
            w.push(w[i % n]);
        }
        (c, w)
    } else {
        (ctrl.to_vec(), base_w)
    };
    let eff_n = eff_ctrl.len();
    let knots = nurbs_build_knots(
        eff_n,
        opts.degree,
        opts.knot_mode,
        opts.cyclic,
        &opts.custom_knots,
    )?;
    let spans = if opts.cyclic { n } else { n - opts.degree };
    let total_segments = spans * opts.resolution_per_span;
    if opts.cyclic {
        Ok(eval_nurbs_with_knots_core(
            &eff_ctrl,
            &eff_w,
            opts.degree,
            &knots,
            total_segments,
            false,
        ))
    } else {
        let mut out = eval_nurbs_with_knots_core(
            &eff_ctrl,
            &eff_w,
            opts.degree,
            &knots,
            total_segments,
            true,
        );
        if opts.knot_mode == NurbsKnotMode::ClampedUniform {
            if let Some(last) = out.last_mut() {
                *last = eff_ctrl[eff_n - 1];
            }
        }
        Ok(out)
    }
}

/// Per-span-resolution NURBS evaluation with validated degree and
/// weights (audit C12 residual): `resolution_per_span` samples per
/// knot span (Blender curve resolution semantics), degree is taken
/// verbatim (1..n-1, no silent cap at 5), and weights must be
/// finite and positive with length matching the control points.
pub fn eval_nurbs_3d_ex(
    ctrl: &[Vec3],
    weights: Option<&[f64]>,
    degree: usize,
    resolution_per_span: usize,
) -> Result<Vec<Vec3>, String> {
    eval_nurbs_3d_opts(
        ctrl,
        weights,
        &NurbsCurveOptions {
            degree,
            resolution_per_span,
            ..NurbsCurveOptions::default()
        },
    )
}

pub(crate) fn poly_area_2d(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    0.5 * a
}

fn cross2d(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn pt_in_tri_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let c1 = cross2d(a, b, p);
    let c2 = cross2d(b, c, p);
    let c3 = cross2d(c, a, p);
    c1 >= -1e-11 && c2 >= -1e-11 && c3 >= -1e-11
}

pub(crate) fn segs_properly_intersect(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let d1 = cross2d(a, b, c);
    let d2 = cross2d(a, b, d);
    let d3 = cross2d(c, d, a);
    let d4 = cross2d(c, d, b);
    ((d1 > 1e-11 && d2 < -1e-11) || (d1 < -1e-11 && d2 > 1e-11))
        && ((d3 > 1e-11 && d4 < -1e-11) || (d3 < -1e-11 && d4 > 1e-11))
}

fn ear_clip_2d(poly: &[(f64, f64)], indices: &[usize]) -> Vec<[usize; 3]> {
    let mut rem: Vec<usize> = (0..poly.len()).collect();
    let mut tris = Vec::with_capacity(poly.len().saturating_sub(2));
    let mut guard = poly.len() * poly.len() + 16;
    while rem.len() > 3 && guard > 0 {
        guard -= 1;
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let ip = rem[(i + m - 1) % m];
            let ic = rem[i];
            let inx = rem[(i + 1) % m];
            let a = poly[ip];
            let b = poly[ic];
            let c = poly[inx];
            if cross2d(a, b, c) <= 1e-11 {
                continue;
            }
            let mut has_inside = false;
            for &k in &rem {
                if k == ip || k == ic || k == inx { continue; }
                let pk = poly[k];
                // Ignore bridge duplicate coordinates
                if (pk.0 - a.0).abs() < 1e-10 && (pk.1 - a.1).abs() < 1e-10 { continue; }
                if (pk.0 - b.0).abs() < 1e-10 && (pk.1 - b.1).abs() < 1e-10 { continue; }
                if (pk.0 - c.0).abs() < 1e-10 && (pk.1 - c.1).abs() < 1e-10 { continue; }
                if pt_in_tri_2d(pk, a, b, c) {
                    has_inside = true;
                    break;
                }
            }
            if !has_inside {
                if indices[ip] != indices[ic] && indices[ic] != indices[inx] && indices[inx] != indices[ip] {
                    tris.push([indices[ip], indices[ic], indices[inx]]);
                }
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Degenerate/collinear fallback: clip best positive-area corner
            let mut best_i = 0usize;
            let mut best_a = -1e30;
            for i in 0..m {
                let a = cross2d(poly[rem[(i + m - 1) % m]], poly[rem[i]], poly[rem[(i + 1) % m]]);
                if a > best_a {
                    best_a = a;
                    best_i = i;
                }
            }
            let ip = rem[(best_i + m - 1) % m];
            let ic = rem[best_i];
            let inx = rem[(best_i + 1) % m];
            if indices[ip] != indices[ic] && indices[ic] != indices[inx] && indices[inx] != indices[ip] {
                tris.push([indices[ip], indices[ic], indices[inx]]);
            }
            rem.remove(best_i);
        }
    }
    if rem.len() == 3 {
        let (a, b, c) = (indices[rem[0]], indices[rem[1]], indices[rem[2]]);
        if a != b && b != c && c != a {
            tris.push([a, b, c]);
        }
    }
    tris
}

/// Ray-casting point-in-polygon test in 2D (even-odd rule).
pub(crate) fn pt_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let cond = (yi > p.1) != (yj > p.1);
        if cond {
            let x_int = (xj - xi) * (p.1 - yi) / (yj - yi) + xi;
            if p.0 < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub(crate) type HoleLoop2d = (Vec<(f64, f64)>, Vec<usize>);

/// Whether `p` lies on the open segment `a`-`b` (not at its ends), within a scale-relative tolerance.
fn pt_on_open_seg_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-24 {
        return false;
    }
    let len = len2.sqrt();
    let tol = 1e-9 * len.max(1.0);
    if cross2d(a, b, p).abs() / len > tol {
        return false;
    }
    let t = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2;
    let end_eps = tol / len;
    t > end_eps && t < 1.0 - end_eps
}

/// Whether the direction from loop vertex `a` (between `prev` and `next`) toward `b` points into
/// the region on the loop's left (the material side of a CCW outer loop or a CW hole loop).
fn locally_inside_2d(prev: (f64, f64), a: (f64, f64), next: (f64, f64), b: (f64, f64)) -> bool {
    if cross2d(prev, a, next) > 0.0 {
        cross2d(a, next, b) > 0.0 && cross2d(prev, a, b) > 0.0
    } else {
        cross2d(a, next, b) > 0.0 || cross2d(prev, a, b) > 0.0
    }
}

/// Index of the vertex of `stitched` to bridge hole vertex `h_pts[h_start]` to.
///
/// Prefers the closest vertex (penalising ones to the left) whose bridge provably stays inside the
/// region: it crosses no edge, passes through no vertex of the stitched loop, this hole or any hole
/// still to be stitched, and its midpoint lies inside `outer` and outside every hole (#184: a bridge
/// that ran through its own hole produced overlapping triangles). If no such bridge exists (degenerate
/// input) it falls back to plain edge-crossing visibility, as before.
fn choose_hole_bridge(
    stitched: &[(f64, f64)],
    h_pts: &[(f64, f64)],
    h_start: usize,
    pending: &[&[(f64, f64)]],
    outer: &[(f64, f64)],
    all_holes: &[&[(f64, f64)]],
) -> usize {
    let hp = h_pts[h_start];
    let sn = stitched.len();
    let hn = h_pts.len();
    let same = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-10 && (a.1 - b.1).abs() < 1e-10;
    for strict in [true, false] {
        let mut best: Option<(usize, f64)> = None;
        for oi in 0..sn {
            let op = stitched[oi];
            let dx = op.0 - hp.0;
            let dy = op.1 - hp.1;
            let mut blocked = (0..sn).any(|ei| {
                let en = (ei + 1) % sn;
                ei != oi && en != oi && segs_properly_intersect(hp, op, stitched[ei], stitched[en])
            }) || (0..hn).any(|ei| {
                let en = (ei + 1) % hn;
                ei != h_start && en != h_start && segs_properly_intersect(hp, op, h_pts[ei], h_pts[en])
            });
            if !blocked && strict {
                // Enter each end through its material-side wedge: a vertex already used by an
                // earlier bridge appears twice, and only one copy faces this hole.
                let (sp, sn_) = (stitched[(oi + sn - 1) % sn], stitched[(oi + 1) % sn]);
                let (hp_prev, hp_next) = (h_pts[(h_start + hn - 1) % hn], h_pts[(h_start + 1) % hn]);
                if !locally_inside_2d(sp, op, sn_, hp) || !locally_inside_2d(hp_prev, hp, hp_next, op) {
                    blocked = true;
                }
            }
            if !blocked && strict {
                let loops = [stitched, h_pts].into_iter().chain(pending.iter().copied());
                for lp in loops {
                    let n = lp.len();
                    for i in 0..n {
                        let (e0, e1) = (lp[i], lp[(i + 1) % n]);
                        if segs_properly_intersect(hp, op, e0, e1)
                            || (!same(e0, hp) && !same(e0, op) && pt_on_open_seg_2d(e0, hp, op))
                        {
                            blocked = true;
                            break;
                        }
                    }
                    if blocked {
                        break;
                    }
                }
                let mid = ((hp.0 + op.0) * 0.5, (hp.1 + op.1) * 0.5);
                if !blocked && (!pt_in_poly_2d(mid, outer) || all_holes.iter().any(|h| pt_in_poly_2d(mid, h))) {
                    blocked = true;
                }
            }
            if !blocked {
                let penalty = if dx < -1e-9 { 10.0 } else { 1.0 };
                let score = (dx * dx + dy * dy) * penalty;
                if best.is_none_or(|(_, b)| score < b) {
                    best = Some((oi, score));
                }
            }
        }
        if let Some((oi, _)) = best {
            return oi;
        }
    }
    0
}

/// Triangulate a CCW 2D outer polygon with zero or more CW inner holes, returning
/// triangle index triples using the caller's mesh vertex indices.
pub(crate) fn triangulate_polygon_with_holes_2d(
    outer_pts: &[(f64, f64)],
    outer_idx: &[usize],
    holes: &[HoleLoop2d],
) -> Vec<[usize; 3]> {
    if outer_pts.len() < 3 || outer_pts.len() != outer_idx.len() {
        return Vec::new();
    }
    let mut stitched_pts: Vec<(f64, f64)> = outer_pts.to_vec();
    let mut stitched_idx: Vec<usize> = outer_idx.to_vec();

    // Sort holes descending by rightmost X so earlier bridges never obstruct later holes.
    let mut hole_order: Vec<(usize, usize, f64)> = holes
        .iter()
        .enumerate()
        .filter(|(_, (pts, idx))| pts.len() >= 3 && pts.len() == idx.len())
        .filter_map(|(hi, (pts, _))| {
            let (best_j, p) = pts
                .iter()
                .enumerate()
                .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            Some((hi, best_j, p.0))
        })
        .collect();
    hole_order.sort_by(|a, b| b.2.total_cmp(&a.2));

    let all_holes: Vec<&[(f64, f64)]> = holes.iter().map(|(p, _)| p.as_slice()).collect();
    let mut pending: Vec<usize> = hole_order.iter().map(|h| h.0).collect();
    for (hi, h_start, _) in hole_order {
        pending.retain(|&p| p != hi);
        let (h_pts, h_idx) = &holes[hi];
        let pend: Vec<&[(f64, f64)]> = pending.iter().map(|&p| holes[p].0.as_slice()).collect();
        let best_oi = choose_hole_bridge(&stitched_pts, h_pts, h_start, &pend, outer_pts, &all_holes);
        let sn = stitched_pts.len();
        let hn = h_pts.len();
        let mut new_pts = Vec::with_capacity(sn + hn + 2);
        let mut new_idx = Vec::with_capacity(sn + hn + 2);
        for i in 0..=best_oi {
            new_pts.push(stitched_pts[i]);
            new_idx.push(stitched_idx[i]);
        }
        for k in 0..=hn {
            let idx = (h_start + k) % hn;
            new_pts.push(h_pts[idx]);
            new_idx.push(h_idx[idx]);
        }
        for i in best_oi..sn {
            new_pts.push(stitched_pts[i]);
            new_idx.push(stitched_idx[i]);
        }
        stitched_pts = new_pts;
        stitched_idx = new_idx;
    }

    ear_clip_2d(&stitched_pts, &stitched_idx)
}

/// Extrude a 2D polygon with arbitrary inner holes along Z in `[z0, z1]` into a 100% watertight solid!
/// Uses mutual-visibility hole bridging (sorted by rightmost hole vertex) + ear-clipping triangulation.
pub fn make_extrude_2d_with_holes(
    outer_in: &[(f64, f64)],
    holes_in: &[Vec<(f64, f64)>],
    z0: f64,
    z1: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if outer_in.len() < 3 {
        return Err("extrude2d requires at least 3 outer polygon points".into());
    }
    if holes_in.len() > 32 {
        return Err("extrude2d exceeds maximum of 32 holes".into());
    }
    let (z_lo, z_hi) = if z0 <= z1 { (z0, z1) } else { (z1, z0) };
    if (z_hi - z_lo).abs() < 1e-6 {
        return Err("extrude2d height must be non-zero".into());
    }

    let mut outer = outer_in.to_vec();
    if poly_area_2d(&outer) < 0.0 {
        outer.reverse(); // CCW
    }

    let mut holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes_in.len());
    for h in holes_in {
        if h.len() < 3 {
            return Err("each hole polygon must have >= 3 points".into());
        }
        let mut hv = h.clone();
        if poly_area_2d(&hv) > 0.0 {
            hv.reverse(); // CW for inner holes
        }
        holes.push(hv);
    }

    // Add all bottom and top vertices directly to PolyMesh
    let mut m = PolyMesh::new();
    let mut bot_loops: Vec<Vec<usize>> = Vec::with_capacity(1 + holes.len());
    let mut top_loops: Vec<Vec<usize>> = Vec::with_capacity(1 + holes.len());

    let mut add_loop = |pts: &[(f64, f64)]| -> (Vec<usize>, Vec<usize>) {
        let mut bl = Vec::with_capacity(pts.len());
        let mut tl = Vec::with_capacity(pts.len());
        for &(x, y) in pts {
            bl.push(m.add_vert(Vec3::new(x, y, z_lo)));
            tl.push(m.add_vert(Vec3::new(x, y, z_hi)));
        }
        (bl, tl)
    };
    let (ob, ot) = add_loop(&outer);
    bot_loops.push(ob);
    top_loops.push(ot);
    for h in &holes {
        let (hb, ht) = add_loop(h);
        bot_loops.push(hb);
        top_loops.push(ht);
    }

    // Build side walls: outer (CCW -> outward) and inner holes (CW -> inward toward hole cavity!)
    for (li, (bl, tl)) in bot_loops.iter().zip(top_loops.iter()).enumerate() {
        let k = bl.len();
        let tag = if li == 0 { "side" } else { "hole" };
        for i in 0..k {
            let ni = (i + 1) % k;
            m.add_face(smallvec![bl[i], bl[ni], tl[ni], tl[i]], op_id, Some(tag));
        }
    }

    // Bridge all holes into the outer polygon (sorted descending by max-X vertex of each hole)
    let mut hole_order: Vec<(usize, usize, f64)> = holes
        .iter()
        .enumerate()
        .filter_map(|(hi, h)| {
            let (best_j, p) = h
                .iter()
                .enumerate()
                .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            Some((hi, best_j, p.0))
        })
        .collect();
    hole_order.sort_by(|a, b| b.2.total_cmp(&a.2));

    let mut stitched_pts: Vec<(f64, f64)> = outer.clone();
    let mut stitched_top: Vec<usize> = top_loops[0].clone();
    let mut stitched_bot: Vec<usize> = bot_loops[0].clone();

    let all_holes: Vec<&[(f64, f64)]> = holes.iter().map(Vec::as_slice).collect();
    let mut pending: Vec<usize> = hole_order.iter().map(|h| h.0).collect();
    for (hi, h_start, _) in hole_order {
        pending.retain(|&p| p != hi);
        let h_pts = &holes[hi];
        let h_top = &top_loops[hi + 1];
        let h_bot = &bot_loops[hi + 1];
        let pend: Vec<&[(f64, f64)]> = pending.iter().map(|&p| holes[p].as_slice()).collect();
        let best_oi = choose_hole_bridge(&stitched_pts, h_pts, h_start, &pend, &outer, &all_holes);
        let sn = stitched_pts.len();

        // Splice hole loop (starting at h_start) into stitched polygon at best_oi
        let hn = h_pts.len();
        let mut new_pts = Vec::with_capacity(sn + hn + 2);
        let mut new_top = Vec::with_capacity(sn + hn + 2);
        let mut new_bot = Vec::with_capacity(sn + hn + 2);

        for i in 0..=best_oi {
            new_pts.push(stitched_pts[i]);
            new_top.push(stitched_top[i]);
            new_bot.push(stitched_bot[i]);
        }
        for k in 0..=hn {
            let idx = (h_start + k) % hn;
            new_pts.push(h_pts[idx]);
            new_top.push(h_top[idx]);
            new_bot.push(h_bot[idx]);
        }
        for i in best_oi..sn {
            new_pts.push(stitched_pts[i]);
            new_top.push(stitched_top[i]);
            new_bot.push(stitched_bot[i]);
        }
        stitched_pts = new_pts;
        stitched_top = new_top;
        stitched_bot = new_bot;
    }

    // Triangulate top cap (CCW -> +Z) and bottom cap (CW -> -Z)
    let top_tris = ear_clip_2d(&stitched_pts, &stitched_top);
    let bot_tris = ear_clip_2d(&stitched_pts, &stitched_bot);
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_hi), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_lo), -Vec3::Z));
    let side_count = m.faces.len();
    for [a, b, c] in top_tris {
        let fi = m.add_face(smallvec![a, b, c], op_id, Some("top"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_top, true));
    }
    for [a, b, c] in bot_tris {
        let fi = m.add_face(smallvec![a, c, b], op_id, Some("bottom"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_bot, true));
    }
    m.ensure_outward_winding();
    for fi in 0..side_count {
        let n = m.face_normal(fi);
        if n.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, n));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok(m)
}

pub(crate) fn arc_length_params(path: &[Vec3], closed: bool) -> Vec<f64> {
    let n = path.len();
    if n == 0 {
        return Vec::new();
    }
    let mut cum = vec![0.0f64; n];
    for i in 1..n {
        cum[i] = cum[i - 1] + (path[i] - path[i - 1]).len();
    }
    let mut total = *cum.last().unwrap_or(&0.0);
    if closed && n >= 2 {
        total += (path[0] - path[n - 1]).len();
    }
    if total > 1e-12 {
        cum.into_iter().map(|s| s / total).collect()
    } else {
        (0..n).map(|i| i as f64 / (n - 1).max(1) as f64).collect()
    }
}

/// Advanced 3D rail sweep supporting arc-length linear taper (`scale_end`) and progressive twist (`twist_deg`, `C18`).
pub fn make_sweep_advanced(
    profile_2d: &[(f64, f64)],
    path: &[Vec3],
    scale_end: f64,
    twist_deg: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("sweep requires >= 3 profile points".into());
    }
    if path.len() < 2 {
        return Err("sweep requires >= 2 path points".into());
    }
    if path.len() > 256 {
        return Err("sweep path exceeds 256 points".into());
    }
    if !scale_end.is_finite() || scale_end <= 0.0 || !twist_deg.is_finite() {
        return Err(format!(
            "[CHECK] sweep: scale_end ({scale_end}) must be finite and > 0, twist_deg ({twist_deg}) finite"
        ));
    }
    let mut prof = profile_2d.to_vec();
    if poly_area_2d(&prof) < 0.0 {
        prof.reverse();
    }
    let n = path.len();
    let u_params = arc_length_params(path, closed);
    let mut m = PolyMesh::new();
    let twist_rad = twist_deg.to_radians();
    let rings = crate::primitives::add_sweep_rings(&mut m, path, closed, Vec3::Z, "sweep", &|i| {
        let u = u_params[i];
        let sc = 1.0 + (scale_end - 1.0) * u;
        let (st, ct) = (twist_rad * u).sin_cos();
        prof.iter().map(|&(px, py)| ((px * ct - py * st) * sc, (px * st + py * ct) * sc)).collect()
    })?;

    let seg_count = if closed { n } else { n - 1 };
    let np = prof.len();
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..np {
            let nj = (j + 1) % np;
            m.add_face(smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]], op_id, Some("sweep"));
        }
    }
    if !closed {
        let start_cap: SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

/// Bevel/taper/twist controls for [`make_curve_tube`] (Blender curve bevel settings).
#[derive(Debug, Clone, PartialEq)]
pub struct CurveBevelSpec {
    /// Scales the profile into bevel radius units (Blender `bevel_depth`).
    pub bevel_depth: f64,
    /// Chaikin subdivision passes applied to the profile before sweeping.
    pub bevel_resolution: usize,
    /// Per-station taper samples along the curve; empty means linear to `scale_end`.
    pub taper_curve: Vec<f64>,
    /// Linear taper end scale used when `taper_curve` is empty.
    pub scale_end: f64,
    /// Progressive twist over the curve length, in degrees.
    pub twist_deg: f64,
    /// Fill the tube ends with cap faces (open curves only).
    pub fill_caps: bool,
}

impl Default for CurveBevelSpec {
    fn default() -> Self {
        Self {
            bevel_depth: 1.0,
            bevel_resolution: 0,
            taper_curve: Vec::new(),
            scale_end: 1.0,
            twist_deg: 0.0,
            fill_caps: true,
        }
    }
}

fn chaikin_closed_profile(profile: &[(f64, f64)], iterations: usize) -> Vec<(f64, f64)> {
    let mut current: Vec<(f64, f64)> = profile.to_vec();
    for _ in 0..iterations {
        let mut next = Vec::with_capacity(current.len() * 2);
        for i in 0..current.len() {
            let a = current[i];
            let b = current[(i + 1) % current.len()];
            next.push((a.0 * 0.75 + b.0 * 0.25, a.1 * 0.75 + b.1 * 0.25));
            next.push((a.0 * 0.25 + b.0 * 0.75, a.1 * 0.25 + b.1 * 0.75));
        }
        current = next;
    }
    current
}

/// Sweeps a bevel profile along a curve with per-point radii, taper curve, twist, and
/// optional end caps (Blender curve-object bevel depth/resolution/taper equivalent).
pub fn make_curve_tube(
    centers: &[Vec3],
    radii: &[f64],
    profile_2d: &[(f64, f64)],
    spec: &CurveBevelSpec,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("curve tube requires >= 3 profile points".into());
    }
    if centers.len() < 2 {
        return Err("curve tube requires >= 2 center points".into());
    }
    if centers.len() > 1024 {
        return Err("curve tube center path exceeds 1024 points".into());
    }
    if radii.len() != centers.len() {
        return Err(format!(
            "curve tube radii length {} != centers length {}",
            radii.len(),
            centers.len()
        ));
    }
    if radii.iter().any(|r| !r.is_finite() || *r < 0.0) {
        return Err("curve tube radii must be finite and non-negative".into());
    }
    if !(spec.bevel_depth > 0.0 && spec.bevel_depth.is_finite()) {
        return Err("curve tube bevel_depth must be positive and finite".into());
    }
    if spec.taper_curve.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err("curve tube taper values must be finite and non-negative".into());
    }

    if !spec.scale_end.is_finite() || spec.scale_end < 0.0 || !spec.twist_deg.is_finite() {
        return Err(format!(
            "[CHECK] curve tube scale_end ({}) must be finite and >= 0 and twist_deg finite",
            spec.scale_end
        ));
    }

    let mut prof = chaikin_closed_profile(profile_2d, spec.bevel_resolution);
    if poly_area_2d(&prof) < 0.0 {
        prof.reverse();
    }
    let n = centers.len();
    let u_params = arc_length_params(centers, closed);
    let twist_rad = spec.twist_deg.to_radians();
    let taper_at = |u: f64| -> f64 {
        if spec.taper_curve.is_empty() {
            1.0 + (spec.scale_end - 1.0) * u
        } else {
            let last = spec.taper_curve.len() - 1;
            let x = (u * last as f64).clamp(0.0, last as f64);
            let lo = x.floor() as usize;
            let hi = (lo + 1).min(last);
            let f = x - lo as f64;
            spec.taper_curve[lo] * (1.0 - f) + spec.taper_curve[hi] * f
        }
    };
    let mut m = PolyMesh::new();
    let rings = crate::primitives::add_sweep_rings(&mut m, centers, closed, Vec3::Z, "curve_tube", &|i| {
        let u = u_params[i];
        let sc = radii[i] * spec.bevel_depth * taper_at(u);
        let (st, ct) = (twist_rad * u).sin_cos();
        prof.iter()
            .map(|&(px, py)| ((px * ct - py * st) * sc, (px * st + py * ct) * sc))
            .collect()
    })?;

    let seg_count = if closed { n } else { n - 1 };
    let np = prof.len();
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..np {
            let nj = (j + 1) % np;
            m.add_face(
                smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]],
                op_id,
                Some("curve_tube"),
            );
        }
    }
    if !closed && spec.fill_caps {
        let start_cap: SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}

#[cfg(test)]
mod curve_tube_tests {
    use super::*;

    fn square_profile() -> Vec<(f64, f64)> {
        vec![(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
    }

    fn ring_radius_at(mesh: &PolyMesh, center_x: f64) -> f64 {
        mesh.verts
            .iter()
            .filter(|v| (v.x - center_x).abs() < 1e-9)
            .map(|v| (v.y * v.y + v.z * v.z).sqrt())
            .fold(0.0f64, f64::max)
    }

    #[test]
    fn nurbs_ex_per_span_resolution_and_degree_validation() {
        // Audit C12 residual: legacy eval clamps degree to <=5 and
        // treats resolution as a total segment count. The _ex entry
        // uses Blender-style per-span resolution, validated degree
        // (no silent cap) and strict weights.
        let ctrl = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(3.0, 2.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(5.0, 1.0, 0.0),
        ];
        // degree 3, n=5 -> 2 spans; resolution 3/span -> 7 points.
        let out = eval_nurbs_3d_ex(&ctrl, None, 3, 3).unwrap();
        assert_eq!(out.len(), 7);
        assert!((out[0] - ctrl[0]).len() < 1e-12 && (out[6] - ctrl[4]).len() < 1e-12);
        // degree 6 with n=8 exceeds the legacy cap 5 but is valid here.
        let ctrl8: Vec<Vec3> = (0..8)
            .map(|i| Vec3::new(i as f64, ((i * i) % 3) as f64, 0.0))
            .collect();
        let hi = eval_nurbs_3d_ex(&ctrl8, None, 6, 2).unwrap();
        assert_eq!(hi.len(), 5, "spans=2, resolution=2 -> 5 points");
        assert!(eval_nurbs_3d_ex(&ctrl, None, 0, 4).is_err(), "degree 0");
        assert!(eval_nurbs_3d_ex(&ctrl, None, 5, 4).is_err(), "degree >= n");
        assert!(eval_nurbs_3d_ex(&ctrl, None, 3, 0).is_err(), "resolution 0");
        assert!(eval_nurbs_3d_ex(&ctrl, None, 3, 257).is_err(), "resolution > 256");
        assert!(eval_nurbs_3d_ex(&ctrl, Some(&[1.0, 1.0]), 3, 4).is_err(), "weights len");
        assert!(eval_nurbs_3d_ex(&ctrl, Some(&[1.0, 0.0, 1.0, 1.0, 1.0]), 3, 4).is_err(), "zero weight");
        assert!(eval_nurbs_3d_ex(&ctrl, Some(&[1.0, f64::NAN, 1.0, 1.0, 1.0]), 3, 4).is_err(), "NaN weight");
        assert!(eval_nurbs_3d_ex(&ctrl, Some(&[1.0, -1.0, 1.0, 1.0, 1.0]), 3, 4).is_err(), "negative weight");
    }

    #[test]
    fn nurbs_ex_cubic_matches_bezier_midpoint() {
        // n=4, degree 3 clamped is exactly cubic Bezier; the u=0.5
        // sample must equal the Bernstein combination (1,3,3,1)/8.
        let ctrl = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 3.0, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        let out = eval_nurbs_3d_ex(&ctrl, None, 3, 2).unwrap();
        assert_eq!(out.len(), 3);
        let expect = (ctrl[0] + ctrl[1] * 3.0 + ctrl[2] * 3.0 + ctrl[3]) * 0.125;
        assert!((out[1] - expect).len() < 1e-9, "bezier midpoint {expect:?} vs {:?}", out[1]);
    }

    #[test]
    fn tube_radius_bevel_depth_and_taper_curve() {
        let centers = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let radii = vec![0.5, 0.5, 0.5];
        let spec = CurveBevelSpec {
            bevel_depth: 2.0,
            taper_curve: vec![1.0, 0.5, 0.25],
            fill_caps: true,
            ..Default::default()
        };
        let mesh = make_curve_tube(&centers, &radii, &square_profile(), &spec, false, 1).unwrap();
        // Profile corner at (0.5, 0.5) scaled by radius*depth*taper: ring radius = 0.5*2*taper*sqrt(0.5).
        let r_start = ring_radius_at(&mesh, 0.0);
        let r_end = ring_radius_at(&mesh, 2.0);
        assert!((r_start - 0.707_1).abs() < 0.02, "start ring radius {r_start}");
        assert!((r_end - 0.176_8).abs() < 0.02, "tapered end ring radius {r_end}");
        assert!(mesh.faces.iter().any(|f| f.tags.iter().any(|t| t == "cap_start")));
    }

    #[test]
    fn twist_rotates_end_profile_and_resolution_refines() {
        let centers = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)];
        let radii = vec![1.0, 1.0];
        let plain = CurveBevelSpec::default();
        let mesh_plain = make_curve_tube(&centers, &radii, &square_profile(), &plain, false, 1).unwrap();
        let twisted = CurveBevelSpec {
            twist_deg: 45.0,
            ..Default::default()
        };
        let mesh_twist = make_curve_tube(&centers, &radii, &square_profile(), &twisted, false, 1).unwrap();
        let verts_at_end = |mesh: &PolyMesh| -> Vec<Vec3> {
            mesh.verts.iter().filter(|v| (v.x - 2.0).abs() < 1e-9).copied().collect()
        };
        assert_ne!(verts_at_end(&mesh_plain), verts_at_end(&mesh_twist));

        let refined_spec = CurveBevelSpec {
            bevel_resolution: 2,
            ..Default::default()
        };
        let refined = make_curve_tube(&centers, &radii, &square_profile(), &refined_spec, false, 1).unwrap();
        assert!(refined.verts.len() > mesh_plain.verts.len() * 2);
    }

    #[test]
    fn invalid_tube_inputs_are_rejected() {
        let centers = vec![Vec3::ZERO, Vec3::X];
        let spec = CurveBevelSpec::default();
        assert!(make_curve_tube(&centers, &[0.5], &square_profile(), &spec, false, 1).is_err());
        assert!(make_curve_tube(&centers, &[0.5, -1.0], &square_profile(), &spec, false, 1).is_err());
        assert!(make_curve_tube(&centers, &[0.5, 0.5], &[(0.0, 0.0), (1.0, 0.0)], &spec, false, 1).is_err());
        let bad_depth = CurveBevelSpec { bevel_depth: 0.0, ..Default::default() };
        assert!(make_curve_tube(&centers, &[0.5, 0.5], &square_profile(), &bad_depth, false, 1).is_err());
    }
}
