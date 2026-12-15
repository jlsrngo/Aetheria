//! Contact manifold data and sequential-impulse contact solvers.
use super::body::JoltBody;
use super::types::JoltBodyId;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Narrowphase contact manifold produced per step (`normal` points from body A toward body B).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltContactManifold {
    pub body_a: JoltBodyId,
    pub body_b: JoltBodyId,
    pub label_a: String,
    pub label_b: String,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
    pub friction: f32,
    pub restitution: f32,
    pub normal_impulse: f32,
}

pub(super) fn solve_contact_velocity(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    c: &mut JoltContactManifold,
    rest_bias: f32,
) {
    let (ba_pos, ba_v, ba_w, ba_im, ba_ii) = {
        let b = &bodies[&c.body_a];
        (
            b.position,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let (bb_pos, bb_v, bb_w, bb_im, bb_ii) = {
        let b = &bodies[&c.body_b];
        (
            b.position,
            b.linear_velocity,
            b.angular_velocity,
            b.inv_mass,
            b.world_inv_inertia(),
        )
    };
    let ra = c.point - ba_pos;
    let rb = c.point - bb_pos;
    let va = ba_v + ba_w.cross(ra);
    let vb = bb_v + bb_w.cross(rb);
    let rv = vb - va;
    let vn = rv.dot(c.normal);

    let ra_cn = ra.cross(c.normal);
    let rb_cn = rb.cross(c.normal);
    let k_n = ba_im + bb_im + (ba_ii * ra_cn).dot(ra_cn) + (bb_ii * rb_cn).dot(rb_cn);
    if k_n <= 1e-8 {
        return;
    }

    // Split-impulse contact solver: `solve_contact_position` resolves geometric overlap in position
    // space without injecting Baumgarte launch velocity into initially penetrating resting bodies.
    let dj = (-(vn) + rest_bias) / k_n;
    let old_j = c.normal_impulse;
    c.normal_impulse = (old_j + dj).max(0.0);
    let applied_j = c.normal_impulse - old_j;
    let p_n = c.normal * applied_j;

    // Coulomb friction impulse
    let vt = rv - c.normal * vn;
    let vt_len = vt.length();
    let p_t = if vt_len > 1e-5 {
        let t_dir = vt / vt_len;
        let ra_ct = ra.cross(t_dir);
        let rb_ct = rb.cross(t_dir);
        let k_t = ba_im + bb_im + (ba_ii * ra_ct).dot(ra_ct) + (bb_ii * rb_ct).dot(rb_ct);
        let jt = (-vt_len / k_t.max(1e-6)).clamp(
            -c.friction * c.normal_impulse,
            c.friction * c.normal_impulse,
        );
        t_dir * jt
    } else {
        Vec3::ZERO
    };
    let total_p = p_n + p_t;

    if let Some(a) = bodies.get_mut(&c.body_a) {
        if a.inv_mass > 0.0 {
            a.linear_velocity -= total_p * a.inv_mass;
            a.angular_velocity -= ba_ii * ra.cross(total_p);
        }
    }
    if let Some(b) = bodies.get_mut(&c.body_b) {
        if b.inv_mass > 0.0 {
            b.linear_velocity += total_p * b.inv_mass;
            b.angular_velocity += bb_ii * rb.cross(total_p);
        }
    }
}

pub(super) fn solve_contact_position(
    bodies: &mut BTreeMap<JoltBodyId, JoltBody>,
    c: &mut JoltContactManifold,
    dt: f32,
    slop: f32,
) {
    let im_a = bodies[&c.body_a].inv_mass;
    let im_b = bodies[&c.body_b].inv_mass;
    let sum_im = im_a + im_b;
    if sum_im <= 1e-8 {
        return;
    }
    // Bound positional recovery rate (<= 2.0 m/s equivalent) and consume solved penetration
    // across `position_steps` so multiple iterations cannot overshoot past contact surface.
    let max_step_corr = (2.0 * dt.max(1e-4)).max(0.0);
    let applied = ((c.penetration - slop).max(0.0) * 0.45).min(max_step_corr);
    if applied <= 0.0 {
        return;
    }
    c.penetration = (c.penetration - applied).max(0.0);
    let corr = applied / sum_im;
    if im_a > 0.0 {
        bodies.get_mut(&c.body_a).unwrap().position -= c.normal * (corr * im_a);
    }
    if im_b > 0.0 {
        bodies.get_mut(&c.body_b).unwrap().position += c.normal * (corr * im_b);
    }
}
