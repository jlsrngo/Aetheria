//! Narrowphase collision dispatch between Jolt shape pairs.
use super::math::{closest_point_on_segment, closest_point_on_triangle, closest_points_segments};
use super::shape::JoltShape;
use glam::{Mat3, Quat, Vec3};

/// Returns `(contact_point, normal_from_a_to_b, penetration_depth)` when shapes intersect.
pub fn collide_shapes(
    sa: &JoltShape,
    pa: Vec3,
    ra: Quat,
    sb: &JoltShape,
    pb: Vec3,
    rb: Quat,
) -> Option<(Vec3, Vec3, f32)> {
    match (sa, sb) {
        (JoltShape::Plane { normal, offset }, other) => {
            let n = normal.normalize_or_zero();
            collide_plane_with_shape(n, *offset, other, pb, rb)
        }
        (other, JoltShape::Plane { normal, offset }) => {
            let n = normal.normalize_or_zero();
            collide_plane_with_shape(n, *offset, other, pa, ra)
                .map(|(pt, n_out, pen)| (pt, -n_out, pen))
        }
        (JoltShape::Sphere { radius: ra_r }, JoltShape::Sphere { radius: rb_r }) => {
            let ra_r = *ra_r;
            let rb_r = *rb_r;
            let d = pb - pa;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                let pt = pa + n * (ra_r - pen * 0.5);
                Some((pt, n, pen))
            } else {
                None
            }
        }
        (JoltShape::Sphere { radius }, JoltShape::Box { half_extents }) => {
            let radius = *radius;
            let half_extents = *half_extents;
            let local_c = rb.inverse() * (pa - pb);
            let clamped = local_c.clamp(-half_extents, half_extents);
            let delta_local = local_c - clamped;
            let dist_sq = delta_local.length_squared();
            if dist_sq < radius * radius {
                let dist = dist_sq.sqrt();
                let (n_local, pen) = if dist > 1e-6 {
                    (-delta_local / dist, radius - dist)
                } else {
                    let dx = half_extents.x - local_c.x.abs();
                    let dy = half_extents.y - local_c.y.abs();
                    let dz = half_extents.z - local_c.z.abs();
                    if dx <= dy && dx <= dz {
                        (
                            Vec3::new(if local_c.x >= 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0),
                            radius + dx,
                        )
                    } else if dy <= dz {
                        (
                            Vec3::new(0.0, if local_c.y >= 0.0 { -1.0 } else { 1.0 }, 0.0),
                            radius + dy,
                        )
                    } else {
                        (
                            Vec3::new(0.0, 0.0, if local_c.z >= 0.0 { -1.0 } else { 1.0 }),
                            radius + dz,
                        )
                    }
                };
                let n_world = (rb * n_local).normalize_or_zero();
                let pt = pb + rb * clamped;
                Some((pt, n_world, pen))
            } else {
                None
            }
        }
        (JoltShape::Box { .. }, JoltShape::Sphere { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Capsule {
                half_height: hha,
                radius: ra_r,
            },
            JoltShape::Sphere { radius: rb_r },
        ) => {
            let hha = *hha;
            let ra_r = *ra_r;
            let rb_r = *rb_r;
            let axis = (ra * Vec3::Y) * hha;
            let c = closest_point_on_segment(pb, pa - axis, pa + axis);
            let d = pb - c;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                Some((c + n * (ra_r - pen * 0.5), n, pen))
            } else {
                None
            }
        }
        (JoltShape::Sphere { .. }, JoltShape::Capsule { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Capsule {
                half_height: hha,
                radius: ra_r,
            },
            JoltShape::Capsule {
                half_height: hhb,
                radius: rb_r,
            },
        ) => {
            let hha = *hha;
            let ra_r = *ra_r;
            let hhb = *hhb;
            let rb_r = *rb_r;
            let ax_a = (ra * Vec3::Y) * hha;
            let ax_b = (rb * Vec3::Y) * hhb;
            let (ca, cb) = closest_points_segments(pa - ax_a, pa + ax_a, pb - ax_b, pb + ax_b);
            let d = cb - ca;
            let dist = d.length();
            let sum_r = ra_r + rb_r;
            if dist < sum_r {
                let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                let pen = sum_r - dist;
                Some((ca + n * (ra_r - pen * 0.5), n, pen))
            } else {
                None
            }
        }
        (
            JoltShape::Capsule {
                half_height,
                radius,
            },
            JoltShape::Box { half_extents },
        ) => {
            let axis = (ra * Vec3::Y) * *half_height;
            let samples = [pa - axis, pa, pa + axis];
            let mut best: Option<(Vec3, Vec3, f32)> = None;
            for sp in samples {
                if let Some((pt, n, pen)) = collide_shapes(
                    &JoltShape::Sphere { radius: *radius },
                    sp,
                    Quat::IDENTITY,
                    &JoltShape::Box {
                        half_extents: *half_extents,
                    },
                    pb,
                    rb,
                ) {
                    if best.as_ref().map_or(true, |b| pen > b.2) {
                        best = Some((pt, n, pen));
                    }
                }
            }
            best
        }
        (JoltShape::Box { .. }, JoltShape::Capsule { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (JoltShape::Box { half_extents: ha }, JoltShape::Box { half_extents: hb }) => {
            let ha = *ha;
            let hb = *hb;
            let ma = Mat3::from_quat(ra);
            let mb = Mat3::from_quat(rb);
            let axes = [
                ma.x_axis, ma.y_axis, ma.z_axis, mb.x_axis, mb.y_axis, mb.z_axis,
            ];
            let d = pb - pa;
            let mut min_pen = f32::INFINITY;
            let mut best_axis = Vec3::Y;
            for axis in axes {
                let n = axis.normalize_or_zero();
                if n.length_squared() < 0.5 {
                    continue;
                }
                let ra_proj = ma.x_axis.dot(n).abs() * ha.x
                    + ma.y_axis.dot(n).abs() * ha.y
                    + ma.z_axis.dot(n).abs() * ha.z;
                let rb_proj = mb.x_axis.dot(n).abs() * hb.x
                    + mb.y_axis.dot(n).abs() * hb.y
                    + mb.z_axis.dot(n).abs() * hb.z;
                let dist = d.dot(n).abs();
                let pen = ra_proj + rb_proj - dist;
                if pen <= 0.0 {
                    return None;
                }
                if pen < min_pen {
                    min_pen = pen;
                    best_axis = if d.dot(n) >= 0.0 { n } else { -n };
                }
            }
            let pt = (pa + pb) * 0.5;
            Some((pt, best_axis, min_pen))
        }
        (JoltShape::Sphere { radius }, JoltShape::TriangleMesh { tris, .. }) => {
            let r = *radius;
            let mut best: Option<(Vec3, Vec3, f32)> = None;
            for tri in tris {
                let v0 = pb + rb * tri[0];
                let v1 = pb + rb * tri[1];
                let v2 = pb + rb * tri[2];
                let q = closest_point_on_triangle(pa, v0, v1, v2);
                let delta = pa - q;
                let dist = delta.length();
                if dist < r {
                    let pen = r - dist;
                    if best.as_ref().map_or(true, |b| pen > b.2) {
                        // Normal from sphere A toward mesh B is `-outward_from_mesh`
                        let outward = if dist > 1e-6 {
                            delta / dist
                        } else {
                            (v1 - v0).cross(v2 - v0).normalize_or_zero()
                        };
                        best = Some((q, -outward, pen));
                    }
                }
            }
            best
        }
        (JoltShape::TriangleMesh { .. }, JoltShape::Sphere { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::Capsule {
                half_height,
                radius,
            },
            JoltShape::TriangleMesh { .. },
        ) => {
            let axis = (ra * Vec3::Y) * *half_height;
            let mut best: Option<(Vec3, Vec3, f32)> = None;
            for sp in [pa - axis, pa, pa + axis] {
                if let Some((pt, n, pen)) = collide_shapes(
                    &JoltShape::Sphere { radius: *radius },
                    sp,
                    Quat::IDENTITY,
                    sb,
                    pb,
                    rb,
                ) {
                    if best.as_ref().map_or(true, |b| pen > b.2) {
                        best = Some((pt, n, pen));
                    }
                }
            }
            best
        }
        (JoltShape::TriangleMesh { .. }, JoltShape::Capsule { .. }) => {
            collide_shapes(sb, pb, rb, sa, pa, ra).map(|(pt, n, pen)| (pt, -n, pen))
        }
        (
            JoltShape::TriangleMesh {
                aabb_min: mn_a,
                aabb_max: mx_a,
                ..
            },
            other,
        ) => {
            let he = ((*mx_a - *mn_a) * 0.5).max(Vec3::splat(1e-3));
            let center = (*mn_a + *mx_a) * 0.5;
            collide_shapes(
                &JoltShape::Box { half_extents: he },
                pa + ra * center,
                ra,
                other,
                pb,
                rb,
            )
        }
        (
            other,
            JoltShape::TriangleMesh {
                aabb_min: mn_b,
                aabb_max: mx_b,
                ..
            },
        ) => {
            let he = ((*mx_b - *mn_b) * 0.5).max(Vec3::splat(1e-3));
            let center = (*mn_b + *mx_b) * 0.5;
            collide_shapes(
                other,
                pa,
                ra,
                &JoltShape::Box { half_extents: he },
                pb + rb * center,
                rb,
            )
        }
    }
}

fn collide_plane_with_shape(
    plane_n: Vec3,
    offset: f32,
    shape: &JoltShape,
    pos: Vec3,
    rot: Quat,
) -> Option<(Vec3, Vec3, f32)> {
    match shape {
        JoltShape::Sphere { radius } => {
            let radius = *radius;
            let signed = pos.dot(plane_n) - offset;
            let pen = radius - signed;
            if pen > 0.0 {
                let pt = pos - plane_n * (radius - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::Capsule {
            half_height,
            radius,
        } => {
            let radius = *radius;
            let axis = (rot * Vec3::Y) * *half_height;
            let a = pos + axis;
            let b = pos - axis;
            let da = a.dot(plane_n) - offset;
            let db = b.dot(plane_n) - offset;
            let (deepest, d_min) = if da <= db { (a, da) } else { (b, db) };
            let pen = radius - d_min;
            if pen > 0.0 {
                let pt = deepest - plane_n * (radius - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::Box { half_extents } => {
            let half_extents = *half_extents;
            let m = Mat3::from_quat(rot);
            let r_eff = m.x_axis.dot(plane_n).abs() * half_extents.x
                + m.y_axis.dot(plane_n).abs() * half_extents.y
                + m.z_axis.dot(plane_n).abs() * half_extents.z;
            let signed = pos.dot(plane_n) - offset;
            let pen = r_eff - signed;
            if pen > 0.0 {
                let pt = pos - plane_n * (r_eff - pen * 0.5);
                Some((pt, plane_n, pen))
            } else {
                None
            }
        }
        JoltShape::TriangleMesh {
            aabb_min, aabb_max, ..
        } => {
            let he = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
            let center = (*aabb_min + *aabb_max) * 0.5;
            collide_plane_with_shape(
                plane_n,
                offset,
                &JoltShape::Box { half_extents: he },
                pos + rot * center,
                rot,
            )
        }
        JoltShape::Plane { .. } => None,
    }
}
