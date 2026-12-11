//! Joint constraint data and velocity/position joint solvers.
use super::body::JoltBody;
use super::types::JoltBodyId;
use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Joint constraints mirroring `JPH::TwoBodyConstraint`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JoltConstraint {
    Fixed {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rel_rot: Quat,
    },
    Point {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
    },
    Distance {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        min_dist: f32,
        max_dist: f32,
    },
    Hinge {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        min_angle_rad: f32,
        max_angle_rad: f32,
    },
    SwingTwist {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        max_swing_rad: f32,
        max_twist_rad: f32,
    },
    Spring {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        rest_length: f32,
        stiffness: f32,
        damping: f32,
    },
}

pub(super) fn solve_joint_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    jc: &JoltConstraint,
    dt: f32,
    baumgarte: f32,
) {
    let (id_a, id_b, anchor_a, anchor_b) = match *jc {
        JoltConstraint::Fixed {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Point {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
        }
        | JoltConstraint::Hinge {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::SwingTwist {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        } => (body_a, body_b, anchor_a, anchor_b),
        JoltConstraint::Spring { .. } => return,
        JoltConstraint::Distance {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            min_dist,
            max_dist,
        } => {
            let (pa, pb) = (
                bodies[&body_a].position + bodies[&body_a].rotation * anchor_a,
                bodies[&body_b].position + bodies[&body_b].rotation * anchor_b,
            );
            let d = pb - pa;
            let len = d.length();
            if len >= min_dist && len <= max_dist {
                return;
            }
            let target = len.clamp(min_dist, max_dist);
            let n = if len > 1e-6 { d / len } else { Vec3::Y };
            let im_a = bodies[&body_a].inv_mass;
            let im_b = bodies[&body_b].inv_mass;
            let sum_im = im_a + im_b;
            if sum_im <= 1e-8 {
                return;
            }
            let rv = bodies[&body_b].linear_velocity - bodies[&body_a].linear_velocity;
            let bias = (baumgarte / dt) * (len - target);
            let j = -(rv.dot(n) + bias) / sum_im;
            if im_a > 0.0 {
                bodies.get_mut(&body_a).unwrap().linear_velocity -= n * (j * im_a);
            }
            if im_b > 0.0 {
                bodies.get_mut(&body_b).unwrap().linear_velocity += n * (j * im_b);
            }
            return;
        }
    };

    let (ba_pos, ba_rot, ba_v, ba_w, ba_im, ba_ii) = {
        let b = &bodies[&id_a];
        (
            b.position,
            b.rotation,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let (bb_pos, bb_rot, bb_v, bb_w, bb_im, bb_ii) = {
        let b = &bodies[&id_b];
        (
            b.position,
            b.rotation,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let ra = ba_rot * anchor_a;
    let rb = bb_rot * anchor_b;
    let err = (bb_pos + rb) - (ba_pos + ra);
    let rv = (bb_v + bb_w.cross(rb)) - (ba_v + ba_w.cross(ra));
    let sum_im = ba_im + bb_im;
    if sum_im <= 1e-8 {
        return;
    }
    let max_ii = |m: Mat3| -> f32 {
        m.x_axis
            .length()
            .max(m.y_axis.length())
            .max(m.z_axis.length())
    };
    let ang_term =
        0.25 * (max_ii(ba_ii) * ra.length_squared() + max_ii(bb_ii) * rb.length_squared());
    let k_eff = (sum_im + ang_term).max(1e-6);
    let j = -(rv + err * (baumgarte / dt)) / k_eff;
    if !j.is_finite() {
        return;
    }
    if ba_im > 0.0 {
        let a = bodies.get_mut(&id_a).unwrap();
        a.linear_velocity -= j * ba_im;
        a.angular_velocity -= ba_ii * ra.cross(j) * 0.25;
    }
    if bb_im > 0.0 {
        let b = bodies.get_mut(&id_b).unwrap();
        b.linear_velocity += j * bb_im;
        b.angular_velocity += bb_ii * rb.cross(j) * 0.25;
    }
}

pub(super) fn solve_joint_position(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    jc: &JoltConstraint,
) {
    match *jc {
        JoltConstraint::Fixed {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            rel_rot,
        } => {
            let (pa, ra, va) = {
                let a = &bodies[&body_a];
                (a.position, a.rotation, a.linear_velocity)
            };
            if bodies[&body_b].inv_mass > 0.0 {
                let target_rot = (ra * rel_rot).normalize();
                let target_pos = pa + ra * anchor_a - target_rot * anchor_b;
                let b = bodies.get_mut(&body_b).unwrap();
                b.position = target_pos;
                b.rotation = target_rot;
                b.linear_velocity = va;
            }
        }
        JoltConstraint::Spring { .. } => {}
        JoltConstraint::Point {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
        }
        JoltConstraint::Distance {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            min_dist,
            max_dist,
        } => {
            let pa = bodies[&body_a].position + bodies[&body_a].rotation * anchor_a;
            let pb = bodies[&body_b].position + bodies[&body_b].rotation * anchor_b;
            let d = pb - pa;
            let len = d.length();
            if len >= min_dist && len <= max_dist {
                return;
            }
            let target = len.clamp(min_dist, max_dist);
            let n = if len > 1e-6 { d / len } else { Vec3::Y };
            let im_a = bodies[&body_a].inv_mass;
            let im_b = bodies[&body_b].inv_mass;
            let sum_im = im_a + im_b;
            if sum_im <= 1e-8 {
                return;
            }
            let corr = (len - target) / sum_im;
            if im_a > 0.0 {
                bodies.get_mut(&body_a).unwrap().position += n * (corr * im_a);
            }
            if im_b > 0.0 {
                bodies.get_mut(&body_b).unwrap().position -= n * (corr * im_b);
            }
        }
        JoltConstraint::Hinge {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            axis_a,
            axis_b,
            min_angle_rad,
            max_angle_rad,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            if bodies[&body_b].inv_mass > 0.0 {
                let wa = (bodies[&body_a].rotation * axis_a).normalize_or_zero();
                let wb = (bodies[&body_b].rotation * axis_b).normalize_or_zero();
                if wa.length_squared() > 0.5 && wb.length_squared() > 0.5 {
                    let align = Quat::from_rotation_arc(wb, wa);
                    let aligned_b = (align * bodies[&body_b].rotation).normalize();
                    let rel = bodies[&body_a].rotation.inverse() * aligned_b;
                    let (ax, ang) = rel.to_axis_angle();
                    let signed = if ax.dot(axis_a.normalize_or_zero()) >= 0.0 {
                        ang
                    } else {
                        -ang
                    };
                    let clamped = signed.clamp(min_angle_rad, max_angle_rad);
                    let final_b = bodies[&body_a].rotation
                        * Quat::from_axis_angle(axis_a.normalize_or_zero(), clamped);
                    bodies.get_mut(&body_b).unwrap().rotation =
                        bodies[&body_b].rotation.slerp(final_b, 0.5).normalize();
                }
            }
        }
        JoltConstraint::SwingTwist {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            max_swing_rad,
            max_twist_rad,
        } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            if bodies[&body_b].inv_mass > 0.0 {
                let rel =
                    (bodies[&body_a].rotation.inverse() * bodies[&body_b].rotation).normalize();
                let (ax, ang) = rel.to_axis_angle();
                let max_ang = max_swing_rad.max(max_twist_rad).max(0.05);
                if ang.is_finite() && ang > max_ang && ax.is_finite() && ax.length_squared() > 0.5 {
                    let clamped =
                        bodies[&body_a].rotation * Quat::from_axis_angle(ax.normalize(), max_ang);
                    if clamped.is_finite() && clamped.length_squared() > 1e-8 {
                        bodies.get_mut(&body_b).unwrap().rotation = clamped.normalize();
                    }
                }
            }
        }
    }
}

pub(super) fn project_anchor_pair(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    body_a: JoltBodyId,
    body_b: JoltBodyId,
    anchor_a: Vec3,
    anchor_b: Vec3,
) {
    let im_a = bodies[&body_a].inv_mass;
    let im_b = bodies[&body_b].inv_mass;
    let sum_im = im_a + im_b;
    if sum_im <= 1e-8 {
        return;
    }
    let pa = bodies[&body_a].position + bodies[&body_a].rotation * anchor_a;
    let pb = bodies[&body_b].position + bodies[&body_b].rotation * anchor_b;
    let err = pb - pa;
    if err.length_squared() < 1e-10 {
        return;
    }
    if im_a > 0.0 {
        bodies.get_mut(&body_a).unwrap().position += err * (im_a / sum_im);
    }
    if im_b > 0.0 {
        bodies.get_mut(&body_b).unwrap().position -= err * (im_b / sum_im);
    }
}
