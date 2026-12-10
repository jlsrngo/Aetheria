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
}

impl CurveSplineType {
    pub fn code(&self) -> i64 {
        match self {
            Self::Poly => 0,
            Self::Bezier => 1,
            Self::Nurbs => 2,
        }
    }
    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Bezier,
            2 => Self::Nurbs,
            _ => Self::Poly,
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "poly" => Some(Self::Poly),
            "bezier" => Some(Self::Bezier),
            "nurbs" => Some(Self::Nurbs),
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

