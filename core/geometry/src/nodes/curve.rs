//! Curve topology and spline-type data (`geometry::nodes::curve`,
//! parity G38 split): `CurveSplineType`, `CurveTopology`, handle-type
//! codes/attributes, and polyline curve shaping helpers.

use super::field::{FieldContext, FieldExpr};
use crate::core::attributes::{AttributeStorage, GeometryAttributes};
use crate::core::math::Vec3;

/// Spline type of a curve (Blender `CurveType` subset, parity G33).
/// Codes match the `spline_type` curve attribute and [`FieldContext::spline_type_code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveSplineType {
    #[default]
    Poly,
    Bezier,
    Nurbs,
    CatmullRom,
}

impl CurveSplineType {
    pub fn code(&self) -> i64 {
        match self {
            Self::Poly => 0,
            Self::Bezier => 1,
            Self::Nurbs => 2,
            Self::CatmullRom => 3,
        }
    }
    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Bezier,
            2 => Self::Nurbs,
            3 => Self::CatmullRom,
            _ => Self::Poly,
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "poly" => Some(Self::Poly),
            "bezier" => Some(Self::Bezier),
            "nurbs" => Some(Self::Nurbs),
            "catmull_rom" | "catmull-rom" | "catmullrom" => Some(Self::CatmullRom),
            _ => None,
        }
    }
}

/// Bezier handle type codes (Blender `BEZIER_HANDLE_*`: Free=0, Auto=1,
/// Vector=2, Align=3), used by the `handle_type_left/right` curve attributes.
pub fn curve_handle_type_code(name: &str) -> Option<i64> {
    match name.trim().to_ascii_lowercase().as_str() {
        "free" => Some(0),
        "auto" => Some(1),
        "vector" => Some(2),
        "align" => Some(3),
        _ => None,
    }
}

/// Segments per Bezier span when an attributed Bezier curve is sampled to a
/// polyline (Blender's default `resolution_u` for curves).
pub const CURVE_BEZIER_RESOLUTION: usize = 12;

/// Resolves effective Bezier handle positions from stored handles and
/// per-point handle-type codes, following Blender's `calchandleNurb_intern`
/// (pinned revision, non-FCurve form):
/// - Auto (1, also 5/AutoAnim): direction from unit neighbor vectors,
///   length scaled by `2.5614` with the 5x neighbor clamp; endpoints mirror
///   the missing neighbor across the point.
/// - Vector (2): handle at one third of the vector to the neighbor point.
/// - Align (3, also 4): handles made collinear preserving each length,
///   right-side direction winning (graph evaluation has no editor
///   selection); skipped entirely when either side is Free, as in Blender.
/// - Free (0) and unknown codes: stored handle used as-is.
///
/// Short handle vecs pad with the point itself. Returns `(left, right)`
/// effective handle positions aligned with `points`.
pub fn resolve_curve_handles(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    left_codes: &[i64],
    right_codes: &[i64],
) -> (Vec<Vec3>, Vec<Vec3>) {
    resolve_curve_handles_cyclic(points, handles_left, handles_right, left_codes, right_codes, false)
}

/// Resolves Bezier handle positions with optional cyclic endpoint wrapping (`cyclic`).
pub fn resolve_curve_handles_cyclic(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    left_codes: &[i64],
    right_codes: &[i64],
    cyclic: bool,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let n = points.len();
    let stored = |handles: &[Vec3], i: usize| handles.get(i).copied().unwrap_or(points[i]);
    let code = |codes: &[i64], i: usize| codes.get(i).copied().unwrap_or(0);
    let mut left: Vec<Vec3> = (0..n).map(|i| stored(handles_left, i)).collect();
    let mut right: Vec<Vec3> = (0..n).map(|i| stored(handles_right, i)).collect();
    if n < 2 {
        return (left, right);
    }
    let is_auto = |c: i64| c == 1 || c == 5;
    let is_align = |c: i64| c == 3 || c == 4;
    for i in 0..n {
        let p2 = points[i];
        let p1 = if i > 0 {
            points[i - 1]
        } else if cyclic && n >= 3 {
            points[n - 1]
        } else {
            p2 * 2.0 - points[i + 1]
        };
        let p3 = if i + 1 < n {
            points[i + 1]
        } else if cyclic && n >= 3 {
            points[0]
        } else {
            p2 * 2.0 - points[i - 1]
        };
        let dvec_a = p2 - p1;
        let dvec_b = p3 - p2;
        let mut len_a = dvec_a.len();
        if len_a == 0.0 {
            len_a = 1.0;
        }
        let mut len_b = dvec_b.len();
        if len_b == 0.0 {
            len_b = 1.0;
        }
        let (cl, cr) = (code(left_codes, i), code(right_codes, i));
        let (mut h1, mut h2) = (left[i], right[i]);

        if is_auto(cl) || is_auto(cr) {
            let tvec = dvec_b / len_b + dvec_a / len_a;
            let len = tvec.len() * 2.5614;
            if len != 0.0 {
                let la = len_a.min(5.0 * len_b);
                let lb = len_b.min(5.0 * la);
                if is_auto(cl) {
                    h1 = p2 - tvec * (la / len);
                }
                if is_auto(cr) {
                    h2 = p2 + tvec * (lb / len);
                }
            }
        }
        if cl == 2 {
            h1 = p2 - dvec_a / 3.0;
        }
        if cr == 2 {
            h2 = p2 + dvec_b / 3.0;
        }
        // Align step: skipped when a side is Free or neither side aligns.
        if cl != 0 && cr != 0 && (is_align(cl) || is_align(cr)) {
            let mut la = (h1 - p2).len();
            if la == 0.0 {
                la = 1.0;
            }
            let mut lb = (h2 - p2).len();
            if lb == 0.0 {
                lb = 1.0;
            }
            let ratio = la / lb;
            // No editor selection in graph evaluation: Blender's else branch
            // aligns the left handle to the right handle first, then back.
            if is_align(cl) && lb > 1e-5 {
                h1 = p2 + (p2 - h2) * ratio;
            }
            if is_align(cr) && la > 1e-5 {
                h2 = p2 + (p2 - h1) / ratio;
            }
        }
        left[i] = h1;
        right[i] = h2;
    }
    (left, right)
}

