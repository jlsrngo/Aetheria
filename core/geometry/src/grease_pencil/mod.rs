//! Grease Pencil geometry operations (`geometry::grease_pencil`, roadmap M15) —
//! stroke-level algorithms over plain point slices (Blender
//! `grease_pencil_{fills,modifiers,attributes}` equivalents): polyline simplification
//! (Ramer–Douglas–Peucker), Chaikin smoothing, arc-length resampling, 2D normal
//! offsetting, bounds/length queries, and closed-stroke fill triangulation (ear clipping).
//!
//! The datablock itself lives in `scene-core` (M14); this module intentionally operates
//! on generic point slices so `geometry` stays dependency-free of `scene-core`.
//! Callers convert GP points (`[f32; 3]`) to [`Vec3`] at the bridge boundary.

use crate::core::math::Vec3;

pub mod bake;
pub mod boolean;
pub mod canvas;
pub mod curve_eval;
pub mod erase;
pub mod fill;
pub mod flood;
pub mod guides;
pub mod interpolate;
pub mod sculpt;

pub use guides::{gp_snap_to_guide, GpGuideKind};

pub use flood::{
    gp_flood_fill_loop, gp_flood_fill_loop_ex, gp_simplify_polyline_2d, gp_trace_centerline,
    gp_trace_image_loops, gp_trace_image_potrace, GpCubicBezierSpan,
};

pub use erase::{gp_erase_soft_split, gp_erase_stroke, GpEraseMode};
pub use sculpt::{
    gp_sculpt_stroke, gp_vertex_paint_stroke, gp_weight_paint_stroke, GpSculptMode,
    GpSculptParams, GpVertexPaintMode, GpWeightPaintMode,
};

pub use bake::{gp_mesh_boundary_loops, gp_mesh_crease_and_silhouette_loops};
pub use boolean::{gp_boolean_loops, gp_carver, GpBooleanOp};
pub use canvas::{
    gp_canvas_project, gp_pen_bezier_stroke, gp_primitive_arc, gp_primitive_box,
    gp_primitive_circle, gp_primitive_line, gp_reproject_points, gp_reproject_points_surface,
    gp_stabilize_stroke, GpCanvasMode, GpCanvasPlane,
};

pub use curve_eval::{evaluate_curve_samples, GpCurveKind, GpCurveSample};
pub use fill::{triangulate_fill_groups, GpFillCurveInput, GpFillMesh};
pub use interpolate::{
    compute_auto_flip, gp_ease, interpolate_sequence, interpolate_strokes_between_frames,
    sample_stroke_padded, GpEaseDir, GpEaseKind, GpEasingParams, GpFlipMode,
    GpInterpolateParams, GpStrokeData,
};

/// Total polyline length (open or closed per `cyclic`).
pub fn stroke_length(points: &[Vec3], cyclic: bool) -> f64 {
    if points.len() < 2 {
        return 0.0;
    }
    let mut total: f64 = points.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    if cyclic {
        total += (points[0] - points[points.len() - 1]).len();
    }
    total
}

/// Axis-aligned bounds of a stroke; `None` for empty input.
pub fn stroke_bounds(points: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let first = points.first()?;
    let mut min = *first;
    let mut max = *first;
    for p in points {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }
    Some((min, max))
}

fn perpendicular_distance(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let len2 = ab.len_sq();
    if len2 <= 1e-24 {
        return (p - a).len();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).len()
}

