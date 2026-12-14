//! GP curve-type evaluation (kernel K-GP19): sampled polylines for the
//! Blender GPv3 stroke curve types (`Poly`, `Bezier`, `CatmullRom`,
//! `NURBS`). Bezier uses per-segment cubic spans through the point
//! handles (resolved via [`resolve_bezier_handles`] from handle types);
//! Catmull-Rom uses the uniform spline basis; NURBS uses a full
//! Cox-de Boor rational B-spline evaluator supporting arbitrary order,
//! weights, open/cyclic loops, and `Endpoint`/`Normal`/`Bezier` knots.
//!
//! Every sample carries its source `segment` index (the control point
//! the segment starts at) so datablock bridges can inherit that point's
//! attributes. Missing/short handle arrays fall back to the point
//! itself, mirroring `GpStrokeData` handle accessors.

use crate::core::math::Vec3;

/// Blender auto-handle chord scaling factor (`curve_bezier.cc`).
const AUTO_HANDLE_FACTOR: f64 = 2.5614;

/// GP stroke curve kind (datablock owners map their serde enum onto this).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpCurveKind {
    Poly,
    Bezier,
    CatmullRom,
    Nurbs,
}

/// Bezier handle constraint mode (Blender `HandleType` equivalent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpHandleType {
    #[default]
    Free,
    Auto,
    Vector,
    Align,
}

/// NURBS knot vector generation mode (Blender `KnotsMode` equivalent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpNurbsKnotsMode {
    #[default]
    Endpoint,
    Normal,
    Bezier,
}

/// Parameters controlling NURBS curve evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct GpNurbsEvalParams {
    pub order: u8,
    pub knots_mode: GpNurbsKnotsMode,
    pub weights: Vec<f64>,
}

impl Default for GpNurbsEvalParams {
    fn default() -> Self {
        Self {
            order: 4,
            knots_mode: GpNurbsKnotsMode::Endpoint,
            weights: Vec::new(),
        }
    }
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

fn handle_type_at(types: &[GpHandleType], i: usize) -> GpHandleType {
    types.get(i).copied().unwrap_or_default()
}

/// Resolves Bezier left/right handles from handle types (`Free`, `Auto`,
/// `Vector`, `Align`) matching Blender `BKE_curves_nurbs` / `curve_bezier.cc`.
///
/// Missing or short handle arrays fall back to `points[i]`; missing or short
/// handle-type arrays fall back to [`GpHandleType::Free`].
pub fn resolve_bezier_handles(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    types_left: &[GpHandleType],
    types_right: &[GpHandleType],
    cyclic: bool,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let n = points.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }

    let mut out_left = Vec::with_capacity(n);
    let mut out_right = Vec::with_capacity(n);