/// NURBS knot vector modes matching Blender `KnotsMode` (`curve_nurbs.cc:121-181`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NurbsKnotsMode {
    Normal,
    #[default]
    Endpoint,
    Bezier,
    EndpointBezier,
    Custom,
}

impl NurbsKnotsMode {
    pub fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Normal,
            2 => Self::Bezier,
            3 => Self::EndpointBezier,
            4 => Self::Custom,
            _ => Self::Endpoint,
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "endpoint" | "end_point" => Some(Self::Endpoint),
            "bezier" => Some(Self::Bezier),
            "endpoint_bezier" | "end_point_bezier" => Some(Self::EndpointBezier),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Computes Blender-compatible NURBS knot vector (`curve_nurbs.cc:121-163`).
pub fn calculate_nurbs_knots(
    points_num: usize,
    mode: NurbsKnotsMode,
    order: usize,
    cyclic: bool,
) -> Vec<f64> {
    let knots_len = points_num + order + if cyclic { order - 1 } else { 0 };
    let mut knots = vec![0.0f64; knots_len];
    if knots_len == 0 {
        return knots;
    }
    let is_bezier = matches!(mode, NurbsKnotsMode::Bezier | NurbsKnotsMode::EndpointBezier);
    let is_end_point = matches!(mode, NurbsKnotsMode::Endpoint | NurbsKnotsMode::EndpointBezier);
    let repeat_inner = if is_bezier { order.saturating_sub(1).max(1) } else { 1 };
    let head = if is_end_point {
        order - usize::from(cyclic)
    } else if is_bezier {
        2usize.min(repeat_inner)
    } else {
        1
    };
    let tail = if cyclic {
        2 * order - 1
    } else if is_end_point {
        order
    } else {
        0
    };

    let mut r = head;
    let mut current = 0.0f64;
    let offset = usize::from(is_end_point && cyclic);
    if offset > 0 {
        knots[0] = current;
        current += 1.0;
    }
    let body_end = knots_len.saturating_sub(tail);
    for slot in &mut knots[offset..body_end] {
        *slot = current;
        r = r.saturating_sub(1);
        if r == 0 {
            current += 1.0;
            r = repeat_inner;
        }
    }
    let tail_index = knots_len.saturating_sub(tail);
    for i in 0..tail {
        knots[tail_index + i] = current + (knots[i] - knots[0]);
    }
    knots
}

/// Evaluates a uniform NURBS/B-spline (clamped open, or periodic when `cyclic`)
/// via Cox-de Boor basis functions (Blender `BKE_nurb_makeCurve` uniform NURBS)
/// with default order 4, Endpoint knots, and unit weights.
pub fn evaluate_nurbs_bspline(points: &[Vec3], cyclic: bool, samples_per_span: usize) -> Vec<Vec3> {
    evaluate_nurbs_rational_knots(
        points,
        None,
        4,
        NurbsKnotsMode::Endpoint,
        None,
        cyclic,
        samples_per_span,
    )
}

/// Evaluates a rational NURBS/B-spline respecting `order` (clamped `2..=n`) and
/// optional per-point `weights` (default 1.0), open clamped or periodic `cyclic`.
pub fn evaluate_nurbs_rational(
    points: &[Vec3],
    weights: Option<&[f64]>,
    order: usize,
    cyclic: bool,
    samples_per_span: usize,
) -> Vec<Vec3> {
    evaluate_nurbs_rational_knots(
        points,
        weights,
        order,
        NurbsKnotsMode::Endpoint,
        None,
        cyclic,
        samples_per_span,
    )
}

/// Evaluates a rational NURBS/B-spline with explicit `NurbsKnotsMode` and
/// optional custom knot vector (`curve_nurbs.cc`).
pub fn evaluate_nurbs_rational_knots(
    points: &[Vec3],
    weights: Option<&[f64]>,
    order: usize,
    knots_mode: NurbsKnotsMode,
    custom_knots: Option<&[f64]>,
    cyclic: bool,
    samples_per_span: usize,
) -> Vec<Vec3> {
    let n = points.len();
    if n < 2 {
        return points.to_vec();
    }
    let eff_order = order.clamp(2, n);
    let degree = eff_order - 1;
    let steps_per = samples_per_span.clamp(2, 64);
    let weight_at = |idx: usize| -> f64 {
        weights
            .and_then(|w| w.get(idx))
            .copied()
            .filter(|w| w.is_finite() && *w > 1e-6)
            .unwrap_or(1.0)
    };

    let use_cyclic = cyclic && n >= 3;
    let ctrl: Vec<Vec3> = if use_cyclic {
        (0..n + degree).map(|i| points[i % n]).collect()
    } else {
        points.to_vec()
    };
    let ctrl_w: Vec<f64> = if use_cyclic {
        (0..n + degree).map(|i| weight_at(i % n)).collect()
    } else {
        (0..n).map(weight_at).collect()
    };
    let m = ctrl.len();
    let expected_knots = m + eff_order;
    let knots = match (knots_mode, custom_knots) {
        (NurbsKnotsMode::Custom, Some(ck)) if ck.len() >= n + eff_order => {
            if use_cyclic && ck.len() < expected_knots {
                // Port Blender `copy_custom_knots` (`curve_nurbs.cc:105-119`):
                // `ck` has `n + order` knots; synthesize `order - 1` cyclic tail knots.
                let base_len = n + eff_order;
                let mut full = vec![0.0f64; expected_knots];
                full[..base_len].copy_from_slice(&ck[..base_len]);
                let shift = full[base_len - 1] - full[eff_order - 1];
                for k in 0..(eff_order - 1) {
                    full[base_len + k] = full[eff_order + k] + shift;
                }
                full
            } else {
                ck[..expected_knots].to_vec()
            }
        }
        _ => calculate_nurbs_knots(n, knots_mode, eff_order, use_cyclic),
    };
    let t_min = knots[degree];
    let t_max = knots[m];
    if (t_max - t_min).abs() <= 1e-12 {
        return points.to_vec();
    }
    let spans = if use_cyclic { n } else { n - degree };
    let total = spans * steps_per;
    let mut out = Vec::with_capacity(total + 1);
    let is_endpoint_open = !use_cyclic
        && matches!(knots_mode, NurbsKnotsMode::Endpoint | NurbsKnotsMode::EndpointBezier);
    for s in 0..=total {
        if s == total && is_endpoint_open {
            out.push(points[n - 1]);
            continue;
        }
        let t = if s == total {
            t_max - 1e-12
        } else {
            (t_min + (t_max - t_min) * (s as f64 / total as f64)).clamp(t_min, t_max - 1e-12)
        };
        let mut sum = Vec3::ZERO;
        let mut wsum = 0.0f64;
        for i in 0..m {
            let w = cox_de_boor(i, degree, t, &knots) * ctrl_w[i];
            sum += ctrl[i] * w;
            wsum += w;
        }
        out.push(if wsum > 1e-12 { sum * (1.0 / wsum) } else { ctrl[0] });
    }
    if use_cyclic {
        if let Some(&first) = out.first() {
            if let Some(last) = out.last_mut() {
                *last = first;
            }
        }
    }
    out
}

/// Evaluates a uniform Catmull-Rom spline (Blender `CurveType::CatmullRom`).
pub fn evaluate_catmull_rom(points: &[Vec3], cyclic: bool, samples_per_span: usize) -> Vec<Vec3> {
    let n = points.len();
    if n < 2 {
        return points.to_vec();
    }
    let res = samples_per_span.clamp(1, 128);
    let spans = if cyclic && n >= 3 { n } else { n - 1 };
    let idx = |i: isize| -> usize {
        if cyclic && n >= 3 {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        }
    };
    let mut out = Vec::with_capacity(spans * res + 1);
    out.push(points[0]);
    for s in 0..spans {
        let p0 = points[idx(s as isize - 1)];
        let p1 = points[idx(s as isize)];
        let p2 = points[idx(s as isize + 1)];
        let p3 = points[idx(s as isize + 2)];
        for k in 1..=res {
            let t = k as f64 / res as f64;
            let t2 = t * t;
            let t3 = t2 * t;
            let pt = (p1 * 2.0
                + (p2 - p0) * t
                + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
                * 0.5;
            out.push(pt);
        }
    }
    out
}

fn cox_de_boor(i: usize, p: usize, t: f64, knots: &[f64]) -> f64 {
    if p == 0 {
        return if t >= knots[i] && t < knots[i + 1] {
            1.0
        } else {
            0.0
        };
    }
    let d1 = knots[i + p] - knots[i];
    let d2 = knots[i + p + 1] - knots[i + 1];
    let left = if d1.abs() > 1e-12 {
        ((t - knots[i]) / d1) * cox_de_boor(i, p - 1, t, knots)
    } else {
        0.0
    };
    let right = if d2.abs() > 1e-12 {
        ((knots[i + p + 1] - t) / d2) * cox_de_boor(i + 1, p - 1, t, knots)
    } else {
        0.0
    };
    left + right
}

#[cfg(test)]
pub(crate) fn curve_is_cyclic(attributes: &GeometryAttributes) -> bool {
    spline_bool_at(attributes, "cyclic", 0, false)
}

pub(crate) fn split_spline_ranges(
    total_len: usize,
    attributes: &GeometryAttributes,
) -> Vec<(usize, usize)> {
    if total_len == 0 {
        return Vec::new();
    }
    if let Some(AttributeStorage::Int(offs)) = attributes.attributes.get("spline_offsets").map(|a| &a.storage) {
        if !offs.is_empty() {
            let mut ranges = Vec::with_capacity(offs.len());
            for i in 0..offs.len() {
                let s = (offs[i].max(0) as usize).min(total_len);
                let e = offs
                    .get(i + 1)
                    .map(|&v| (v.max(0) as usize).min(total_len))
                    .unwrap_or(total_len);
                if s < e {
                    ranges.push((s, e));
                }
            }
            if !ranges.is_empty() {
                return ranges;
            }
        }
    }
    vec![(0, total_len)]
}

fn spline_bool_at(attributes: &GeometryAttributes, name: &str, si: usize, default: bool) -> bool {
    match attributes.attributes.get(name).map(|a| &a.storage) {
        Some(AttributeStorage::Bool(v)) => v.get(si).or_else(|| v.first()).copied().unwrap_or(default),
        Some(AttributeStorage::Int(v)) => v.get(si).or_else(|| v.first()).copied().unwrap_or(if default { 1 } else { 0 }) != 0,
        _ => default,
    }
}

fn spline_res_at(attributes: &GeometryAttributes, si: usize) -> usize {
    match attributes.attributes.get("resolution").map(|a| &a.storage) {
        Some(AttributeStorage::Int(v)) => v
            .get(si)
            .or_else(|| v.first())
            .copied()
            .unwrap_or(CURVE_BEZIER_RESOLUTION as i64)
            .clamp(1, 256) as usize,
        Some(AttributeStorage::Float(v)) => v
            .get(si)
            .or_else(|| v.first())
            .copied()
            .unwrap_or(CURVE_BEZIER_RESOLUTION as f64)
            .round()
            .clamp(1.0, 256.0) as usize,
        _ => CURVE_BEZIER_RESOLUTION,
    }
}

/// Samples an attributed curve into one evaluated polyline per spline, respecting
/// `"spline_offsets"` when multi-spline (`G-F-GN-02`), per-spline cyclic/resolution/type,
/// and per-point Bezier handles.
pub fn sample_attributed_curve_splines(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    spline_type: CurveSplineType,
    attributes: &GeometryAttributes,
) -> Vec<Vec<Vec3>> {
    let ranges = split_spline_ranges(points.len(), attributes);
    if ranges.is_empty() {
        return Vec::new();
    }
    let all_left = curve_int_attribute(attributes, "handle_type_left", points.len(), 0);
    let all_right = curve_int_attribute(attributes, "handle_type_right", points.len(), 0);
    let per_spline_types = match attributes.attributes.get("spline_type").map(|a| &a.storage) {
        Some(AttributeStorage::Int(v)) if !v.is_empty() => Some(v),
        _ => None,
    };
    let mut out_splines = Vec::with_capacity(ranges.len());
    for (si, (s, e)) in ranges.into_iter().enumerate() {
        let sp_pts = &points[s..e];
        if sp_pts.len() < 2 {
            out_splines.push(sp_pts.to_vec());
            continue;
        }
        let cyclic = spline_bool_at(attributes, "cyclic", si, false);
        let res = spline_res_at(attributes, si);
        let st = per_spline_types
            .and_then(|v| v.get(si).copied())
            .map(|c| match c {
                1 => CurveSplineType::Bezier,
                2 => CurveSplineType::Nurbs,
                3 => CurveSplineType::CatmullRom,
                _ => CurveSplineType::Poly,
            })
            .unwrap_or(spline_type);
        let sp_hl = if handles_left.len() >= e { &handles_left[s..e] } else { sp_pts };
        let sp_hr = if handles_right.len() >= e { &handles_right[s..e] } else { sp_pts };
        let sampled = match st {
            CurveSplineType::Poly => {
                let mut out = sp_pts.to_vec();
                if cyclic && sp_pts.len() >= 3 {
                    out.push(sp_pts[0]);
                }
                out
            }
            CurveSplineType::Nurbs => {
                let order = curve_int_attribute(attributes, "nurbs_order", si + 1, 4)
                    .get(si)
                    .copied()
                    .unwrap_or(4)
                    .max(2) as usize;
                let weights = match attributes.attributes.get("nurbs_weight").map(|a| &a.storage) {
                    Some(AttributeStorage::Float(v)) if v.len() >= e => Some(&v[s..e]),
                    Some(AttributeStorage::Float(v)) if !v.is_empty() => Some(v.as_slice()),
                    _ => None,
                };
                let knots_mode = match attributes.attributes.get("nurbs_knots_mode").map(|a| &a.storage) {
                    Some(AttributeStorage::Int(v)) => v
                        .get(si)
                        .or_else(|| v.first())
                        .copied()
                        .map(NurbsKnotsMode::from_code)
                        .unwrap_or_default(),
                    Some(AttributeStorage::String(v)) => v
                        .get(si)
                        .or_else(|| v.first())
                        .and_then(|s| NurbsKnotsMode::from_name(s))
                        .unwrap_or_default(),
                    _ => NurbsKnotsMode::Endpoint,
                };
                let custom_knots = match attributes.attributes.get("nurbs_knots").map(|a| &a.storage) {
                    Some(AttributeStorage::Float(v)) if !v.is_empty() => Some(v.as_slice()),
                    _ => None,
                };
                evaluate_nurbs_rational_knots(sp_pts, weights, order, knots_mode, custom_knots, cyclic, res)
            }
            CurveSplineType::CatmullRom => evaluate_catmull_rom(sp_pts, cyclic, res),
            CurveSplineType::Bezier => {
                let left_codes = &all_left[s..e];
                let right_codes = &all_right[s..e];
                let (eff_left, eff_right) = resolve_curve_handles_cyclic(
                    sp_pts,
                    sp_hl,
                    sp_hr,
                    left_codes,
                    right_codes,
                    cyclic,
                );
                let span_count = if cyclic && sp_pts.len() >= 3 {
                    sp_pts.len()
                } else {
                    sp_pts.len() - 1
                };
                let mut out: Vec<Vec3> = Vec::with_capacity(1 + span_count * res);
                for i in 0..span_count {
                    let next = (i + 1) % sp_pts.len();
                    let ctrl = [sp_pts[i], eff_right[i], eff_left[next], sp_pts[next]];
                    match crate::core::curves::eval_bezier_3d(&ctrl, res) {
                        Ok(spts) => {
                            if i == 0 {
                                out.extend_from_slice(&spts);
                            } else {
                                out.extend_from_slice(&spts[1..]);
                            }
                        }
                        Err(_) => {
                            if out.last() != Some(&sp_pts[i]) {
                                out.push(sp_pts[i]);
                            }
                            out.push(sp_pts[next]);
                        }
                    }
                }
                out
            }
        };
        out_splines.push(sampled);
    }
    out_splines
}

/// Samples an attributed curve to a flattened polyline (single-spline fast path
/// or concatenated multi-spline polyline).
pub fn sample_attributed_curve(
    points: &[Vec3],
    handles_left: &[Vec3],
    handles_right: &[Vec3],
    spline_type: CurveSplineType,
    attributes: &GeometryAttributes,
) -> Vec<Vec3> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let splines = sample_attributed_curve_splines(
        points,
        handles_left,
        handles_right,
        spline_type,
        attributes,
    );
    if splines.len() == 1 {
        return splines.into_iter().next().unwrap_or_default();
    }
    splines.into_iter().flatten().collect()
}

/// Curve topology maps backing the Blender curve-topology field nodes
/// (*Curve of Point*, *Points of Curve*, *Spline Parameter*, *Endpoint
/// Selection*), parity G33. Points are flattened in spline order.
#[derive(Debug, Clone)]
pub struct CurveTopology {
    /// Flattened point positions in spline order.
    pub positions: Vec<Vec3>,
    /// Point offsets per spline (`len == splines + 1`).
    pub spline_start: Vec<usize>,
    /// Spline index of every point.
    pub point_spline: Vec<usize>,
    /// Index of every point within its spline.
    pub point_index_in_spline: Vec<usize>,
    /// Polyline arc length of every spline.
    pub spline_lengths: Vec<f64>,
    /// Accumulated length before every spline.
    pub spline_length_start: Vec<f64>,
    /// Total arc length over all splines.
    pub total_length: f64,
    /// Distance from spline start to every point (arc length prefix).
    pub point_length_prefix: Vec<f64>,
    /// Centroid of every spline.
    pub spline_centroids: Vec<Vec3>,
    /// Spline type code per spline (0=Poly default).
    pub spline_type_codes: Vec<i64>,
    /// Left handle type code per point (0=Free default).
    pub handle_type_left: Vec<i64>,
    /// Right handle type code per point (0=Free default).
    pub handle_type_right: Vec<i64>,
}

impl CurveTopology {
    /// Topology for plain polyline splines (all Poly, Free handles).
    pub fn from_curves(curves: &[Vec<Vec3>]) -> Self {
        let n = curves.len();
        Self::with_types(
            curves,
            vec![CurveSplineType::Poly.code(); n],
            Vec::new(),
            Vec::new(),
        )
    }