/// Ramer–Douglas–Peucker simplification preserving both endpoints.
pub fn simplify_stroke(points: &[Vec3], tolerance: f64) -> Vec<Vec3> {
    if points.len() <= 2 || !(tolerance > 0.0) {
        return points.to_vec();
    }
    // Iterative Ramer–Douglas–Peucker with an explicit index stack.
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack: Vec<(usize, usize)> = vec![(0, points.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let first = points[start];
        let last = points[end];
        let mut max_dist = -1.0f64;
        let mut max_idx = start;
        for i in (start + 1)..end {
            let d = perpendicular_distance(points[i], first, last);
            if d > max_dist {
                max_dist = d;
                max_idx = i;
            }
        }
        if max_dist > tolerance {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }
    points
        .iter()
        .zip(keep.iter())
        .filter(|(_, k)| **k)
        .map(|(p, _)| *p)
        .collect()
}

/// Simplify modifier modes (Blender `MOD_grease_pencil_simplify` at the pin):
/// Fixed keeps every `2^step`-th point, Adaptive is Ramer–Douglas–Peucker,
/// Sample resamples to a target spacing, Merge clusters interior points
/// whose arc distance from the cluster start is within the merge distance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GpSimplifyMode {
    Fixed(u32),
    Adaptive(f64),
    Sample(f64),
    Merge(f64),
}

/// Applies one simplify mode to an open stroke (endpoints always preserved
/// except in Sample mode, which preserves them by resampling).
pub fn simplify_stroke_mode(points: &[Vec3], mode: GpSimplifyMode) -> Vec<Vec3> {
    match mode {
        GpSimplifyMode::Adaptive(tolerance) => simplify_stroke(points, tolerance),
        GpSimplifyMode::Sample(spacing) => resample_stroke(points, spacing),
        GpSimplifyMode::Fixed(step_exp) => {
            if points.len() <= 2 {
                return points.to_vec();
            }
            let step = 1usize << step_exp.min(20);
            points
                .iter()
                .enumerate()
                .filter(|(i, _)| i % step == 0 || *i == points.len() - 1)
                .map(|(_, p)| *p)
                .collect()
        }
        GpSimplifyMode::Merge(distance) => {
            if points.len() <= 2 || !(distance > 0.0) {
                return points.to_vec();
            }
            // Spatial 3D Euclidean clustering over interior points (Blender
            // `MOD_grease_pencil_simplify.cc` `curves_merge_by_distance`):
            // keeps endpoints and drops interior points within `distance` of
            // the current cluster anchor.
            let dist_sq = distance * distance;
            let mut out = vec![points[0]];
            let mut anchor = points[0];
            for &pt in &points[1..points.len() - 1] {
                if (pt - anchor).len_sq() > dist_sq {
                    out.push(pt);
                    anchor = pt;
                }
            }
            out.push(points[points.len() - 1]);
            out
        }
    }
}

/// Chaikin corner-cutting smoothing; preserves endpoints (open strokes keep first/last).
pub fn smooth_stroke(points: &[Vec3], iterations: usize) -> Vec<Vec3> {
    if points.len() < 3 || iterations == 0 {
        return points.to_vec();
    }
    let mut current: Vec<Vec3> = points.to_vec();
    for _ in 0..iterations {
        let mut next = Vec::with_capacity(current.len() * 2);
        next.push(current[0]);
        for w in current.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push(a * 0.75 + b * 0.25);
            next.push(a * 0.25 + b * 0.75);
        }
        next.push(current[current.len() - 1]);
        current = next;
    }
    current
}

/// Arc-length resampling: evenly spaced points (endpoints preserved).
pub fn resample_stroke(points: &[Vec3], spacing: f64) -> Vec<Vec3> {
    if points.len() < 2 || !(spacing > 0.0) {
        return points.to_vec();
    }
    let total = stroke_length(points, false);
    if total <= spacing {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    let mut accumulated = 0.0f64;
    let mut next_target = spacing;
    for w in points.windows(2) {
        let seg = (w[1] - w[0]).len();
        if seg <= 1e-12 {
            continue;
        }
        let seg_start_dist = accumulated;
        while next_target <= seg_start_dist + seg && next_target < total {
            let u = (next_target - seg_start_dist) / seg;
            out.push(w[0] + (w[1] - w[0]) * u);
            next_target += spacing;
        }
        accumulated += seg;
    }
    out.push(points[points.len() - 1]);
    out
}

/// Offsets a planar (XY) polyline along its 2D normals by `distance`.
/// Z coordinates are carried through unchanged.
pub fn offset_stroke_xy(points: &[Vec3], distance: f64) -> Vec<Vec3> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let normal_at = |i: usize| -> (f64, f64) {
        let prev = points[i.saturating_sub(1)];
        let next = points[(i + 1).min(points.len() - 1)];
        let mut dx = next.x - prev.x;
        let mut dy = next.y - prev.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 1e-12 {
            dx = 1.0;
            dy = 0.0;
        } else {
            dx /= len;
            dy /= len;
        }
        (-dy, dx)
    };
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let (nx, ny) = normal_at(i);
            Vec3::new(p.x + nx * distance, p.y + ny * distance, p.z)
        })
        .collect()
}

fn signed_area_2d(pts: &[(f64, f64)]) -> f64 {
    let mut area = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area += a.0 * b.1 - b.0 * a.1;
    }
    area * 0.5
}

fn cross2(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn point_in_triangle_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let d1 = cross2(a, b, p);
    let d2 = cross2(b, c, p);
    let d3 = cross2(c, a, p);
    let has_neg = d1 < -1e-12 || d2 < -1e-12 || d3 < -1e-12;
    let has_pos = d1 > 1e-12 || d2 > 1e-12 || d3 > 1e-12;
    !(has_neg && has_pos)
}

