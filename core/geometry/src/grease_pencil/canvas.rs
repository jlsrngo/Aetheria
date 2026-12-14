//! 3D canvas placement (kernel K-GP9): pointer-ray projection onto
//! drawing planes (`View`/`Front`/`Side`/`Top`/`Cursor`), mesh
//! surfaces, and existing strokes, plus pen/primitive stroke
//! generators in a plane basis. Coordinates are datablock space
//! (Z-up) as `f64` [`Vec3`] like the rest of `grease_pencil`.

use crate::core::math::Vec3;
use crate::grease_pencil::curve_eval::{evaluate_curve_samples, GpCurveKind};

/// Drawing plane kind for ray projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpCanvasPlane {
    /// Camera-facing plane through the anchor point.
    View,
    /// XZ plane (front view in Z-up space).
    Front,
    /// YZ plane (side view).
    Side,
    /// XY plane (top view).
    Top,
    /// Plane through the 3D cursor with the selected orientation.
    Cursor,
}

/// Placement mode for a pointer ray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpCanvasMode {
    /// Plane through the object origin.
    Origin,
    /// Plane through the 3D cursor.
    Cursor,
    /// Nearest mesh surface along the ray (+ normal offset).
    Surface,
    /// Nearest point on an existing stroke (within tolerance).
    Stroke,
}

fn plane_normal(kind: GpCanvasPlane, camera_forward: Vec3) -> Vec3 {
    match kind {
        GpCanvasPlane::View | GpCanvasPlane::Cursor => {
            let n = camera_forward.normalized();
            if n.len_sq() > 1e-12 {
                n
            } else {
                Vec3::new(0.0, -1.0, 0.0)
            }
        }
        GpCanvasPlane::Front => Vec3::new(0.0, -1.0, 0.0),
        GpCanvasPlane::Side => Vec3::new(1.0, 0.0, 0.0),
        GpCanvasPlane::Top => Vec3::new(0.0, 0.0, 1.0),
    }
}

fn ray_plane(o: Vec3, d: Vec3, point: Vec3, normal: Vec3) -> Option<Vec3> {
    let denom = d.dot(normal);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = (point - o).dot(normal) / denom;
    if t < 0.0 {
        return None;
    }
    Some(o + d * t)
}

/// Moller-Trumbore ray/triangle intersection (nearest hit).
fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<(f64, Vec3)> {
    let e1 = b - a;
    let e2 = c - a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o - a;
    let u = tv.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = tv.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t < 0.0 {
        return None;
    }
    let normal = e1.cross(e2).normalized();
    Some((t, normal))
}

fn closest_ray_segment(o: Vec3, d: Vec3, a: Vec3, b: Vec3) -> (f64, Vec3) {
    // Closest point pair between ray (o + t d) and segment [a, b].
    let u = d;
    let v = b - a;
    let w0 = o - a;
    let acoef = u.dot(u);
    let bcoef = u.dot(v);
    let ccoef = v.dot(v);
    let dcoef = u.dot(w0);
    let ecoef = v.dot(w0);
    let denom = acoef * ccoef - bcoef * bcoef;
    let (s_seg, t_ray) = if denom > 1e-12 {
        let s = (acoef * ecoef - bcoef * dcoef) / denom;
        let t = (bcoef * ecoef - ccoef * dcoef) / denom;
        (s.clamp(0.0, 1.0), t.max(0.0))
    } else {
        (0.0, (-dcoef / acoef.max(1e-12)).max(0.0))
    };
    let pa = a + v * s_seg;
    let pr = o + u * t_ray;
    ((pa - pr).len(), pa)
}