    for i in 0..n {
        let p = points[i];
        let in_l = handle_at(handles_left, points, i);
        let in_r = handle_at(handles_right, points, i);
        let tl = handle_type_at(types_left, i);
        let tr = handle_type_at(types_right, i);

        let (has_prev, prev) = if cyclic {
            (n > 1, points[(i + n - 1) % n])
        } else if i > 0 {
            (true, points[i - 1])
        } else {
            (false, p)
        };
        let (has_next, next) = if cyclic {
            (n > 1, points[(i + 1) % n])
        } else if i + 1 < n {
            (true, points[i + 1])
        } else {
            (false, p)
        };

        let (auto_l, auto_r) = if tl == GpHandleType::Auto || tr == GpHandleType::Auto {
            let len_prev = if has_prev { (p - prev).len() } else { 0.0 };
            let len_next = if has_next { (next - p).len() } else { 0.0 };

            let dir = if has_prev && has_next {
                if len_prev > 1e-12 && len_next > 1e-12 {
                    let span = next - prev;
                    if span.len_sq() > 1e-24 {
                        span.normalized()
                    } else {
                        Vec3::ZERO
                    }
                } else if len_next > 1e-12 {
                    (next - p).normalized()
                } else if len_prev > 1e-12 {
                    (p - prev).normalized()
                } else {
                    Vec3::ZERO
                }
            } else if has_next {
                if len_next > 1e-12 {
                    (next - p).normalized()
                } else {
                    Vec3::ZERO
                }
            } else if has_prev {
                if len_prev > 1e-12 {
                    (p - prev).normalized()
                } else {
                    Vec3::ZERO
                }
            } else {
                Vec3::ZERO
            };

            let (l_len, r_len) = if has_prev && has_next {
                (
                    if len_prev > 1e-12 { len_prev / AUTO_HANDLE_FACTOR } else { 0.0 },
                    if len_next > 1e-12 { len_next / AUTO_HANDLE_FACTOR } else { 0.0 },
                )
            } else if has_next {
                let d = if len_next > 1e-12 { len_next / AUTO_HANDLE_FACTOR } else { 0.0 };
                (d, d)
            } else if has_prev {
                let d = if len_prev > 1e-12 { len_prev / AUTO_HANDLE_FACTOR } else { 0.0 };
                (d, d)
            } else {
                (0.0, 0.0)
            };

            (p - dir * l_len, p + dir * r_len)
        } else {
            (in_l, in_r)
        };

        let mut l = match tl {
            GpHandleType::Free | GpHandleType::Align => in_l,
            GpHandleType::Vector => {
                if has_prev {
                    p + (prev - p) / 3.0
                } else {
                    p
                }
            }
            GpHandleType::Auto => auto_l,
        };
        let mut r = match tr {
            GpHandleType::Free | GpHandleType::Align => in_r,
            GpHandleType::Vector => {
                if has_next {
                    p + (next - p) / 3.0
                } else {
                    p
                }
            }
            GpHandleType::Auto => auto_r,
        };

        match (tl, tr) {
            (GpHandleType::Align, GpHandleType::Align) => {
                let vl = in_l - p;
                let vr = in_r - p;
                let ll = vl.len();
                let lr = vr.len();
                if ll > 1e-12 && lr > 1e-12 {
                    let axis = vr / lr - vl / ll;
                    let dir = if axis.len_sq() > 1e-24 {
                        axis.normalized()
                    } else {
                        vr / lr
                    };
                    l = p - dir * ll;
                    r = p + dir * lr;
                } else if lr > 1e-12 {
                    l = p;
                    r = in_r;
                } else if ll > 1e-12 {
                    l = in_l;
                    r = p;
                } else {
                    l = p;
                    r = p;
                }
            }
            (GpHandleType::Align, _) => {
                let vr = r - p;
                let lr = vr.len();
                let ll = (in_l - p).len();
                if lr > 1e-12 {
                    l = p - (vr / lr) * ll;
                }
            }
            (_, GpHandleType::Align) => {
                let vl = l - p;
                let ll = vl.len();
                let lr = (in_r - p).len();
                if ll > 1e-12 {
                    r = p - (vl / ll) * lr;
                }
            }
            _ => {}
        }

        out_left.push(l);
        out_right.push(r);
    }

    (out_left, out_right)
}