/// Triangulates a closed stroke's XY projection via ear clipping.
/// Returns index triangles into `points`; empty when the outline is degenerate.
pub fn triangulate_fill(points: &[Vec3]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let pts2: Vec<(f64, f64)> = points.iter().map(|p| (p.x, p.y)).collect();
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area_2d(&pts2) < 0.0 {
        idx.reverse();
    }
    let mut triangles = Vec::with_capacity(n.saturating_sub(2));
    let mut guard = 0usize;
    while idx.len() > 3 {
        guard += 1;
        if guard > n * n + 16 {
            break;
        }
        let mut clipped = false;
        for i in 0..idx.len() {
            let prev = idx[(i + idx.len() - 1) % idx.len()];
            let curr = idx[i];
            let next = idx[(i + 1) % idx.len()];
            let (a, b, c) = (pts2[prev], pts2[curr], pts2[next]);
            if cross2(a, b, c) <= 1e-12 {
                continue; // reflex or degenerate: not an ear tip
            }
            let mut ear = true;
            for &other in &idx {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_triangle_2d(pts2[other], a, b, c) {
                    ear = false;
                    break;
                }
            }
            if ear {
                triangles.push([prev, curr, next]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        triangles.push([idx[0], idx[1], idx[2]]);
    } else if triangles.is_empty() && n >= 3 {
        // Degenerate/self-intersecting fallback: fan from vertex 0.
        for i in 1..n - 1 {
            triangles.push([0, i, i + 1]);
        }
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn simplify_collinear_and_resample_spacing() {
        let line: Vec<Vec3> = (0..=10).map(|i| v(i as f64, 0.0)).collect();
        let simplified = simplify_stroke(&line, 0.01);
        assert_eq!(simplified.len(), 2);

        let bent = vec![v(0.0, 0.0), v(1.0, 0.05), v(2.0, 0.0)];
        assert_eq!(simplify_stroke(&bent, 0.1).len(), 2, "small bump below tolerance removed");
        assert_eq!(simplify_stroke(&bent, 0.01).len(), 3, "bump above tolerance kept");

        let resampled = resample_stroke(&line, 2.5);
        assert_eq!(resampled.len(), 5);
        assert_eq!(resampled[1], v(2.5, 0.0));
        assert_eq!(*resampled.last().unwrap(), v(10.0, 0.0));
        assert!((stroke_length(&line, false) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn chaikin_smooth_preserves_endpoints_and_grows_points() {
        let corner = vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0)];
        let smoothed = smooth_stroke(&corner, 2);
        assert!(smoothed.len() > corner.len());
        assert_eq!(smoothed[0], corner[0]);
        assert_eq!(*smoothed.last().unwrap(), *corner.last().unwrap());
        // The cut corner moves away from the sharp (1,0) vertex.
        let corner_point = v(1.0, 0.0);
        let min_dist = smoothed.iter().map(|p| (*p - corner_point).len()).fold(f64::INFINITY, f64::min);
        assert!(min_dist > 0.05);
    }

    #[test]
    fn bounds_offset_and_fill_triangulation() {
        let square = vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)];
        let (min, max) = stroke_bounds(&square).unwrap();
        assert_eq!(min, v(0.0, 0.0));
        assert_eq!(max, v(1.0, 1.0));
        assert!(stroke_bounds(&[]).is_none());

        let offset = offset_stroke_xy(&[v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)], 0.5);
        // Bottom edge (left->right) normal points +Y: midpoint moves up by 0.5.
        assert!((offset[1].y - 0.5).abs() < 1e-9, "offset mid = {:?}", offset[1]);

        let tris = triangulate_fill(&square);
        assert_eq!(tris.len(), 2, "quad fill must be 2 triangles: {tris:?}");
        let mut indices: Vec<usize> = tris.iter().flatten().copied().collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices, vec![0, 1, 2, 3]);

        let cw_square = vec![v(0.0, 0.0), v(0.0, 1.0), v(1.0, 1.0), v(1.0, 0.0)];
        assert_eq!(triangulate_fill(&cw_square).len(), 2, "clockwise winding also fills");
        assert!(triangulate_fill(&[v(0.0, 0.0), v(1.0, 0.0)]).is_empty());
    }

    #[test]
    fn simplify_modes_fixed_sample_merge() {
        let line: Vec<Vec3> = (0..=8).map(|i| v(i as f64, 0.0)).collect();
        // Fixed step 2^1 = 2: indices 0,2,4,6,8.
        let fixed = simplify_stroke_mode(&line, GpSimplifyMode::Fixed(1));
        assert_eq!(fixed, vec![v(0.0, 0.0), v(2.0, 0.0), v(4.0, 0.0), v(6.0, 0.0), v(8.0, 0.0)]);
        // Fixed step 2^0 = 1 keeps everything.
        assert_eq!(simplify_stroke_mode(&line, GpSimplifyMode::Fixed(0)).len(), 9);
        // Sample spacing 2.5.
        let sampled = simplify_stroke_mode(&line, GpSimplifyMode::Sample(2.5));
        assert_eq!(sampled.len(), 5);
        assert_eq!(sampled[1], v(2.5, 0.0));
        // Merge: interior points within 0.15 arc of cluster start collapse.
        let cluster = vec![v(0.0, 0.0), v(0.1, 0.0), v(0.2, 0.0), v(2.0, 0.0)];
        let merged = simplify_stroke_mode(&cluster, GpSimplifyMode::Merge(0.15));
        assert_eq!(merged, vec![v(0.0, 0.0), v(0.2, 0.0), v(2.0, 0.0)]);
        // Adaptive delegates to RDP.
        let bent = vec![v(0.0, 0.0), v(1.0, 0.05), v(2.0, 0.0)];
        assert_eq!(simplify_stroke_mode(&bent, GpSimplifyMode::Adaptive(0.1)).len(), 2);
    }
}
