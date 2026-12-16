//! Narrowphase collision dispatch backed by `parry3d::query::contact`.
use super::shape::JoltShape;
use glam::{Quat, Vec3};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::query::contact;

/// Returns `(contact_point, normal_from_a_to_b, penetration_depth)` when shapes intersect.
pub fn collide_shapes(
    sa: &JoltShape,
    pa: Vec3,
    ra: Quat,
    sb: &JoltShape,
    pb: Vec3,
    rb: Quat,
) -> Option<(Vec3, Vec3, f32)> {
    let (shape_a, off_a) = sa.to_shared_shape();
    let (shape_b, off_b) = sb.to_shared_shape();
    let ra_n = ra.normalize();
    let rb_n = rb.normalize();
    let wa = pa + ra_n * off_a;
    let wb = pb + rb_n * off_b;
    let iso_a = Pose::from_parts(
        Vector::new(wa.x, wa.y, wa.z),
        Rotation::from_xyzw(ra_n.x, ra_n.y, ra_n.z, ra_n.w),
    );
    let iso_b = Pose::from_parts(
        Vector::new(wb.x, wb.y, wb.z),
        Rotation::from_xyzw(rb_n.x, rb_n.y, rb_n.z, rb_n.w),
    );
    match contact(&iso_a, &*shape_a, &iso_b, &*shape_b, 0.0) {
        Ok(Some(c)) if c.dist < 0.0 => {
            let mid = (c.point1 + c.point2) * 0.5;
            let n = c.normal1;
            Some((
                Vec3::new(mid.x, mid.y, mid.z),
                Vec3::new(n.x, n.y, n.z).normalize_or_zero(),
                -c.dist,
            ))
        }
        _ => None,
    }
}
