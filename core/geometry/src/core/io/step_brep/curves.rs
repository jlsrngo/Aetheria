//! Edge-curve lifting: closed-form curves and implicit Hermite B-splines.
use crate::analytic::{
    intersection_tangent, ortho_ref_dir, project_2_surfaces, AnalyticSurface,
};
use crate::math::Vec3;
use crate::mesh::PolyMesh;

use super::writer::StepWriter;

/// Lift one B-Rep edge chain onto the exact geometric curve entity (`LINE`, `CIRCLE`, `ELLIPSE`,
/// or C1 Hermite cubic `B_SPLINE_CURVE_WITH_KNOTS`).
#[expect(
    clippy::too_many_arguments,
    reason = "STEP curve emission takes surface pair, witness endpoints, and writer state"
)]
pub(crate) fn lift_edge_curve(
    w: &mut StepWriter<'_>,
    mesh: &PolyMesh,
    verts: &[usize],
    is_closed: bool,
    cp_start: usize,
    p_start: Vec3,
    p_end: Vec3,
    surf_a: Option<&AnalyticSurface>,
    surf_b: Option<&AnalyticSurface>,
    has_untagged_side: bool,
    char_len: f64,
    curve_tol: f64,
) -> Option<usize> {
    // Both sides untagged -> straight LINE segment (every untagged triangle edge has len 2).
    let (Some(sa), Some(sb)) = (surf_a, surf_b) else {
        if is_closed || verts.len() > 2 {
            return None;
        }
        return Some(w.line_curve(cp_start, p_start, p_end));
    };

    // Build polyline with snapped endpoints and original interior witnesses.
    let mut poly: Vec<Vec3> = Vec::with_capacity(verts.len());
    for (k, &vi) in verts.iter().enumerate() {
        if k == 0 {
            poly.push(p_start);
        } else if k + 1 == verts.len() {
            poly.push(p_end);
        } else {
            poly.push(mesh.verts[vi]);
        }
    }

    // 1. Plane ∩ Plane -> LINE (if collinear).
    if matches!(sa, AnalyticSurface::Plane { .. }) && matches!(sb, AnalyticSurface::Plane { .. }) {
        if !is_closed && is_polyline_collinear(&poly, curve_tol) {
            return Some(w.line_curve(cp_start, p_start, p_end));
        }
        return None;
    }

    // 2. Closed-form analytic intersection (LINE / CIRCLE / ELLIPSE) for Plane∩Quadric,
    //    equal-radius intersecting cylinders, and coaxial quadric pairs.
    if let Some(curve_id) = try_closed_form_curve(w, sa, sb, &poly, is_closed, cp_start, curve_tol)
    {
        return Some(curve_id);
    }

    // 2b. Tangent/ruling straight-line intersection between curved surfaces -> exact LINE.
    if !is_closed && is_polyline_collinear(&poly, curve_tol) {
        let mid = (p_start + p_end) * 0.5;
        if sa.signed_distance(mid).abs() <= curve_tol && sb.signed_distance(mid).abs() <= curve_tol
        {
            return Some(w.line_curve(cp_start, p_start, p_end));
        }
    }

    // 3. General curved-curved SSI (e.g. cyl∩cyl, cyl∩cone, cone∩plane oblique, torus∩cyl):
    //    Project witness polyline onto {f_a = 0, f_b = 0} with adaptive midpoint bisection and
    //    emit a C1 piecewise cubic Hermite B_SPLINE_CURVE_WITH_KNOTS.
    if let Some(curve_id) =
        lift_implicit_hermite_bspline(w, sa, sb, &poly, is_closed, char_len, curve_tol)
    {
        return Some(curve_id);
    }

    // Fallback for short straight edges on mixed untagged-facet seams where exact endpoints sit
    // slightly off the quadric due to upstream polyhedral chord sagitta.
    if has_untagged_side && !is_closed && verts.len() == 2 {
        return Some(w.line_curve(cp_start, p_start, p_end));
    }
    None
}

