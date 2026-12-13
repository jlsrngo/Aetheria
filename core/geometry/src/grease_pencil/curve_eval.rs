//! GP curve-type evaluation (kernel K-GP19): sampled polylines for the
//! Blender GPv3 stroke curve types (`Poly`, `Bezier`, `CatmullRom`,
//! `NURBS`). Bezier uses per-segment cubic spans through the point
//! handles; Catmull-Rom uses the uniform spline basis; NURBS reuses the
//! clamped Cox-de Boor evaluator in `core::shaping::curves` (degree 3,
//! unit weights — the datablock carries no knot/weight data yet).
//!
//! Every sample carries its source `segment` index (the control point
//! the segment starts at) so datablock bridges can inherit that point's
//! attributes. Missing/short handle arrays fall back to the point
//! itself, mirroring `GpStrokeData` handle accessors.

use crate::core::math::Vec3;
use crate::core::shaping::curves::eval_nurbs_3d;

/// GP stroke curve kind (datablock owners map their serde enum onto this).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpCurveKind {
    Poly,
    Bezier,
    CatmullRom,
    Nurbs,
}

/// One evaluated curve sample and the control-point index its segment
/// starts at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpCurveSample {
    pub point: Vec3,
    pub segment: usize,
}

fn handle_at(handles: &[Vec3], points: &[Vec3], i: usize) -> Vec3 {
    handles
        .get(i)
        .copied()
        .unwrap_or_else(|| points[i.min(points.len().saturating_sub(1))])
}