    /// Topology with explicit per-spline types and per-point handle types
    /// (empty/short handle vecs pad with Free=0; short type vecs pad Poly).
    pub fn with_types(
        curves: &[Vec<Vec3>],
        spline_type_codes: Vec<i64>,
        handle_type_left: Vec<i64>,
        handle_type_right: Vec<i64>,
    ) -> Self {
        let total: usize = curves.iter().map(|c| c.len()).sum();
        let mut positions = Vec::with_capacity(total);
        let mut spline_start = vec![0usize];
        let mut point_spline = Vec::with_capacity(total);
        let mut point_index_in_spline = Vec::with_capacity(total);
        let mut point_length_prefix = Vec::with_capacity(total);
        let mut spline_lengths = Vec::with_capacity(curves.len());
        let mut spline_length_start = Vec::with_capacity(curves.len());
        let mut spline_centroids = Vec::with_capacity(curves.len());
        let mut acc = 0.0f64;
        for (si, spline) in curves.iter().enumerate() {
            spline_length_start.push(acc);
            let mut prefix = 0.0f64;
            for (pi, p) in spline.iter().enumerate() {
                if pi > 0 {
                    prefix += (*p - spline[pi - 1]).len();
                }
                positions.push(*p);
                point_spline.push(si);
                point_index_in_spline.push(pi);
                point_length_prefix.push(prefix);
            }
            spline_lengths.push(prefix);
            acc += prefix;
            let centroid = if spline.is_empty() {
                Vec3::ZERO
            } else {
                spline.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / spline.len() as f64)
            };
            spline_centroids.push(centroid);
            spline_start.push(positions.len());
        }
        let mut spline_type_codes = spline_type_codes;
        spline_type_codes.resize(curves.len(), CurveSplineType::Poly.code());
        let mut handle_type_left = handle_type_left;
        handle_type_left.resize(total, 0);
        handle_type_left.truncate(total);
        let mut handle_type_right = handle_type_right;
        handle_type_right.resize(total, 0);
        handle_type_right.truncate(total);
        Self {
            positions,
            spline_start,
            point_spline,
            point_index_in_spline,
            spline_lengths,
            spline_length_start,
            total_length: acc,
            point_length_prefix,
            spline_centroids,
            spline_type_codes,
            handle_type_left,
            handle_type_right,
        }
    }