pub(crate) fn is_polyline_collinear(poly: &[Vec3], tol: f64) -> bool {
    if poly.len() <= 2 {
        return true;
    }
    let a = poly[0];
    let b = poly[poly.len() - 1];
    let ab = b - a;
    let len = ab.len();
    if len <= 1e-12 {
        return false;
    }
    let dir = ab / len;
    poly[1..poly.len() - 1].iter().all(|&p| {
        let d = p - a;
        let perp = d - dir * d.dot(dir);
        perp.len() <= tol
    })
}

/// Orient a circle/ellipse plane normal `axis` so that `poly` progresses CCW around `axis`.
pub(crate) fn orient_ccw_axis(center: Vec3, axis: Vec3, poly: &[Vec3]) -> Vec3 {
    let a = axis.normalized();
    let mut signed_sweep = 0.0;
    for seg in poly.windows(2) {
        let r0 = seg[0] - center;
        let r1 = seg[1] - center;
        signed_sweep += r0.cross(r1).dot(a);
    }
    if signed_sweep < 0.0 {
        -a
    } else {
        a
    }
}

/// Verify all points in `poly` lie on a circle `(center, axis, radius)` within `tol`.
pub(crate) fn verify_circle_poly(
    center: Vec3,
    axis: Vec3,
    radius: f64,
    poly: &[Vec3],
    tol: f64,
) -> bool {
    if !radius.is_finite() || radius <= 1e-9 {
        return false;
    }
    let a = axis.normalized();
    poly.iter().all(|&p| {
        let d = p - center;
        let z = d.dot(a);
        let r = (d - a * z).len();
        z.abs() <= tol && (r - radius).abs() <= tol
    })
}

/// Verify all points in `poly` lie on an ellipse `(center, axis, major_dir, a, b)` within `tol`.
pub(crate) fn verify_ellipse_poly(
    center: Vec3,
    axis: Vec3,
    major_dir: Vec3,
    semi_major: f64,
    semi_minor: f64,
    poly: &[Vec3],
    tol: f64,
) -> bool {
    if !semi_major.is_finite()
        || !semi_minor.is_finite()
        || semi_minor <= 1e-9
        || semi_major < semi_minor - 1e-12
    {
        return false;
    }
    let z_ax = axis.normalized();
    let x_ax = major_dir.normalized();
    let y_ax = z_ax.cross(x_ax).normalized();
    poly.iter().all(|&p| {
        let d = p - center;
        let z = d.dot(z_ax);
        if z.abs() > tol {
            return false;
        }
        let u = d.dot(x_ax);
        let v = d.dot(y_ax);
        let q = (u / semi_major).hypot(v / semi_minor);
        // Approximate Euclidean radial distance to ellipse: |q - 1| * semi_minor
        ((q - 1.0).abs() * semi_minor) <= tol * 2.0
    })
}