/// Projects a pointer ray onto the canvas; returns `(point, normal)`.
/// `Surface` searches `triangles` (vertex triples) brute-force;
/// `Stroke` searches `stroke_points` polylines within `tolerance`.
#[allow(clippy::too_many_arguments)]
pub fn gp_canvas_project(
    mode: GpCanvasMode,
    plane: GpCanvasPlane,
    ray_origin: Vec3,
    ray_dir: Vec3,
    camera_forward: Vec3,
    cursor: Vec3,
    triangles: &[Vec3],
    stroke_points: &[Vec<Vec3>],
    tolerance: f64,
    surface_offset: f64,
) -> Option<(Vec3, Vec3)> {
    let dir = ray_dir.normalized();
    if dir.len_sq() < 1e-12 {
        return None;
    }
    let normal = plane_normal(plane, camera_forward);
    match mode {
        GpCanvasMode::Origin => {
            ray_plane(ray_origin, dir, Vec3::ZERO, normal).map(|p| (p, normal))
        }
        GpCanvasMode::Cursor => {
            ray_plane(ray_origin, dir, cursor, normal).map(|p| (p, normal))
        }
        GpCanvasMode::Surface => {
            let mut best: Option<(f64, Vec3, Vec3)> = None;
            for tri in triangles.chunks_exact(3) {
                if let Some((t, n)) = ray_triangle(ray_origin, dir, tri[0], tri[1], tri[2]) {
                    if best.as_ref().is_none_or(|(bt, _, _)| t < *bt) {
                        best = Some((t, n, ray_origin + dir * t));
                    }
                }
            }
            best.map(|(_, n, p)| (p + n * surface_offset, n))
        }
        GpCanvasMode::Stroke => {
            let mut best: Option<(f64, Vec3)> = None;
            for line in stroke_points {
                for w in line.windows(2) {
                    let (dist, p) = closest_ray_segment(ray_origin, dir, w[0], w[1]);
                    if best.as_ref().is_none_or(|(bd, _)| dist < *bd) {
                        best = Some((dist, p));
                    }
                }
            }
            best.filter(|(dist, _)| *dist <= tolerance.max(0.0))
                .map(|(_, p)| (p, normal))
        }
    }
}

/// Closest point on a triangle (Ericson) for surface reprojection.
fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-30);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-30);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-30);
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc).max(1e-30);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

/// Reprojects points orthogonally onto a drawing plane:
/// `View`/`Cursor` use the camera-forward normal (anchor at the
/// cursor for `Cursor`, at the origin otherwise); `Front`/`Side`/`Top`
/// use their axis planes through the origin.
pub fn gp_reproject_points(
    points: &[Vec3],
    plane: GpCanvasPlane,
    camera_forward: Vec3,
    cursor: Vec3,
) -> Vec<Vec3> {
    let normal = plane_normal(plane, camera_forward);
    let anchor = if plane == GpCanvasPlane::Cursor {
        cursor
    } else {
        Vec3::ZERO
    };
    points
        .iter()
        .map(|p| {
            let t = (*p - anchor).dot(normal);
            *p - normal * t
        })
        .collect()
}

/// Surface reprojection: nearest point on the triangle soup.
pub fn gp_reproject_points_surface(points: &[Vec3], triangles: &[Vec3]) -> Vec<Vec3> {
    points
        .iter()
        .map(|p| {
            let mut best: Option<(f64, Vec3)> = None;
            for tri in triangles.chunks_exact(3) {
                let q = closest_point_triangle(*p, tri[0], tri[1], tri[2]);
                let d = (*p - q).len_sq();
                if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                    best = Some((d, q));
                }
            }
            best.map(|(_, q)| q).unwrap_or(*p)
        })
        .collect()
}
pub fn gp_primitive_line(a: Vec3, b: Vec3) -> Vec<Vec3> {
    vec![a, b]
}

/// Arc primitive in the `(u, v)` plane basis (angles in radians).
pub fn gp_primitive_arc(
    center: Vec3,
    u: Vec3,
    v: Vec3,
    radius: f64,
    start_rad: f64,
    end_rad: f64,
    segments: usize,
) -> Vec<Vec3> {
    let segs = segments.max(1);
    (0..=segs)
        .map(|i| {
            let a = start_rad + (end_rad - start_rad) * (i as f64 / segs as f64);
            center + u * (a.cos() * radius) + v * (a.sin() * radius)
        })
        .collect()
}