fn cubic_bezier(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let u = 1.0 - t;
    p0 * (u * u * u)
        + p1 * (3.0 * u * u * t)
        + p2 * (3.0 * u * t * t)
        + p3 * (t * t * t)
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    (p1 * 2.0
        + (p2 - p0) * t
        + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
        + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
        * 0.5
}

/// Evaluates a GP stroke curve into polyline samples.
///
/// `resolution` is samples per segment (clamped to `1..=128`); the first
/// point of each span is emitted once, span ends are included. `Poly`
/// returns the control points unchanged (segment = own index). NURBS is
/// always evaluated open (cyclic wraps are a later datablock feature);
/// on evaluator error it falls back to `Poly`.
pub fn evaluate_curve_samples(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    kind: GpCurveKind,
    cyclic: bool,
    resolution: usize,
) -> Vec<GpCurveSample> {
    let n = points.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 || kind == GpCurveKind::Poly {
        return points
            .iter()
            .enumerate()
            .map(|(i, &p)| GpCurveSample {
                point: p,
                segment: i,
            })
            .collect();
    }
    let res = resolution.clamp(1, 128);
    let spans = if cyclic { n } else { n - 1 };

    if kind == GpCurveKind::Nurbs {
        let segs = (res * spans).clamp(4, 128);
        if let Ok(pts) = eval_nurbs_3d(points, None, 3, segs) {
            return pts
                .iter()
                .enumerate()
                .map(|(i, &p)| {
                    let u = i as f64 / segs.max(1) as f64;
                    let segment = ((u * spans as f64) as usize).min(spans - 1);
                    GpCurveSample {
                        point: p,
                        segment,
                    }
                })
                .collect();
        }
        return points
            .iter()
            .enumerate()
            .map(|(i, &p)| GpCurveSample {
                point: p,
                segment: i,
            })
            .collect();
    }

    let idx = |i: isize| -> usize {
        if cyclic {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        }
    };
    let mut out: Vec<GpCurveSample> = Vec::with_capacity(spans * res + 1);
    out.push(GpCurveSample {
        point: points[0],
        segment: 0,
    });
    for s in 0..spans {
        let i0 = idx(s as isize);
        let i1 = idx(s as isize + 1);
        let (a, b) = (points[i0], points[i1]);
        for k in 1..=res {
            let t = k as f64 / res as f64;
            let point = match kind {
                GpCurveKind::Bezier => cubic_bezier(
                    a,
                    handle_at(handles_right, points, i0),
                    handle_at(handles_left, points, i1),
                    b,
                    t,
                ),
                GpCurveKind::CatmullRom => {
                    let p0 = points[idx(s as isize - 1)];
                    let p3 = points[idx(s as isize + 2)];
                    catmull_rom(p0, a, b, p3, t)
                }
                _ => unreachable!("Poly/Nurbs handled above"),
            };
            out.push(GpCurveSample {
                point,
                segment: i0,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn poly_is_identity_and_empty_single_cases() {
        let pts = vec![v(0.0, 0.0), v(1.0, 2.0), v(3.0, 1.0)];
        let out = evaluate_curve_samples(&pts, &[], &[], GpCurveKind::Poly, false, 4);
        assert_eq!(out.len(), 3);
        assert_eq!(out[1].point, pts[1]);
        assert_eq!(out[2].segment, 2);
        assert!(evaluate_curve_samples(&[], &[], &[], GpCurveKind::Bezier, false, 4).is_empty());
        let one = evaluate_curve_samples(&[v(1.0, 1.0)], &[], &[], GpCurveKind::Bezier, false, 4);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].point, v(1.0, 1.0));
    }

    #[test]
    fn bezier_midpoint_is_analytic_average() {
        // One span: P0=(0,0), HR=(0,2), HL=(2,2), P1=(2,0).
        // B(0.5) = (P0 + 3HR + 3HL + P1)/8 = (8/8, 12/8) = (1, 1.5).
        let pts = vec![v(0.0, 0.0), v(2.0, 0.0)];
        let hr = vec![v(0.0, 2.0), v(2.0, 0.0)];
        let hl = vec![v(0.0, 0.0), v(2.0, 2.0)];
        let out = evaluate_curve_samples(&pts, &hl, &hr, GpCurveKind::Bezier, false, 2);
        assert_eq!(out.len(), 3, "start + 2 samples of one span");
        assert_eq!(out[0].point, pts[0]);
        assert!((out[1].point.x - 1.0).abs() < 1e-12, "mid x={}", out[1].point.x);
        assert!((out[1].point.y - 1.5).abs() < 1e-12, "mid y={}", out[1].point.y);
        assert_eq!(out[1].segment, 0);
        assert_eq!(out[2].point, pts[1]);
    }

    #[test]
    fn bezier_cyclic_wraps_last_span_to_first_point() {
        let pts = vec![v(0.0, 0.0), v(2.0, 0.0), v(2.0, 2.0), v(0.0, 2.0)];
        // Handles on the points (straight spans when handles == points).
        let out = evaluate_curve_samples(&pts, &pts, &pts, GpCurveKind::Bezier, true, 1);
        assert_eq!(out.len(), 5, "4 wrap spans at res 1 + start");
        assert_eq!(out[4].point, pts[0], "cyclic curve closes on first point");
        assert_eq!(out[4].segment, 3, "closing sample belongs to last span");
    }

    #[test]
    fn catmull_rom_midpoint_matches_uniform_basis() {
        // P0=(0,0) P1=(1,1) P2=(2,1) P3=(3,0); segment P1->P2 midpoint
        // = (-P0 + 9P1 + 9P2 - P3)/16 = (24/16, 18/16) = (1.5, 1.125).
        let pts = vec![v(0.0, 0.0), v(1.0, 1.0), v(2.0, 1.0), v(3.0, 0.0)];
        let out = evaluate_curve_samples(&pts, &[], &[], GpCurveKind::CatmullRom, false, 2);
        // spans: 3 segments * 2 + start = 7 samples; seg1 midpoint index 3.
        assert_eq!(out.len(), 7);
        assert!((out[3].point.x - 1.5).abs() < 1e-12, "x={}", out[3].point.x);
        assert!((out[3].point.y - 1.125).abs() < 1e-12, "y={}", out[3].point.y);
        assert_eq!(out[3].segment, 1);
        // Endpoints still interpolate the control polygon ends.
        assert_eq!(out[0].point, pts[0]);
        assert_eq!(out[6].point, pts[3]);
    }

    #[test]
    fn nurbs_clamped_endpoints_and_interior() {
        let pts = vec![v(0.0, 0.0), v(1.0, 2.0), v(3.0, 2.0), v(4.0, 0.0)];
        let out = evaluate_curve_samples(&pts, &[], &[], GpCurveKind::Nurbs, false, 4);
        assert!(out.len() >= 5);
        assert_eq!(out[0].point, pts[0], "clamped: starts at first control point");
        assert_eq!(out.last().unwrap().point, pts[3], "clamped: ends at last control point");
        // A clamped cubic B-spline with 4 control points is the cubic
        // Bezier through them: midpoint = (P0 + 3P1 + 3P2 + P3)/8.
        let mid = out[out.len() / 2].point;
        assert!((mid.x - 2.0).abs() < 1e-9, "mid x={}", mid.x);
        assert!((mid.y - 1.5).abs() < 1e-9, "mid y={}", mid.y);
    }
}
