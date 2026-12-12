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
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Point {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Distance {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        min_dist: f32,
        max_dist: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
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
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    SwingTwist {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        max_swing_rad: f32,
        max_twist_rad: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Spring {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        rest_length: f32,
        stiffness: f32,
        damping: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Universal (Hinge2): two hinge axes through the anchor.
    Universal {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        axis2_a: Vec3,
        axis2_b: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Slider: translation only along the axis, rotation locked.
    Slider {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        limit_min: f32,
        limit_max: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Piston: slider + motor drive along the axis.
    Piston {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        limit_min: f32,
        limit_max: f32,
        motor_speed: f32,
        motor_max_force: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Motor: hinge with angular velocity drive.
    Motor {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        target_speed: f32,
        max_impulse: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Generic 6DOF: per-axis linear/angular limits + velocity drives.
    Generic6Dof {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        linear_min: Vec3,
        linear_max: Vec3,
        angular_min: Vec3,
        angular_max: Vec3,
        linear_drive_velocity: Vec3,
        angular_drive_velocity: Vec3,
        drive_max_force: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    /// K-SIM9 Generic 6DOF Spring (Type2): spring-damper to rest pose per axis.
    Generic6DofSpring {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        linear_stiffness: Vec3,
        linear_damping: Vec3,
        angular_stiffness: Vec3,
        angular_damping: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
}

/// (break_threshold, disable_linked_collisions, override_iterations).
pub fn constraint_meta(jc: &JoltConstraint) -> (f32, bool, u32) {
    macro_rules! meta {
        ($t:expr) => {
            ($t.break_threshold, $t.disable_linked_collisions, $t.override_iterations)
        };
    }
    match jc {
        JoltConstraint::Fixed { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Point { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Distance { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Hinge { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::SwingTwist { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Spring { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Universal { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Slider { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Piston { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Motor { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Generic6Dof { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Generic6DofSpring { break_threshold, disable_linked_collisions, override_iterations, .. } => {
            (*break_threshold, *disable_linked_collisions, *override_iterations)
        }
    }
}

/// (body_a, body_b) of any constraint variant.
pub fn constraint_bodies(jc: &JoltConstraint) -> (JoltBodyId, JoltBodyId) {
    match jc {
        JoltConstraint::Fixed { body_a, body_b, .. }
        | JoltConstraint::Point { body_a, body_b, .. }
        | JoltConstraint::Distance { body_a, body_b, .. }
        | JoltConstraint::Hinge { body_a, body_b, .. }
        | JoltConstraint::SwingTwist { body_a, body_b, .. }
        | JoltConstraint::Spring { body_a, body_b, .. }
        | JoltConstraint::Universal { body_a, body_b, .. }
        | JoltConstraint::Slider { body_a, body_b, .. }
        | JoltConstraint::Piston { body_a, body_b, .. }
        | JoltConstraint::Motor { body_a, body_b, .. }
        | JoltConstraint::Generic6Dof { body_a, body_b, .. }
        | JoltConstraint::Generic6DofSpring { body_a, body_b, .. } => (*body_a, *body_b),
    }
}

fn point_velocity_solve(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    id_a: JoltBodyId,
    id_b: JoltBodyId,
    anchor_a: Vec3,
    anchor_b: Vec3,
    dt: f32,
    baumgarte: f32,
) {
    let (ba_pos, ba_rot, ba_v, ba_w, ba_im, ba_ii) = {
        let b = &bodies[&id_a];
        (b.position, b.rotation, b.linear_velocity, b.angular_velocity, b.inv_mass, b.world_inv_inertia())
    };
    let (bb_pos, bb_rot, bb_v, bb_w, bb_im, bb_ii) = {
        let b = &bodies[&id_b];
        (b.position, b.rotation, b.linear_velocity, b.angular_velocity, b.inv_mass, b.world_inv_inertia())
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
        m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length())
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

pub(super) fn solve_joint_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    jc: &JoltConstraint,
    dt: f32,
    baumgarte: f32,
) {
    // K-SIM9 dedicated velocity solvers for the new constraint types.
    match jc {
        JoltConstraint::Universal { body_a, body_b, anchor_a, anchor_b, axis_a, axis2_a, .. } => {
            point_velocity_solve(bodies, *body_a, *body_b, *anchor_a, *anchor_b, dt, baumgarte);
            // Forbid relative angular velocity about cross(axis1, axis2).
            let (ra, rb) = (bodies[body_a].rotation, bodies[body_b].rotation);
            let ax1 = (ra * *axis_a).normalize_or_zero();
            let ax2 = (ra * *axis2_a).normalize_or_zero();
            let forbidden = ax1.cross(ax2).normalize_or_zero();
            if forbidden.length_squared() > 0.5 {
                let rel = bodies[body_b].angular_velocity - bodies[body_a].angular_velocity;
                let comp = rel.dot(forbidden);
                let im_a = bodies[body_a].inv_mass;
                let im_b = bodies[body_b].inv_mass;
                let sum = im_a + im_b;
                if sum > 1e-8 {
                    let imp = forbidden * (-comp / sum);
                    if im_a > 0.0 {
                        bodies.get_mut(body_a).unwrap().angular_velocity -= imp * im_a * 10.0;
                    }
                    if im_b > 0.0 {
                        bodies.get_mut(body_b).unwrap().angular_velocity += imp * im_b * 10.0;
                    }
                }
            }
            let _ = rb;
            return;
        }
        JoltConstraint::Motor { body_a, body_b, anchor_a, anchor_b, axis_a, target_speed, max_impulse, .. } => {
            point_velocity_solve(bodies, *body_a, *body_b, *anchor_a, *anchor_b, dt, baumgarte);
            let axis_w = (bodies[body_a].rotation * *axis_a).normalize_or_zero();
            if axis_w.length_squared() > 0.5 {
                let rel = (bodies[body_b].angular_velocity - bodies[body_a].angular_velocity).dot(axis_w);
                let im_a = bodies[body_a].inv_mass;
                let im_b = bodies[body_b].inv_mass;
                let sum = im_a + im_b;
                if sum > 1e-8 {
                    let mut imp = (target_speed - rel) / sum;
                    if *max_impulse > 0.0 {
                        imp = imp.clamp(-*max_impulse, *max_impulse);
                    }
                    if im_a > 0.0 {
                        bodies.get_mut(body_a).unwrap().angular_velocity -= axis_w * imp * im_a;
                    }
                    if im_b > 0.0 {
                        bodies.get_mut(body_b).unwrap().angular_velocity += axis_w * imp * im_b;
                    }
                }
            }
            return;
        }
        JoltConstraint::Slider { body_a, body_b, anchor_a, anchor_b, axis_a, limit_min, limit_max, .. }
        | JoltConstraint::Piston { body_a, body_b, anchor_a, anchor_b, axis_a, limit_min, limit_max, .. } => {
            let is_piston = matches!(jc, JoltConstraint::Piston { .. });
            let (ra, pa) = (bodies[body_a].rotation, bodies[body_a].position);
            let (rb, pb) = (bodies[body_b].rotation, bodies[body_b].position);
            let axis_w = (ra * *axis_a).normalize_or_zero();
            if axis_w.length_squared() < 0.5 {
                return;
            }
            let wa = pa + ra * *anchor_a;
            let wb = pb + rb * *anchor_b;
            let disp = wb - wa;
            let axial = disp.dot(axis_w);
            let im_a = bodies[body_a].inv_mass;
            let im_b = bodies[body_b].inv_mass;
            let sum = im_a + im_b;
            if sum <= 1e-8 {
                return;
            }
            // Perpendicular relative velocity removal (slider constraint).
            let rva = bodies[body_a].linear_velocity + bodies[body_a].angular_velocity.cross(wa - pa);
            let rvb = bodies[body_b].linear_velocity + bodies[body_b].angular_velocity.cross(wb - pb);
            let rel = rvb - rva;
            let perp = rel - axis_w * rel.dot(axis_w);
            if im_a > 0.0 {
                bodies.get_mut(body_a).unwrap().linear_velocity += perp * (im_a / sum);
            }
            if im_b > 0.0 {
                bodies.get_mut(body_b).unwrap().linear_velocity -= perp * (im_b / sum);
            }
            // Axial limits.
            if axial < *limit_min || axial > *limit_max {
                let target = axial.clamp(*limit_min, *limit_max);
                let bias = (baumgarte / dt) * (axial - target);
                let jimp = -(rel.dot(axis_w) + bias) / sum;
                if im_a > 0.0 {
                    bodies.get_mut(body_a).unwrap().linear_velocity -= axis_w * jimp * im_a;
                }
                if im_b > 0.0 {
                    bodies.get_mut(body_b).unwrap().linear_velocity += axis_w * jimp * im_b;
                }
            }
            // Rotation lock: damp relative angular velocity.
            let rel_w = bodies[body_b].angular_velocity - bodies[body_a].angular_velocity;
            if im_a > 0.0 {
                bodies.get_mut(body_a).unwrap().angular_velocity += rel_w * (im_a / sum);
            }
            if im_b > 0.0 {
                bodies.get_mut(body_b).unwrap().angular_velocity -= rel_w * (im_b / sum);
            }
            if is_piston {
                if let JoltConstraint::Piston { motor_speed, motor_max_force, .. } = jc {
                    let rel_axial = rel.dot(axis_w);
                    let mut imp = (motor_speed - rel_axial) / sum;
                    if *motor_max_force > 0.0 {
                        imp = imp.clamp(-motor_max_force * dt, motor_max_force * dt);
                    }
                    if im_a > 0.0 {
                        bodies.get_mut(body_a).unwrap().linear_velocity -= axis_w * imp * im_a;
                    }
                    if im_b > 0.0 {
                        bodies.get_mut(body_b).unwrap().linear_velocity += axis_w * imp * im_b;
                    }
                }
            }
            return;
        }
        JoltConstraint::Generic6Dof { body_a, body_b, anchor_a, anchor_b, linear_min, linear_max, linear_drive_velocity, angular_drive_velocity, drive_max_force, .. } => {
            solve_generic6dof_velocity(
                bodies, body_a, body_b, *anchor_a, *anchor_b,
                *linear_min, *linear_max, *linear_drive_velocity, *angular_drive_velocity,
                *drive_max_force, dt, baumgarte,
            );
            return;
        }
        JoltConstraint::Generic6DofSpring { body_a, body_b, anchor_a, anchor_b, linear_stiffness, linear_damping, angular_stiffness, angular_damping, .. } => {
            solve_generic6dof_spring_velocity(
                bodies, body_a, body_b, *anchor_a, *anchor_b,
                *linear_stiffness, *linear_damping, *angular_stiffness, *angular_damping, dt,
            );
            return;
        }
        _ => {}
    }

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
            ..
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
        }
        | JoltConstraint::Universal {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Motor {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Slider {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Piston {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Generic6Dof {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
        }
        | JoltConstraint::Generic6DofSpring {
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
            ..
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

#[allow(clippy::too_many_arguments)]
fn solve_generic6dof_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    body_a: &JoltBodyId,
    body_b: &JoltBodyId,
    anchor_a: Vec3,
    anchor_b: Vec3,
    linear_min: Vec3,
    linear_max: Vec3,
    linear_drive_velocity: Vec3,
    angular_drive_velocity: Vec3,
    drive_max_force: f32,
    dt: f32,
    baumgarte: f32,
) {
    let (ra, pa) = (bodies[body_a].rotation, bodies[body_a].position);
    let (rb, pb) = (bodies[body_b].rotation, bodies[body_b].position);
    let wa = pa + ra * anchor_a;
    let wb = pb + rb * anchor_b;
    let disp_local = ra.inverse() * (wb - wa);
    let rva = bodies[body_a].linear_velocity + bodies[body_a].angular_velocity.cross(wa - pa);
    let rvb = bodies[body_b].linear_velocity + bodies[body_b].angular_velocity.cross(wb - pb);
    let rel_local = ra.inverse() * (rvb - rva);
    let rel_ang_local = ra.inverse() * (bodies[body_b].angular_velocity - bodies[body_a].angular_velocity);
    let im_a = bodies[body_a].inv_mass;
    let im_b = bodies[body_b].inv_mass;
    let sum = im_a + im_b;
    if sum <= 1e-8 {
        return;
    }
    let axes = [
        ra * Vec3::X,
        ra * Vec3::Y,
        ra * Vec3::Z,
    ];
    let apply_impulse = |bodies: &mut BTreeMap<JoltBodyId, JoltBody>, axis_world: Vec3, scalar: f32, msg: bool| {
        let _ = msg;
        if im_a > 0.0 {
            bodies.get_mut(&body_a).unwrap().linear_velocity -= axis_world * scalar * im_a;
        }
        if im_b > 0.0 {
            bodies.get_mut(&body_b).unwrap().linear_velocity += axis_world * scalar * im_b;
        }
    };
    for i in 0..3 {
        let axis = axes[i].normalize_or_zero();
        if axis.length_squared() < 0.5 {
            continue;
        }
        let disp_i = [disp_local.x, disp_local.y, disp_local.z][i];
        let lo = [linear_min.x, linear_min.y, linear_min.z][i];
        let hi = [linear_max.x, linear_max.y, linear_max.z][i];
        let rel_i = [rel_local.x, rel_local.y, rel_local.z][i];
        let mut desired = linear_drive_velocity.to_array()[i];
        if disp_i < lo || disp_i > hi {
            let target = disp_i.clamp(lo, hi);
            desired = -(baumgarte / dt) * (disp_i - target);
        }
        let mut imp = (desired - rel_i) / sum;
        if drive_max_force > 0.0 && disp_i >= lo && disp_i <= hi {
            imp = imp.clamp(-drive_max_force * dt, drive_max_force * dt);
        }
        apply_impulse(bodies, axis, imp, false);
    }
    // Angular drives toward target relative angular velocities (per axis).
    for i in 0..3 {
        let axis = axes[i].normalize_or_zero();
        if axis.length_squared() < 0.5 {
            continue;
        }
        let rel_i = [rel_ang_local.x, rel_ang_local.y, rel_ang_local.z][i];
        let target = angular_drive_velocity.to_array()[i];
        let mut imp = (target - rel_i) / sum;
        if drive_max_force > 0.0 {
            imp = imp.clamp(-drive_max_force * dt, drive_max_force * dt);
        }
        if im_a > 0.0 {
            bodies.get_mut(&body_a).unwrap().angular_velocity -= axis * imp * im_a;
        }
        if im_b > 0.0 {
            bodies.get_mut(&body_b).unwrap().angular_velocity += axis * imp * im_b;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_generic6dof_spring_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    body_a: &JoltBodyId,
    body_b: &JoltBodyId,
    anchor_a: Vec3,
    anchor_b: Vec3,
    linear_stiffness: Vec3,
    linear_damping: Vec3,
    angular_stiffness: Vec3,
    angular_damping: Vec3,
    dt: f32,
) {
    let (ra, pa) = (bodies[body_a].rotation, bodies[body_a].position);
    let (rb, pb) = (bodies[body_b].rotation, bodies[body_b].position);
    let wa = pa + ra * anchor_a;
    let wb = pb + rb * anchor_b;
    let disp = wb - wa;
    let rva = bodies[body_a].linear_velocity + bodies[body_a].angular_velocity.cross(wa - pa);
    let rvb = bodies[body_b].linear_velocity + bodies[body_b].angular_velocity.cross(wb - pb);
    let rel = rvb - rva;
    let im_a = bodies[body_a].inv_mass;
    let im_b = bodies[body_b].inv_mass;
    let sum = im_a + im_b;
    if sum <= 1e-8 {
        return;
    }
    // Per-axis spring impulse in body_a frame.
    let axes = [ra * Vec3::X, ra * Vec3::Y, ra * Vec3::Z];
    for i in 0..3 {
        let axis = axes[i].normalize_or_zero();
        if axis.length_squared() < 0.5 {
            continue;
        }
        let x = disp.dot(axis);
        let v = rel.dot(axis);
        let k = linear_stiffness.to_array()[i];
        let c = linear_damping.to_array()[i];
        let imp = (-k * x - c * v) * dt / sum;
        if im_a > 0.0 {
            bodies.get_mut(&body_a).unwrap().linear_velocity -= axis * imp * im_a;
        }
        if im_b > 0.0 {
            bodies.get_mut(&body_b).unwrap().linear_velocity += axis * imp * im_b;
        }
        // Angular spring toward identity relative rotation about this axis.
        let rel_q = (ra.inverse() * rb).normalize();
        let (ax, ang) = rel_q.to_axis_angle();
        let ang_i = if ax.dot(axis) >= 0.0 { ang } else { -ang };
        let rel_w = (bodies[body_b].angular_velocity - bodies[body_a].angular_velocity).dot(axis);
        let ka = angular_stiffness.to_array()[i];
        let ca = angular_damping.to_array()[i];
        let aimp = (-ka * ang_i - ca * rel_w) * dt / sum;
        if im_a > 0.0 {
            bodies.get_mut(&body_a).unwrap().angular_velocity -= axis * aimp * im_a;
        }
        if im_b > 0.0 {
            bodies.get_mut(&body_b).unwrap().angular_velocity += axis * aimp * im_b;
        }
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
            ..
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
        JoltConstraint::Universal { body_a, body_b, anchor_a, anchor_b, axis_a, axis_b, .. } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
            if bodies[&body_b].inv_mass > 0.0 {
                let wa = (bodies[&body_a].rotation * axis_a).normalize_or_zero();
                let wb = (bodies[&body_b].rotation * axis_b).normalize_or_zero();
                if wa.length_squared() > 0.5 && wb.length_squared() > 0.5 {
                    let align = Quat::from_rotation_arc(wb, wa);
                    bodies.get_mut(&body_b).unwrap().rotation =
                        (align * bodies[&body_b].rotation).normalize();
                }
            }
        }
        JoltConstraint::Motor { body_a, body_b, anchor_a, anchor_b, .. } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
        }
        JoltConstraint::Slider { body_a, body_b, anchor_a, anchor_b, axis_a, limit_min, limit_max, .. }
        | JoltConstraint::Piston { body_a, body_b, anchor_a, anchor_b, axis_a, limit_min, limit_max, .. } => {
            let (ra, pa) = (bodies[&body_a].rotation, bodies[&body_a].position);
            let (rb, pb) = (bodies[&body_b].rotation, bodies[&body_b].position);
            let axis_w = (ra * axis_a).normalize_or_zero();
            if axis_w.length_squared() > 0.5 {
                let wa = pa + ra * anchor_a;
                let wb = pb + rb * anchor_b;
                let disp = wb - wa;
                let axial = disp.dot(axis_w).clamp(limit_min, limit_max);
                let target_b_anchor = wa + axis_w * axial;
                let corr = target_b_anchor - wb;
                let im_a = bodies[&body_a].inv_mass;
                let im_b = bodies[&body_b].inv_mass;
                let sum = im_a + im_b;
                if sum > 1e-8 {
                    if im_a > 0.0 {
                        bodies.get_mut(&body_a).unwrap().position -= corr * (im_a / sum);
                    }
                    if im_b > 0.0 {
                        bodies.get_mut(&body_b).unwrap().position += corr * (im_b / sum);
                    }
                }
            }
        }
        JoltConstraint::Generic6Dof { body_a, body_b, anchor_a, anchor_b, linear_min, linear_max, angular_min, angular_max, .. } => {
            let (ra, pa) = (bodies[&body_a].rotation, bodies[&body_a].position);
            let (rb, pb) = (bodies[&body_b].rotation, bodies[&body_b].position);
            let wa = pa + ra * anchor_a;
            let wb = pb + rb * anchor_b;
            let disp_local = ra.inverse() * (wb - wa);
            let clamped = Vec3::new(
                disp_local.x.clamp(linear_min.x, linear_max.x),
                disp_local.y.clamp(linear_min.y, linear_max.y),
                disp_local.z.clamp(linear_min.z, linear_max.z),
            );
            if clamped != disp_local {
                let target_wb = wa + ra * clamped;
                let corr = target_wb - wb;
                let im_a = bodies[&body_a].inv_mass;
                let im_b = bodies[&body_b].inv_mass;
                let sum = im_a + im_b;
                if sum > 1e-8 {
                    if im_a > 0.0 {
                        bodies.get_mut(&body_a).unwrap().position -= corr * (im_a / sum);
                    }
                    if im_b > 0.0 {
                        bodies.get_mut(&body_b).unwrap().position += corr * (im_b / sum);
                    }
                }
            }
            // Angular per-axis clamp (axis-angle decomposition, documented approx).
            if bodies[&body_b].inv_mass > 0.0 {
                let rel = (ra.inverse() * rb).normalize();
                let (ax, ang) = rel.to_axis_angle();
                let signed = [
                    if ax.x >= 0.0 { ang } else { -ang },
                    if ax.y >= 0.0 { ang } else { -ang },
                    if ax.z >= 0.0 { ang } else { -ang },
                ];
                let mins = [angular_min.x, angular_min.y, angular_min.z];
                let maxs = [angular_max.x, angular_max.y, angular_max.z];
                let mut clamped_rel = Quat::IDENTITY;
                for i in 0..3 {
                    let c = signed[i].clamp(mins[i], maxs[i]);
                    let axis = [Vec3::X, Vec3::Y, Vec3::Z][i];
                    clamped_rel *= Quat::from_axis_angle(axis, c);
                }
                let target = (ra * clamped_rel).normalize();
                bodies.get_mut(&body_b).unwrap().rotation =
                    bodies[&body_b].rotation.slerp(target, 0.5).normalize();
            }
        }
        JoltConstraint::Generic6DofSpring { body_a, body_b, anchor_a, anchor_b, .. } => {
            project_anchor_pair(bodies, body_a, body_b, anchor_a, anchor_b);
        }
        JoltConstraint::Point {
            body_a,
            body_b,
            anchor_a,
            anchor_b,
            ..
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
            ..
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
            ..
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
            ..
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