/// Full circle primitive (no duplicated closing point; use cyclic).
pub fn gp_primitive_circle(
    center: Vec3,
    u: Vec3,
    v: Vec3,
    radius: f64,
    segments: usize,
) -> Vec<Vec3> {
    let segs = segments.max(3);
    (0..segs)
        .map(|i| {
            let a = (i as f64 / segs as f64) * std::f64::consts::TAU;
            center + u * (a.cos() * radius) + v * (a.sin() * radius)
        })
        .collect()
}

/// Axis-aligned box outline (4 corners, no duplicated closing point).
pub fn gp_primitive_box(center: Vec3, u: Vec3, v: Vec3, half_u: f64, half_v: f64) -> Vec<Vec3> {
    vec![
        center - u * half_u - v * half_v,
        center + u * half_u - v * half_v,
        center + u * half_u + v * half_v,
        center - u * half_u + v * half_v,
    ]
}

/// Bezier pen stroke: samples control points through their handles at
/// `resolution` samples per segment (kernel K-GP19 evaluator).
pub fn gp_pen_bezier_stroke(
    points: &[Vec3],
    handles_right: &[Vec3],
    handles_left: &[Vec3],
    cyclic: bool,
    resolution: usize,
) -> Vec<Vec3> {
    evaluate_curve_samples(
        points,
        handles_left,
        handles_right,
        GpCurveKind::Bezier,
        cyclic,
        resolution,
    )
    .into_iter()
    .map(|s| s.point)
    .collect()
}