fn eval_nurbs_full(
    points: &[Vec3],
    cyclic: bool,
    segs: usize,
    params: &GpNurbsEvalParams,
) -> Vec<Vec3> {
    let n = points.len();
    let order = if cyclic {
        params.order.clamp(2, 8) as usize
    } else {
        (params.order.clamp(2, 8) as usize).min(n).max(2)
    };
    let degree = order - 1;

    let (ctrl, weights): (Vec<Vec3>, Vec<f64>) = if cyclic {
        let m_ctrl = n + degree;
        let mut c = Vec::with_capacity(m_ctrl);
        let mut w = Vec::with_capacity(m_ctrl);
        for i in 0..m_ctrl {
            let idx = i % n;
            c.push(points[idx]);
            w.push(params.weights.get(idx).copied().unwrap_or(1.0).max(1e-6));
        }
        (c, w)
    } else {
        let w = (0..n)
            .map(|i| params.weights.get(i).copied().unwrap_or(1.0).max(1e-6))
            .collect();
        (points.to_vec(), w)
    };

    let m_ctrl = ctrl.len();
    let knot_count = m_ctrl + order;
    let mut knots = vec![0.0f64; knot_count];

    if cyclic {
        if params.knots_mode == GpNurbsKnotsMode::Bezier && n % degree == 0 {
            for (j, knot) in knots.iter_mut().enumerate() {
                *knot = ((j + degree - 1) / degree) as f64;
            }
        } else {
            for (j, knot) in knots.iter_mut().enumerate() {
                *knot = j as f64;
            }
        }
    } else {
        match params.knots_mode {
            GpNurbsKnotsMode::Normal => {
                for (j, knot) in knots.iter_mut().enumerate() {
                    *knot = j as f64;
                }
            }
            GpNurbsKnotsMode::Bezier if (n - 1) % degree == 0 => {
                let num_bezier_segs = ((n - 1) / degree) as f64;
                for (j, knot) in knots.iter_mut().enumerate() {
                    *knot = if j <= degree {
                        0.0
                    } else if j >= m_ctrl {
                        num_bezier_segs
                    } else {
                        ((j - 1) / degree) as f64
                    };
                }
            }
            GpNurbsKnotsMode::Endpoint | GpNurbsKnotsMode::Bezier => {
                let internal = (m_ctrl - degree).max(1) as f64;
                for (j, knot) in knots.iter_mut().enumerate() {
                    *knot = if j <= degree {
                        0.0
                    } else if j >= m_ctrl {
                        1.0
                    } else {
                        (j - degree) as f64 / internal
                    };
                }
            }
        }
    }

    let u_min = knots[degree];
    let u_max = knots[knots.len() - 1 - degree];
    if u_max <= u_min {
        return vec![points[0]; segs + 1];
    }

    let mut out = Vec::with_capacity(segs + 1);
    for s in 0..=segs {
        let u = if s == segs {
            u_max
        } else {
            u_min + (u_max - u_min) * (s as f64 / segs as f64)
        };

        let mut basis = vec![0.0f64; m_ctrl];
        if s == segs {
            if let Some(i) = (0..m_ctrl)
                .rev()
                .find(|&i| knots[i] < knots[i + 1] && knots[i] <= u && u <= knots[i + 1])
            {
                basis[i] = 1.0;
            }
        } else {
            for i in 0..m_ctrl {
                if u >= knots[i] && u < knots[i + 1] {
                    basis[i] = 1.0;
                    break;
                }
            }
        }

        for d in 1..=degree {
            let mut next = vec![0.0f64; m_ctrl];
            for i in 0..m_ctrl {
                let d1 = knots[i + d] - knots[i];
                let t1 = if d1.abs() > 1e-12 {
                    ((u - knots[i]) / d1) * basis[i]
                } else {
                    0.0
                };
                let t2 = if i + 1 < m_ctrl {
                    let d2 = knots[i + d + 1] - knots[i + 1];
                    if d2.abs() > 1e-12 {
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

        let mut num = Vec3::ZERO;
        let mut den = 0.0f64;
        for i in 0..m_ctrl {
            let bw = basis[i] * weights[i];
            if bw != 0.0 {
                num += ctrl[i] * bw;
                den += bw;
            }
        }
        out.push(if den.abs() > 1e-12 {
            num / den
        } else {
            ctrl[m_ctrl - 1]
        });
    }

    out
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
/// returns the control points unchanged (segment = own index).
pub fn evaluate_curve_samples(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    kind: GpCurveKind,
    cyclic: bool,
    resolution: usize,
) -> Vec<GpCurveSample> {
    evaluate_curve_samples_ex(
        points,
        handles_left,
        handles_right,
        kind,
        cyclic,
        resolution,
        None,
    )
}

/// Extended curve evaluator accepting optional [`GpNurbsEvalParams`] for
/// full rational/cyclic/knots-mode NURBS evaluation.
pub fn evaluate_curve_samples_ex(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    kind: GpCurveKind,
    cyclic: bool,
    resolution: usize,
    nurbs: Option<&GpNurbsEvalParams>,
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
        let default_params = GpNurbsEvalParams::default();
        let params = nurbs.unwrap_or(&default_params);
        let pts = eval_nurbs_full(points, cyclic, segs, params);
        return pts
            .into_iter()
            .enumerate()
            .map(|(i, point)| {
                let u = i as f64 / segs.max(1) as f64;
                let segment = ((u * spans as f64) as usize).min(spans - 1);
                GpCurveSample { point, segment }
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

    #[test]
    fn nurbs_endpoint_order4_parity_with_eval_nurbs_3d() {
        let pts = vec![
            v(0.0, 0.0),
            v(1.0, 2.0),
            v(2.5, -1.0),
            v(4.0, 3.0),
            v(5.0, 0.5),
            v(6.0, 0.0),
        ];
        let segs = 4 * (pts.len() - 1);
        let expected = crate::core::shaping::curves::eval_nurbs_3d(&pts, None, 3, segs).unwrap();
        let params = GpNurbsEvalParams {
            order: 4,
            knots_mode: GpNurbsKnotsMode::Endpoint,
            weights: vec![1.0; pts.len()],
        };
        let actual = evaluate_curve_samples_ex(&pts, &[], &[], GpCurveKind::Nurbs, false, 4, Some(&params));
        assert_eq!(actual.len(), expected.len());
        for (i, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
            assert!(
                (a.point - *e).len() < 1e-11,
                "sample {} mismatch: {:?} vs {:?}",
                i,
                a.point,
                e
            );
        }
    }

    #[test]
    fn nurbs_rational_quarter_circle_is_exact() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pts = vec![v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)];
        let params = GpNurbsEvalParams {
            order: 3,
            knots_mode: GpNurbsKnotsMode::Endpoint,
            weights: vec![1.0, w, 1.0],
        };
        let out = evaluate_curve_samples_ex(&pts, &[], &[], GpCurveKind::Nurbs, false, 8, Some(&params));
        assert_eq!(out.len(), 17);
        for (i, s) in out.iter().enumerate() {
            let r = s.point.len();
            assert!((r - 1.0).abs() < 1e-12, "sample {} radius={} != 1", i, r);
        }
        let mid = out[8].point;
        assert!((mid.x - w).abs() < 1e-12);
        assert!((mid.y - w).abs() < 1e-12);
    }

    #[test]
    fn nurbs_rational_weight_pulls_toward_control_point() {
        let pts = vec![v(0.0, 0.0), v(1.0, 2.0), v(3.0, 2.0), v(4.0, 0.0)];
        let low = evaluate_curve_samples_ex(
            &pts,
            &[],
            &[],
            GpCurveKind::Nurbs,
            false,
            4,
            Some(&GpNurbsEvalParams::default()),
        );
        let high = evaluate_curve_samples_ex(
            &pts,
            &[],
            &[],
            GpCurveKind::Nurbs,
            false,
            4,
            Some(&GpNurbsEvalParams {
                order: 4,
                knots_mode: GpNurbsKnotsMode::Endpoint,
                weights: vec![1.0, 10.0, 10.0, 1.0],
            }),
        );
        let mid_low = low[low.len() / 2].point;
        let mid_high = high[high.len() / 2].point;
        assert!(mid_high.y > mid_low.y + 0.2, "high y={} low y={}", mid_high.y, mid_low.y);
    }

    #[test]
    fn nurbs_normal_knots_unclamped_uniform() {
        // Order 4 uniform B-spline over 4 points: u in [3, 4] evaluates single cubic span
        // starting at (P0 + 4P1 + P2)/6 and ending at (P1 + 4P2 + P3)/6.
        let pts = vec![v(0.0, 0.0), v(1.0, 2.0), v(3.0, 2.0), v(4.0, 0.0)];
        let params = GpNurbsEvalParams {
            order: 4,
            knots_mode: GpNurbsKnotsMode::Normal,
            weights: Vec::new(),
        };
        let out = evaluate_curve_samples_ex(&pts, &[], &[], GpCurveKind::Nurbs, false, 4, Some(&params));
        let expected_start = (pts[0] + pts[1] * 4.0 + pts[2]) / 6.0;
        let expected_end = (pts[1] + pts[2] * 4.0 + pts[3]) / 6.0;
        assert!((out[0].point - expected_start).len() < 1e-12);
        assert!((out.last().unwrap().point - expected_end).len() < 1e-12);
    }

    #[test]
    fn nurbs_bezier_knots_open_and_fallback() {
        // 7 points, order 4 (degree 3): 2 Bezier spans sharing pts[3].
        let pts = vec![
            v(0.0, 0.0),
            v(1.0, 2.0),
            v(2.0, 2.0),
            v(3.0, 0.0),
            v(4.0, -2.0),
            v(5.0, -2.0),
            v(6.0, 0.0),
        ];
        let params = GpNurbsEvalParams {
            order: 4,
            knots_mode: GpNurbsKnotsMode::Bezier,
            weights: Vec::new(),
        };
        let out = evaluate_curve_samples_ex(&pts, &[], &[], GpCurveKind::Nurbs, false, 4, Some(&params));
        assert!((out[0].point - pts[0]).len() < 1e-12);
        assert!((out[out.len() / 2].point - pts[3]).len() < 1e-12);
        assert!((out.last().unwrap().point - pts[6]).len() < 1e-12);

        // Non-divisible (n - 1 = 4 not divisible by 3) falls back cleanly to clamped uniform.
        let pts5 = vec![v(0.0, 0.0), v(1.0, 1.0), v(2.0, 0.0), v(3.0, 1.0), v(4.0, 0.0)];
        let fallback = evaluate_curve_samples_ex(&pts5, &[], &[], GpCurveKind::Nurbs, false, 4, Some(&params));
        assert!((fallback[0].point - pts5[0]).len() < 1e-12);
        assert!((fallback.last().unwrap().point - pts5[4]).len() < 1e-12);
    }

    #[test]
    fn nurbs_cyclic_closes_smoothly_and_handles_small_counts() {
        let pts = vec![v(1.0, 0.0), v(0.0, 1.0), v(-1.0, 0.0), v(0.0, -1.0)];
        let out = evaluate_curve_samples_ex(
            &pts,
            &[],
            &[],
            GpCurveKind::Nurbs,
            true,
            4,
            Some(&GpNurbsEvalParams {
                order: 4,
                knots_mode: GpNurbsKnotsMode::Endpoint,
                weights: Vec::new(),
            }),
        );
        assert_eq!(out.len(), 17);
        assert_eq!(out[0].segment, 0);
        assert_eq!(out.last().unwrap().segment, 3);
        assert!(
            (out[0].point - out.last().unwrap().point).len() < 1e-12,
            "cyclic NURBS should close: {:?} vs {:?}",
            out[0].point,
            out.last().unwrap().point
        );
        let expected_start = (pts[0] + pts[1] * 4.0 + pts[2]) / 6.0;
        assert!((out[0].point - expected_start).len() < 1e-12);

        // Cyclic with n=2 < order=4 must wrap cleanly without panicking.
        let pts2 = vec![v(0.0, 0.0), v(2.0, 0.0)];
        let out2 = evaluate_curve_samples_ex(&pts2, &[], &[], GpCurveKind::Nurbs, true, 4, None);
        assert_eq!(out2.len(), 9);
        assert!((out2[0].point - out2.last().unwrap().point).len() < 1e-12);

        // Cyclic Bezier knots with n=6 divisible by degree=3.
        let pts6 = vec![
            v(1.0, 0.0),
            v(1.0, 1.0),
            v(0.0, 1.0),
            v(-1.0, 0.0),
            v(-1.0, -1.0),
            v(0.0, -1.0),
        ];
        let bez_cyc = evaluate_curve_samples_ex(
            &pts6,
            &[],
            &[],
            GpCurveKind::Nurbs,
            true,
            4,
            Some(&GpNurbsEvalParams {
                order: 4,
                knots_mode: GpNurbsKnotsMode::Bezier,
                weights: Vec::new(),
            }),
        );
        assert!((bez_cyc[0].point - pts6[0]).len() < 1e-12);
        assert!((bez_cyc[bez_cyc.len() / 2].point - pts6[3]).len() < 1e-12);
        assert!((bez_cyc.last().unwrap().point - pts6[0]).len() < 1e-12);
    }

    #[test]
    fn resolve_bezier_handles_free_and_vector_open_and_cyclic() {
        let pts = vec![v(0.0, 0.0), v(3.0, 0.0), v(3.0, 3.0)];
        let hl = vec![v(-1.0, 0.0), v(2.0, 0.0), v(3.0, 2.0)];
        let hr = vec![v(1.0, 0.0), v(4.0, 0.0), v(3.0, 4.0)];

        // Free preserves inputs.
        let (fl, fr) = resolve_bezier_handles(
            &pts,
            &hl,
            &hr,
            &[GpHandleType::Free; 3],
            &[GpHandleType::Free; 3],
            false,
        );
        assert_eq!(fl, hl);
        assert_eq!(fr, hr);

        // Vector open: endpoints clamp outer handle to p, interior aims 1/3 toward neighbor.
        let (vl, vr) = resolve_bezier_handles(
            &pts,
            &[],
            &[],
            &[GpHandleType::Vector; 3],
            &[GpHandleType::Vector; 3],
            false,
        );
        assert_eq!(vl[0], pts[0]);
        assert!((vr[0] - v(1.0, 0.0)).len() < 1e-12);
        assert!((vl[1] - v(2.0, 0.0)).len() < 1e-12);
        assert!((vr[1] - v(3.0, 1.0)).len() < 1e-12);
        assert!((vl[2] - v(3.0, 2.0)).len() < 1e-12);
        assert_eq!(vr[2], pts[2]);

        // Vector cyclic wraps around ends.
        let (vcl, vcr) = resolve_bezier_handles(
            &pts,
            &[],
            &[],
            &[GpHandleType::Vector; 3],
            &[GpHandleType::Vector; 3],
            true,
        );
        assert!((vcl[0] - v(1.0, 1.0)).len() < 1e-12);
        assert!((vcr[2] - v(2.0, 2.0)).len() < 1e-12);
    }

    #[test]
    fn resolve_bezier_handles_auto_and_zero_length_clamp() {
        let pts = vec![v(0.0, 0.0), v(1.0, 1.0), v(2.0, 0.0)];
        let (al, ar) = resolve_bezier_handles(
            &pts,
            &[],
            &[],
            &[GpHandleType::Auto; 3],
            &[GpHandleType::Auto; 3],
            false,
        );
        // Middle point tangent must be horizontal (parallel to next - prev = (2, 0, 0))
        // and symmetric around p1.
        assert!((al[1].y - 1.0).abs() < 1e-12);
        assert!((ar[1].y - 1.0).abs() < 1e-12);
        let expected_dx = 2.0_f64.sqrt() / AUTO_HANDLE_FACTOR;
        assert!((al[1].x - (1.0 - expected_dx)).abs() < 1e-12);
        assert!((ar[1].x - (1.0 + expected_dx)).abs() < 1e-12);
        // Endpoints point along neighbor segment.
        assert!(((ar[0] - pts[0]).normalized() - (pts[1] - pts[0]).normalized()).len() < 1e-12);
        assert!(((al[2] - pts[2]).normalized() - (pts[1] - pts[2]).normalized()).len() < 1e-12);

        // Zero-length coincident points clamp cleanly without NaN.
        let dup = vec![v(1.0, 1.0), v(1.0, 1.0), v(1.0, 1.0)];
        let (dl, dr) = resolve_bezier_handles(
            &dup,
            &[],
            &[],
            &[GpHandleType::Auto; 3],
            &[GpHandleType::Auto; 3],
            true,
        );
        for h in dl.iter().chain(dr.iter()) {
            assert!(h.is_finite());
            assert_eq!(*h, v(1.0, 1.0));
        }
    }

    #[test]
    fn resolve_bezier_handles_align_modes() {
        let pts = vec![v(0.0, 0.0), v(2.0, 0.0), v(4.0, 0.0)];
        // Point 1: left is Free at (1, 1) (len sqrt(2)), right is Align at (2, 3) (len 3).
        // Right must align opposite left across p1=(2,0) preserving length 3.
        let hl = vec![v(0.0, 0.0), v(1.0, 1.0), v(4.0, 0.0)];
        let hr = vec![v(0.0, 0.0), v(2.0, 3.0), v(4.0, 0.0)];
        let (ol, or) = resolve_bezier_handles(
            &pts,
            &hl,
            &hr,
            &[GpHandleType::Free, GpHandleType::Free, GpHandleType::Free],
            &[GpHandleType::Free, GpHandleType::Align, GpHandleType::Free],
            false,
        );
        assert_eq!(ol[1], hl[1]);
        let dir_l = (ol[1] - pts[1]).normalized();
        let vec_r = or[1] - pts[1];
        assert!((vec_r.len() - 3.0).abs() < 1e-12);
        assert!((vec_r.normalized() + dir_l).len() < 1e-12);

        // Both Align: collinear across p1, preserving both lengths.
        let (bl, br) = resolve_bezier_handles(
            &pts,
            &hl,
            &hr,
            &[GpHandleType::Free, GpHandleType::Align, GpHandleType::Free],
            &[GpHandleType::Free, GpHandleType::Align, GpHandleType::Free],
            false,
        );
        let dl = bl[1] - pts[1];
        let dr = br[1] - pts[1];
        assert!((dl.len() - 2.0_f64.sqrt()).abs() < 1e-12);
        assert!((dr.len() - 3.0).abs() < 1e-12);
        assert!((dl.normalized() + dr.normalized()).len() < 1e-12);
    }
}