/// Try exact closed-form `LINE`, `CIRCLE`, or `ELLIPSE` lifting for `sa ∩ sb`.
pub(crate) fn try_closed_form_curve(
    w: &mut StepWriter<'_>,
    sa: &AnalyticSurface,
    sb: &AnalyticSurface,
    poly: &[Vec3],
    is_closed: bool,
    cp_start: usize,
    tol: f64,
) -> Option<usize> {
    let p_start = poly[0];
    let p_end = *poly.last()?;

    // Normalize Plane-first ordering when one operand is a Plane.
    let (s0, s1) = match (sa, sb) {
        (_, AnalyticSurface::Plane { .. }) if !matches!(sa, AnalyticSurface::Plane { .. }) => {
            (sb, sa)
        }
        _ => (sa, sb),
    };

    match (*s0, *s1) {
        (
            AnalyticSurface::Plane {
                origin: po,
                normal: pn,
                ..
            },
            AnalyticSurface::Cylinder {
                origin: co,
                axis: ca,
                radius: r,
                ..
            },
        ) => {
            let denom = ca.dot(pn);
            if denom.abs() < 1e-8 {
                // Plane parallel to cylinder axis -> generator LINE.
                if !is_closed && is_polyline_collinear(poly, tol) {
                    return Some(w.line_curve(cp_start, p_start, p_end));
                }
                return None;
            }
            let t = (po - co).dot(pn) / denom;
            let center = co + ca * t;
            if denom.abs() > 1.0 - 1e-8 {
                // Plane perpendicular to cylinder axis -> exact CIRCLE.
                if verify_circle_poly(center, ca, r, poly, tol) {
                    let axis = orient_ccw_axis(center, ca, poly);
                    let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                    return Some(w.circle_curve(center, axis, ref_dir, r));
                }
            } else {
                // Oblique plane ∩ cylinder -> exact ELLIPSE!
                let minor_dir = pn.cross(ca).normalized();
                let major_dir = pn.cross(minor_dir).normalized();
                let semi_minor = r;
                let semi_major = r / denom.abs();
                let axis = orient_ccw_axis(center, pn, poly);
                if verify_ellipse_poly(center, axis, major_dir, semi_major, semi_minor, poly, tol) {
                    return Some(w.ellipse_curve(center, axis, major_dir, semi_major, semi_minor));
                }
            }
            None
        }
        (
            AnalyticSurface::Plane {
                origin: po,
                normal: pn,
                ..
            },
            AnalyticSurface::Cone {
                origin: co,
                axis: ca,
                base_radius,
                semi_angle,
                ..
            },
        ) => {
            let denom = ca.dot(pn);
            if denom.abs() > 1.0 - 1e-8 {
                let z = (po - co).dot(pn) / denom;
                let center = co + ca * z;
                let r = base_radius + z * semi_angle.tan();
                if r > 1e-9 && verify_circle_poly(center, ca, r, poly, tol) {
                    let axis = orient_ccw_axis(center, ca, poly);
                    let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                    return Some(w.circle_curve(center, axis, ref_dir, r));
                }
            } else if !is_closed && is_polyline_collinear(poly, tol) {
                return Some(w.line_curve(cp_start, p_start, p_end));
            }
            None
        }
        (
            AnalyticSurface::Plane {
                origin: po,
                normal: pn,
                ..
            },
            AnalyticSurface::Sphere {
                center: sc,
                radius: r,
                ..
            },
        ) => {
            let d = (po - sc).dot(pn);
            let r2 = r * r - d * d;
            if r2 > 1e-18 {
                let cr = r2.sqrt();
                let center = sc + pn * d;
                if verify_circle_poly(center, pn, cr, poly, tol) {
                    let axis = orient_ccw_axis(center, pn, poly);
                    let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                    return Some(w.circle_curve(center, axis, ref_dir, cr));
                }
            }
            None
        }
        (
            AnalyticSurface::Plane {
                origin: po,
                normal: pn,
                ..
            },
            AnalyticSurface::Torus {
                center: tc,
                axis: ta,
                major_radius,
                minor_radius,
                ..
            },
        ) => {
            if ta.dot(pn).abs() > 1.0 - 1e-8 {
                let z = (po - tc).dot(ta);
                let rem = minor_radius * minor_radius - z * z;
                if rem >= -1e-12 {
                    let dr = rem.max(0.0).sqrt();
                    let center = tc + ta * z;
                    let r_sample = ((p_start - center) - ta * (p_start - center).dot(ta)).len();
                    let r_outer = major_radius + dr;
                    let r_inner = major_radius - dr;
                    let cr = if (r_sample - r_outer).abs() <= (r_sample - r_inner).abs() {
                        r_outer
                    } else {
                        r_inner
                    };
                    if verify_circle_poly(center, ta, cr, poly, tol) {
                        let axis = orient_ccw_axis(center, ta, poly);
                        let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                        return Some(w.circle_curve(center, axis, ref_dir, cr));
                    }
                }
            } else if ta.dot(pn).abs() < 1e-8 && (po - tc).dot(pn).abs() <= tol {
                // Meridian plane containing the torus axis -> exact meridian CIRCLE of radius `minor_radius`.
                let rad_dir = pn.cross(ta).normalized();
                let side = if (p_start - tc).dot(rad_dir) >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let center = tc + rad_dir * (side * major_radius);
                if verify_circle_poly(center, pn, minor_radius, poly, tol) {
                    let axis = orient_ccw_axis(center, pn, poly);
                    let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                    return Some(w.circle_curve(center, axis, ref_dir, minor_radius));
                }
            }
            None
        }
        // Intersecting equal-radius cylinders -> exact planar ELLIPSE in one of the two bisector planes!
        (
            AnalyticSurface::Cylinder {
                origin: oa,
                axis: aa,
                radius: ra,
                ..
            },
            AnalyticSurface::Cylinder {
                origin: ob,
                axis: ab,
                radius: rb,
                ..
            },
        ) if (ra - rb).abs() <= tol && aa.cross(ab).len() > 1e-6 => {
            // Check whether the two cylinder axes intersect (minimum skew distance <= tol).
            let cross = aa.cross(ab);
            let denom = cross.len_sq();
            let diff = ob - oa;
            let skew = diff.dot(cross).abs() / denom.sqrt();
            if skew <= tol {
                let t_a = diff.cross(ab).dot(cross) / denom;
                let center = oa + aa * t_a;
                let minor_dir = cross.normalized();
                // Try both bisector planes (aa + ab) and (aa - ab).
                for bis_raw in [aa + ab, aa - ab] {
                    if bis_raw.len_sq() < 1e-12 {
                        continue;
                    }
                    let pn = bis_raw.normalized();
                    let cos_ang = aa.dot(pn).abs();
                    if cos_ang <= 1e-6 {
                        continue;
                    }
                    let semi_minor = 0.5 * (ra + rb);
                    let semi_major = semi_minor / cos_ang;
                    let major_dir = pn.cross(minor_dir).normalized();
                    let axis = orient_ccw_axis(center, pn, poly);
                    if verify_ellipse_poly(
                        center, axis, major_dir, semi_major, semi_minor, poly, tol,
                    ) {
                        return Some(
                            w.ellipse_curve(center, axis, major_dir, semi_major, semi_minor),
                        );
                    }
                }
            }
            None
        }
        // Coaxial quadric-quadric intersections (e.g. cylinder∩cone, cone∩cone, cyl∩sphere, sphere∩sphere)
        (
            AnalyticSurface::Sphere {
                center: ca,
                radius: ra,
                ..
            },
            AnalyticSurface::Sphere {
                center: cb,
                radius: rb,
                ..
            },
        ) => {
            let diff = cb - ca;
            let d = diff.len();
            if d > 1e-9 && d < ra + rb && d > (ra - rb).abs() {
                let ax = diff / d;
                let x = (d * d - rb * rb + ra * ra) / (2.0 * d);
                let cr2 = ra * ra - x * x;
                if cr2 > 1e-18 {
                    let cr = cr2.sqrt();
                    let center = ca + ax * x;
                    if verify_circle_poly(center, ax, cr, poly, tol) {
                        let axis = orient_ccw_axis(center, ax, poly);
                        let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                        return Some(w.circle_curve(center, axis, ref_dir, cr));
                    }
                }
            }
            None
        }
        _ => {
            // Exact coaxial circle solver (handles Cylinder∩Cone, Cylinder∩Sphere, Cone∩Sphere,
            // Cone∩Cone, Torus∩Cylinder, Torus∩Cone, Torus∩Sphere with zero chord bias).
            if let Some((ax, ax_orig)) = shared_revolution_axis(s0, s1, tol) {
                let z_hint: f64 =
                    poly.iter().map(|&p| (p - ax_orig).dot(ax)).sum::<f64>() / (poly.len() as f64);
                let (z_exact, r_exact) = exact_coaxial_circle(s0, s1, ax, ax_orig, z_hint)
                    .unwrap_or_else(|| {
                        let c = ax_orig + ax * z_hint;
                        let r_mean = poly
                            .iter()
                            .map(|&p| {
                                let d = p - c;
                                (d - ax * d.dot(ax)).len()
                            })
                            .sum::<f64>()
                            / (poly.len() as f64);
                        (z_hint, r_mean)
                    });
                let center = ax_orig + ax * z_exact;
                if verify_circle_poly(center, ax, r_exact, poly, tol) {
                    let axis = orient_ccw_axis(center, ax, poly);
                    let ref_dir = ortho_ref_dir(axis, Some(p_start - center));
                    return Some(w.circle_curve(center, axis, ref_dir, r_exact));
                }
            }
            None
        }
    }
}