/// Moving-average stroke stabilizer (Blender lazy/stabilizer equivalent).
/// Preserves endpoints (`0` and `n - 1`) and blends interior points toward the
/// centered window average over `window` neighbors by `factor` in `[0, 1]`.
pub fn gp_stabilize_stroke(points: &[Vec3], window: usize, factor: f64) -> Vec<Vec3> {
    let n = points.len();
    if n <= 2 || window <= 1 || !(factor > 0.0) {
        return points.to_vec();
    }
    let f = factor.clamp(0.0, 1.0);
    let half = window / 2;
    let mut out = points.to_vec();
    for i in 1..n - 1 {
        let lo = i.saturating_sub(half);
        let hi = (i + half).min(n - 1);
        let cnt = (hi - lo + 1) as f64;
        let mut sum = Vec3::ZERO;
        for &p in &points[lo..=hi] {
            sum = sum + p;
        }
        let avg = sum * (1.0 / cnt);
        out[i] = points[i] + (avg - points[i]) * f;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_planes_project_ray() {
        let o = Vec3::new(0.0, 0.0, 5.0);
        let d = Vec3::new(0.0, 0.0, -1.0);
        let fwd = Vec3::new(0.0, 0.0, -1.0);
        // Top plane through origin (z=0): ray hits (0,0,0).
        let (p, n) = gp_canvas_project(
            GpCanvasMode::Origin,
            GpCanvasPlane::Top,
            o,
            d,
            fwd,
            Vec3::ZERO,
            &[],
            &[],
            0.0,
            0.0,
        )
        .expect("top hit");
        assert!((p - Vec3::ZERO).len() < 1e-9, "{p:?}");
        assert_eq!(n, Vec3::new(0.0, 0.0, 1.0));
        // Cursor at z=2: hit there.
        let (p, _) = gp_canvas_project(
            GpCanvasMode::Cursor,
            GpCanvasPlane::Top,
            o,
            d,
            fwd,
            Vec3::new(9.0, 9.0, 2.0),
            &[],
            &[],
            0.0,
            0.0,
        )
        .expect("cursor hit");
        assert!((p.z - 2.0).abs() < 1e-9);
        // Parallel ray misses.
        let miss = gp_canvas_project(
            GpCanvasMode::Origin,
            GpCanvasPlane::Top,
            o,
            Vec3::new(1.0, 0.0, 0.0),
            fwd,
            Vec3::ZERO,
            &[],
            &[],
            0.0,
            0.0,
        );
        assert!(miss.is_none());
    }

    #[test]
    fn canvas_surface_and_stroke_modes() {
        let o = Vec3::new(0.0, 0.0, 5.0);
        let d = Vec3::new(0.0, 0.0, -1.0);
        let fwd = d;
        // Triangle in z=1 plane facing +z.
        let tris = vec![
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        let (p, n) = gp_canvas_project(
            GpCanvasMode::Surface,
            GpCanvasPlane::View,
            o,
            d,
            fwd,
            Vec3::ZERO,
            &tris,
            &[],
            0.0,
            0.01,
        )
        .expect("surface hit");
        assert!((p.z - 1.01).abs() < 1e-6, "offset applied: {p:?}");
        assert!(n.z > 0.99);

        // Stroke mode: segment along x at z=1, ray passes within tol.
        let lines = vec![vec![Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0)]];
        let hit = gp_canvas_project(
            GpCanvasMode::Stroke,
            GpCanvasPlane::View,
            Vec3::new(0.0, 0.05, 5.0),
            d,
            fwd,
            Vec3::ZERO,
            &[],
            &lines,
            0.1,
            0.0,
        );
        assert!(hit.is_some(), "within tolerance");
        let miss = gp_canvas_project(
            GpCanvasMode::Stroke,
            GpCanvasPlane::View,
            Vec3::new(0.0, 0.5, 5.0),
            d,
            fwd,
            Vec3::ZERO,
            &[],
            &lines,
            0.1,
            0.0,
        );
        assert!(miss.is_none(), "outside tolerance");
    }

    #[test]
    fn reproject_planes_and_surface() {
        let pts = vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)];
        // Top (z=0 plane): z flattened.
        let top = gp_reproject_points(&pts, GpCanvasPlane::Top, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(top[0], Vec3::new(1.0, 2.0, 0.0));
        // Front (y=0 plane).
        let front = gp_reproject_points(&pts, GpCanvasPlane::Front, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(front[0], Vec3::new(1.0, 0.0, 3.0));
        // Surface: nearest point on z=0 quad triangles.
        let tris = vec![
            Vec3::new(-10.0, -10.0, 0.0),
            Vec3::new(10.0, -10.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(-10.0, -10.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(-10.0, 10.0, 0.0),
        ];
        let surf = gp_reproject_points_surface(&pts, &tris);
        assert!((surf[0].z).abs() < 1e-9 && (surf[0].x - 1.0).abs() < 1e-9, "{:?}", surf[0]);
    }

    #[test]
    fn primitives_generate_expected_points() {
        let line = gp_primitive_line(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(line.len(), 2);
        let arc = gp_primitive_arc(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            2.0,
            0.0,
            std::f64::consts::FRAC_PI_2,
            2,
        );
        assert_eq!(arc.len(), 3);
        assert!((arc[0].x - 2.0).abs() < 1e-9 && arc[0].y.abs() < 1e-9);
        assert!(arc[2].x.abs() < 1e-9 && (arc[2].y - 2.0).abs() < 1e-9);
        let circle = gp_primitive_circle(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            4,
        );
        assert_eq!(circle.len(), 4);
        let bx = gp_primitive_box(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0.5,
            0.25,
        );
        assert_eq!(bx.len(), 4);
        assert_eq!(bx[0], Vec3::new(-0.5, -0.25, 0.0));
        // Bezier pen midpoint is the analytic average.
        let pen = gp_pen_bezier_stroke(
            &[Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)],
            &[Vec3::new(0.0, 2.0, 0.0), Vec3::new(2.0, 0.0, 0.0)],
            &[Vec3::ZERO, Vec3::new(2.0, 2.0, 0.0)],
            false,
            2,
        );
        assert_eq!(pen.len(), 3);
        assert!((pen[1].x - 1.0).abs() < 1e-9 && (pen[1].y - 1.5).abs() < 1e-9);
    }

    #[test]
    fn stabilize_stroke_smooths_jitter_and_preserves_endpoints() {
        let jittery = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, -1.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        let stab = gp_stabilize_stroke(&jittery, 3, 1.0);
        assert_eq!(stab.len(), jittery.len());
        assert_eq!(stab[0], jittery[0]);
        assert_eq!(stab[4], jittery[4]);
        assert!(stab[1].y.abs() < jittery[1].y.abs());
        assert!(stab[2].y.abs() < jittery[2].y.abs());
        // Factor 0.0 is identity.
        assert_eq!(gp_stabilize_stroke(&jittery, 3, 0.0), jittery);
    }
}