    pub fn spline_count(&self) -> usize {
        self.spline_lengths.len()
    }

    pub fn point_context(&self, global: usize, parent: &FieldContext) -> FieldContext {
        let spline = self.point_spline[global];
        FieldContext {
            index: global,
            count: self.positions.len(),
            pos: self.positions[global],
            normal: Vec3::Z,
            seed: parent.seed,
            id: global as i64,
            curve_topology: parent.curve_topology.clone(),
            spline_index: spline as i64,
            point_in_spline: self.point_index_in_spline[global] as i64,
            spline_point_count: self.spline_start[spline + 1] - self.spline_start[spline],
            spline_type_code: self.spline_type_codes[spline],
            ..Default::default()
        }
    }

    pub fn curve_context(&self, spline: usize, parent: &FieldContext) -> FieldContext {
        FieldContext {
            index: spline,
            count: self.spline_count(),
            pos: self.spline_centroids[spline],
            normal: Vec3::Z,
            seed: parent.seed,
            id: spline as i64,
            curve_topology: parent.curve_topology.clone(),
            spline_index: spline as i64,
            point_in_spline: -1,
            spline_point_count: self.spline_start[spline + 1] - self.spline_start[spline],
            spline_type_code: self.spline_type_codes[spline],
            ..Default::default()
        }
    }