pub(crate) fn shared_revolution_axis(
    sa: &AnalyticSurface,
    sb: &AnalyticSurface,
    tol: f64,
) -> Option<(Vec3, Vec3)> {
    let rev_axis = |s: &AnalyticSurface| -> Option<(Vec3, Vec3)> {
        match *s {
            AnalyticSurface::Cylinder { origin, axis, .. }
            | AnalyticSurface::Cone { origin, axis, .. } => Some((axis, origin)),
            AnalyticSurface::Torus { center, axis, .. } => Some((axis, center)),
            _ => None,
        }
    };
    match (rev_axis(sa), rev_axis(sb)) {
        (Some((aa, oa)), Some((ab, ob))) => {
            if aa.dot(ab).abs() > 1.0 - 1e-8 {
                let d = ob - oa;
                if (d - aa * d.dot(aa)).len() <= tol {
                    return Some((aa, oa));
                }
            }
            None
        }
        (Some((aa, oa)), None) => {
            if let AnalyticSurface::Sphere { center, .. } = *sb {
                let d = center - oa;
                if (d - aa * d.dot(aa)).len() <= tol {
                    return Some((aa, oa));
                }
            }
            None
        }
        (None, Some((ab, ob))) => {
            if let AnalyticSurface::Sphere { center, .. } = *sa {
                let d = center - ob;
                if (d - ab * d.dot(ab)).len() <= tol {
                    return Some((ab, ob));
                }
            }
            None
        }
        _ => None,
    }
}