    /// Picks a point of `spline` by sort index (negative wraps), optionally
    /// stable-sorted ascending by `weight` evaluated in the point domain.
    pub(super) fn pick_point(
        &self,
        spline: usize,
        sort_index: i64,
        weight: Option<&FieldExpr>,
        parent: &FieldContext,
    ) -> f64 {
        if spline >= self.spline_count() {
            return 0.0;
        }
        let candidates: Vec<usize> =
            (self.spline_start[spline]..self.spline_start[spline + 1]).collect();
        if candidates.is_empty() {
            return 0.0;
        }
        let wrapped = sort_index.rem_euclid(candidates.len() as i64) as usize;
        if let Some(field) = weight {
            let weights: Vec<f64> = candidates
                .iter()
                .map(|&g| field.eval(&self.point_context(g, parent)))
                .collect();
            let mut order: Vec<usize> = (0..candidates.len()).collect();
            order.sort_by(|&x, &y| {
                weights[x]
                    .partial_cmp(&weights[y])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            candidates[order[wrapped]] as f64
        } else {
            candidates[wrapped] as f64
        }
    }
}

/// Reads an Int curve attribute as codes (Single broadcasts; missing/wrong
/// storage yields `default` everywhere), used for handle-type attributes.
pub(crate) fn curve_int_attribute(
    attributes: &GeometryAttributes,
    name: &str,
    expected: usize,
    default: i64,
) -> Vec<i64> {
    match attributes.get(name).map(|a| &a.storage) {
        Some(AttributeStorage::Int(v)) if v.len() == expected => v.clone(),
        Some(AttributeStorage::Single(inner)) => match &**inner {
            AttributeStorage::Int(v) => vec![v.first().copied().unwrap_or(default); expected],
            _ => vec![default; expected],
        },
        _ => vec![default; expected],
    }
}

pub(crate) fn arc_points(center: Vec3, start: Vec3, end: Vec3, resolution: usize) -> Vec<Vec3> {
    let res = resolution.clamp(2, 4096);
    let v_start = start - center;
    let v_end = end - center;
    let r_start = v_start.len().max(1e-9);
    let r_end = v_end.len().max(1e-9);
    let cross_z = v_start.cross(v_end).z;
    let dot = (v_start.dot(v_end) / (r_start * r_end)).clamp(-1.0, 1.0);
    let mut angle = dot.acos();
    if cross_z < 0.0 {
        angle = -angle;
    }
    (0..=res)
        .map(|i| {
            let t = i as f64 / res as f64;
            let rotated = rotate_about_axis_g(v_start, Vec3::Z, angle * t);
            let r = r_start + (r_end - r_start) * t;
            center + rotated * (r / r_start.max(1e-9))
        })
        .collect()
}

fn rotate_about_axis_g(p: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    p * c + axis.cross(p) * s + axis * (p.dot(axis) * (1.0 - c))
}

pub(crate) fn fillet_polyline(points: &[Vec3], radius: f64) -> Vec<Vec3> {
    if points.len() < 3 || !(radius > 0.0) {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    for i in 1..points.len() - 1 {
        let prev = points[i - 1];
        let curr = points[i];
        let next = points[i + 1];
        let d_prev = {
            let seg = curr - prev;
            seg.len()
        };
        let d_next = {
            let seg = next - curr;
            seg.len()
        };
        let cut = radius.min(0.5 * d_prev.min(d_next));
        if cut <= 1e-12 {
            out.push(curr);
            continue;
        }
        let p_in = curr - (curr - prev) * (cut / d_prev.max(1e-12));
        let p_out = curr + (next - curr) * (cut / d_next.max(1e-12));
        out.push(p_in);
        // Quadratic corner arc through the corner point.
        for step in 1..4 {
            let t = step as f64 / 4.0;
            out.push(p_in * (1.0 - t) * (1.0 - t) + curr * (2.0 * (1.0 - t) * t) + p_out * (t * t));
        }
        out.push(p_out);
    }
    out.push(points[points.len() - 1]);
    out
}

pub(crate) fn trim_polyline(points: &[Vec3], start_u: f64, end_u: f64) -> Vec<Vec3> {
    if points.len() < 2 || end_u <= start_u {
        return Vec::new();
    }
    // Arc-length crop: walk segments accumulating distance.
    let total: f64 = points.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    let lo = start_u.clamp(0.0, 1.0) * total;
    let hi = end_u.clamp(0.0, 1.0) * total;
    let mut out = Vec::new();
    let mut acc = 0.0f64;
    let push_at = |p: Vec3, out: &mut Vec<Vec3>| {
        if out.last().is_none_or(|l: &Vec3| (*l - p).len() > 1e-12) {
            out.push(p);
        }
    };
    for w in points.windows(2) {
        let seg_len = (w[1] - w[0]).len();
        let seg_end = acc + seg_len;
        // Entry point inside this segment.
        if hi >= acc && lo <= seg_end && seg_len > 1e-12 {
            let t0 = ((lo.max(acc) - acc) / seg_len).clamp(0.0, 1.0);
            let t1 = ((hi.min(seg_end) - acc) / seg_len).clamp(0.0, 1.0);
            if t0 > 0.0 {
                push_at(w[0] + (w[1] - w[0]) * t0, &mut out);
            }
            if t0 == 0.0 {
                push_at(w[0], &mut out);
            }
            if t1 < 1.0 {
                push_at(w[0] + (w[1] - w[0]) * t1, &mut out);
            }
            if t1 == 1.0 {
                push_at(w[1], &mut out);
            }
        }
        acc = seg_end;
    }
    if out.is_empty() {
        out.push(points[0]);
    }
    out
}

pub(crate) fn subdivide_polyline(points: &[Vec3], cuts: usize) -> Vec<Vec3> {
    if points.len() < 2 || cuts <= 1 {
        return points.to_vec();
    }
    let mut out = Vec::new();
    for w in points.windows(2) {
        for s in 0..cuts {
            out.push(w[0] + (w[1] - w[0]) * (s as f64 / cuts as f64));
        }
    }
    out.push(points[points.len() - 1]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::attributes::{AttributeDomain, NamedAttribute};

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn resolve_auto_handles_follow_blender_formula() {
        // Right-angle corner: tvec = (1,1,0), len = sqrt(2) * 2.5614.
        let points = vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0)];
        let handles = points.clone(); // stored handles deliberately unused for Auto
        let (left, right) = resolve_curve_handles(
            &points,
            &handles,
            &handles,
            &[0, 1, 0],
            &[0, 1, 0],
        );
        let len = std::f64::consts::SQRT_2 * 2.5614;
        let expect_l = v(1.0, 0.0, 0.0) - Vec3::new(1.0 / len, 1.0 / len, 0.0);
        let expect_r = v(1.0, 0.0, 0.0) + Vec3::new(1.0 / len, 1.0 / len, 0.0);
        assert!((left[1] - expect_l).len() < 1e-12, "left {:?} != {expect_l:?}", left[1]);
        assert!((right[1] - expect_r).len() < 1e-12, "right {:?} != {expect_r:?}", right[1]);
        // Endpoint Auto mirrors the missing neighbor: first point's right
        // handle lies along +X toward the next point.
        let (l0, r0) = resolve_curve_handles(&points, &handles, &handles, &[1, 0, 0], &[1, 0, 0]);
        let len_end = 2.0 * 2.5614;
        let expect_r0 = v(2.0 / len_end, 0.0, 0.0);
        assert!((r0[0] - expect_r0).len() < 1e-12, "endpoint right {:?} != {expect_r0:?}", r0[0]);
        assert!((l0[0] - v(-2.0 / len_end, 0.0, 0.0)).len() < 1e-12);
    }

    #[test]
    fn resolve_vector_and_align_handles() {
        let points = vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0)];
        let handles = points.clone();
        let (left, right) = resolve_curve_handles(
            &points,
            &handles,
            &handles,
            &[0, 2, 0],
            &[0, 2, 0],
        );
        assert!((left[1] - v(2.0 / 3.0, 0.0, 0.0)).len() < 1e-12, "vector left {:?}", left[1]);
        assert!((right[1] - v(1.0, 1.0 / 3.0, 0.0)).len() < 1e-12, "vector right {:?}", right[1]);

        // Align: lengths preserved, both handles on the right handle's line.
        let pts = vec![v(-3.0, 0.0, 0.0), v(0.0, 0.0, 0.0), v(3.0, 0.0, 0.0)];
        let hl = vec![v(-3.0, 0.0, 0.0), v(-1.0, 1.0, 0.0), v(3.0, 0.0, 0.0)];
        let hr = vec![v(-3.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(3.0, 0.0, 0.0)];
        let (l, r) = resolve_curve_handles(&pts, &hl, &hr, &[0, 3, 0], &[0, 3, 0]);
        assert!((l[1] - v(-std::f64::consts::SQRT_2, 0.0, 0.0)).len() < 1e-12, "aligned left {:?}", l[1]);
        assert_eq!(r[1], v(2.0, 0.0, 0.0));
        // Align is skipped entirely when the other side is Free (Blender).
        let (l2, r2) = resolve_curve_handles(&pts, &hl, &hr, &[0, 3, 0], &[0, 0, 0]);
        assert_eq!(l2[1], v(-1.0, 1.0, 0.0));
        assert_eq!(r2[1], v(2.0, 0.0, 0.0));
    }

    #[test]
    fn sample_bezier_curve_uses_resolved_handles() {
        let points = vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0)];
        let handles = points.clone();
        let mut attrs = GeometryAttributes::new();
        attrs.attributes.insert(
            "handle_type_left".to_string(),
            NamedAttribute::new(
                "handle_type_left",
                AttributeDomain::Point,
                AttributeStorage::Int(vec![0, 1, 0]),
            ),
        );
        attrs.attributes.insert(
            "handle_type_right".to_string(),
            NamedAttribute::new(
                "handle_type_right",
                AttributeDomain::Point,
                AttributeStorage::Int(vec![1, 1, 0]),
            ),
        );
        let sampled = sample_attributed_curve(
            &points,
            &handles,
            &handles,
            CurveSplineType::Bezier,
            &attrs,
        );
        assert_eq!(sampled.len(), 1 + 2 * CURVE_BEZIER_RESOLUTION);
        assert_eq!(sampled[0], points[0]);
        assert_eq!(sampled[CURVE_BEZIER_RESOLUTION], points[1]);
        assert_eq!(*sampled.last().unwrap(), points[2]);
        // Span-0 midpoint (t=0.5) from the Blender Auto formulas, computed
        // independently here: ctrl = (P0, HR0_auto, HL1_auto, P1).
        let len_mid = std::f64::consts::SQRT_2 * 2.5614;
        let hr0 = Vec3::new(2.0 / (2.0 * 2.5614), 0.0, 0.0);
        let hl1 = v(1.0, 0.0, 0.0) - Vec3::new(1.0 / len_mid, 1.0 / len_mid, 0.0);
        let expect_mid = (points[0] + hr0 * 3.0 + hl1 * 3.0 + points[1]) * 0.125;
        let got_mid = sampled[CURVE_BEZIER_RESOLUTION / 2];
        assert!(
            (got_mid - expect_mid).len() < 1e-12,
            "midpoint {got_mid:?} != {expect_mid:?}"
        );
        // Poly curves pass control points through untouched.
        let poly = sample_attributed_curve(
            &points,
            &handles,
            &handles,
            CurveSplineType::Poly,
            &attrs,
        );
        assert_eq!(poly, points);
    }
}