/// Solve the exact `(z, radius)` along shared revolution axis `(ax, ax_orig)` for coaxial
/// quadric pairs (`Cylinder∩Cone`, `Cylinder∩Sphere`, `Cone∩Cone`, `Cone∩Sphere`,
/// `Torus∩Cylinder`), choosing the root nearest `z_hint`.
pub(crate) fn exact_coaxial_circle(
    sa: &AnalyticSurface,
    sb: &AnalyticSurface,
    ax: Vec3,
    ax_orig: Vec3,
    z_hint: f64,
) -> Option<(f64, f64)> {
    // Express a coaxial cone's radius as linear function r(z) = r0 + slope * z along (ax, ax_orig).
    let cone_linear = |s: &AnalyticSurface| -> Option<(f64, f64)> {
        if let AnalyticSurface::Cone {
            origin,
            axis,
            base_radius,
            semi_angle,
            ..
        } = *s
        {
            let dir_sign = if axis.dot(ax) >= 0.0 { 1.0 } else { -1.0 };
            let z0 = (origin - ax_orig).dot(ax);
            let slope = dir_sign * semi_angle.tan();
            Some((base_radius - slope * z0, slope))
        } else {
            None
        }
    };

    let pick_nearest = |cands: &[(f64, f64)]| -> Option<(f64, f64)> {
        cands
            .iter()
            .copied()
            .filter(|&(z, r)| z.is_finite() && r.is_finite() && r > 1e-9)
            .min_by(|a, b| (a.0 - z_hint).abs().total_cmp(&(b.0 - z_hint).abs()))
    };

    match (*sa, *sb) {
        (AnalyticSurface::Cylinder { radius, .. }, AnalyticSurface::Cone { .. })
        | (AnalyticSurface::Cone { .. }, AnalyticSurface::Cylinder { radius, .. }) => {
            let (r0, slope) = cone_linear(sa).or_else(|| cone_linear(sb))?;
            if slope.abs() < 1e-12 {
                return None;
            }
            Some(((radius - r0) / slope, radius))
        }
        (AnalyticSurface::Cone { .. }, AnalyticSurface::Cone { .. }) => {
            let (ra0, sa_sl) = cone_linear(sa)?;
            let (rb0, sb_sl) = cone_linear(sb)?;
            let ds = sa_sl - sb_sl;
            if ds.abs() < 1e-12 {
                return None;
            }
            let z = (rb0 - ra0) / ds;
            let r = ra0 + sa_sl * z;
            (r > 1e-9).then_some((z, r))
        }
        (
            AnalyticSurface::Cylinder { radius: cr, .. },
            AnalyticSurface::Sphere {
                center, radius: sr, ..
            },
        )
        | (
            AnalyticSurface::Sphere {
                center, radius: sr, ..
            },
            AnalyticSurface::Cylinder { radius: cr, .. },
        ) => {
            let dz2 = sr * sr - cr * cr;
            if dz2 < -1e-12 {
                return None;
            }
            let dz = dz2.max(0.0).sqrt();
            let zc = (center - ax_orig).dot(ax);
            pick_nearest(&[(zc + dz, cr), (zc - dz, cr)])
        }
        (
            AnalyticSurface::Cone { .. },
            AnalyticSurface::Sphere {
                center, radius: sr, ..
            },
        )
        | (
            AnalyticSurface::Sphere {
                center, radius: sr, ..
            },
            AnalyticSurface::Cone { .. },
        ) => {
            // (r0 + s*z)^2 + (z - zc)^2 = sr^2
            let (r0, sl) = cone_linear(sa).or_else(|| cone_linear(sb))?;
            let zc = (center - ax_orig).dot(ax);
            let a = 1.0 + sl * sl;
            let b = 2.0 * (r0 * sl - zc);
            let c = r0 * r0 + zc * zc - sr * sr;
            let disc = b * b - 4.0 * a * c;
            if disc < -1e-10 {
                return None;
            }
            let sdisc = disc.max(0.0).sqrt();
            let z1 = (-b + sdisc) / (2.0 * a);
            let z2 = (-b - sdisc) / (2.0 * a);
            pick_nearest(&[(z1, r0 + sl * z1), (z2, r0 + sl * z2)])
        }
        (
            AnalyticSurface::Cylinder { radius: cr, .. },
            AnalyticSurface::Torus {
                center,
                major_radius,
                minor_radius,
                ..
            },
        )
        | (
            AnalyticSurface::Torus {
                center,
                major_radius,
                minor_radius,
                ..
            },
            AnalyticSurface::Cylinder { radius: cr, .. },
        ) => {
            let dr = cr - major_radius;
            let dz2 = minor_radius * minor_radius - dr * dr;
            if dz2 < -1e-12 {
                return None;
            }
            let dz = dz2.max(0.0).sqrt();
            let zc = (center - ax_orig).dot(ax);
            pick_nearest(&[(zc + dz, cr), (zc - dz, cr)])
        }
        _ => None,
    }
}

/// Project a curved-curved surface-intersection witness polyline onto `{f_a = 0, f_b = 0}`,
/// adaptively bisect high-curvature chords, and emit a C1 piecewise cubic Hermite
/// `B_SPLINE_CURVE_WITH_KNOTS` using exact implicit tangents `grad(f_a) × grad(f_b)`.
pub(crate) fn lift_implicit_hermite_bspline(
    w: &mut StepWriter<'_>,
    sa: &AnalyticSurface,
    sb: &AnalyticSurface,
    poly: &[Vec3],
    is_closed: bool,
    char_len: f64,
    curve_tol: f64,
) -> Option<usize> {
    if poly.len() < 2 {
        return None;
    }
    let max_proj = 0.03 * char_len;
    let bisect_tol = 2e-6 * char_len;
    let min_seg = 1e-7 * char_len;

    // Project every interior vertex onto `{f_a = 0, f_b = 0}` while keeping snapped endpoints exact.
    let mut pts: Vec<Vec3> = Vec::with_capacity(poly.len());
    for (k, &p) in poly.iter().enumerate() {
        let q = if k == 0 || k + 1 == poly.len() {
            p
        } else {
            project_2_surfaces(sa, sb, p, max_proj)
        };
        if !q.is_finite() {
            return None;
        }
        if pts.last().is_none_or(|&prev| (q - prev).len() > min_seg) {
            pts.push(q);
        }
    }
    if is_closed {
        if let Some(&first) = pts.first() {
            if pts
                .last()
                .is_none_or(|&last| (last - first).len() > min_seg)
            {
                pts.push(first);
            } else if let Some(last_mut) = pts.last_mut() {
                *last_mut = first;
            }
        }
    } else if let Some(&end_pt) = poly.last() {
        if let Some(last_mut) = pts.last_mut() {
            *last_mut = end_pt;
        }
    }
    if pts.len() < 2 {
        return None;
    }

    // Adaptive midpoint bisection (up to 4 passes, capped at 256 segments).
    for _pass in 0..4 {
        if pts.len() >= 256 {
            break;
        }
        let mut refined = Vec::with_capacity(pts.len() * 2);
        let mut inserted = false;
        for seg in pts.windows(2) {
            refined.push(seg[0]);
            let chord = (seg[1] - seg[0]).len();
            if chord > bisect_tol * 4.0 && refined.len() < 256 {
                let mid = (seg[0] + seg[1]) * 0.5;
                let mid_proj = project_2_surfaces(sa, sb, mid, chord * 0.5);
                if mid_proj.is_finite()
                    && (mid_proj - mid).len() > bisect_tol
                    && (mid_proj - seg[0]).len() > min_seg
                    && (seg[1] - mid_proj).len() > min_seg
                {
                    refined.push(mid_proj);
                    inserted = true;
                }
            }
        }
        refined.push(*pts.last()?);
        pts = refined;
        if !inserted {
            break;
        }
    }

    // Verify all projected curve knots lie on BOTH surfaces within tolerance.
    for &p in &pts {
        if sa.signed_distance(p).abs() > curve_tol || sb.signed_distance(p).abs() > curve_tol {
            return None;
        }
    }

    let n_segs = pts.len() - 1;
    let mut tangents: Vec<Vec3> = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let hint = if is_closed && (i == 0 || i == n_segs) {
            pts[1] - pts[n_segs - 1]
        } else if i == 0 {
            pts[1] - pts[0]
        } else if i == n_segs {
            pts[n_segs] - pts[n_segs - 1]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        tangents.push(intersection_tangent(sa, sb, pts[i], hint));
    }
    if is_closed {
        tangents[n_segs] = tangents[0];
    }

    // Convert C1 piecewise cubic Hermite into a single clamped degree-3 B_SPLINE_CURVE_WITH_KNOTS:
    // Control points = 3 * n_segs + 1; knot multiplicities = [4, 3, ..., 3, 4].
    let mut ctrl_pts: Vec<Vec3> = Vec::with_capacity(3 * n_segs + 1);
    let mut knots: Vec<f64> = Vec::with_capacity(n_segs + 1);
    let mut mults: Vec<usize> = Vec::with_capacity(n_segs + 1);
    let mut u_acc = 0.0_f64;
    knots.push(0.0);
    mults.push(4);
    ctrl_pts.push(pts[0]);

    for k in 0..n_segs {
        let h = (pts[k + 1] - pts[k]).len().max(1e-12);
        let p1 = pts[k] + tangents[k] * (h / 3.0);
        let p2 = pts[k + 1] - tangents[k + 1] * (h / 3.0);
        ctrl_pts.push(p1);
        ctrl_pts.push(p2);
        ctrl_pts.push(pts[k + 1]);
        u_acc += h;
        knots.push(u_acc);
        mults.push(if k + 1 == n_segs { 4 } else { 3 });
    }

    Some(w.bspline_cubic_curve(&ctrl_pts, &knots, &mults, is_closed))
}
