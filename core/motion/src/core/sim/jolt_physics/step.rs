//! Fixed-timestep simulation step: integration, broadphase, contact generation, and solving.
use super::collision::collide_shapes;
use super::contact::{solve_contact_position, solve_contact_velocity, JoltContactManifold};
use super::joint::{solve_joint_position, solve_joint_velocity, JoltConstraint};
use super::math::aabb_overlaps;
use super::system::JoltPhysicsSystem;
use super::types::{BroadPhaseLayer, JoltBodyId, MotionType};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;

impl JoltPhysicsSystem {
    /// Executes one deterministic fixed-timestep `Update(dt)` mirroring `JPH::PhysicsSystem::Update`.
    pub fn update(&mut self, dt: f32) -> &[JoltContactManifold] {
        let dt = dt.clamp(1e-4, 0.05);

        // 0. Apply Hooke's-law Spring constraints with velocity damping
        let spring_forces: Vec<(JoltBodyId, JoltBodyId, Vec3)> = self
            .constraints
            .iter()
            .filter_map(|c| match *c {
                JoltConstraint::Spring {
                    body_a,
                    body_b,
                    rest_length,
                    stiffness,
                    damping,
                } => {
                    let ba = self.bodies.get(&body_a)?;
                    let bb = self.bodies.get(&body_b)?;
                    let delta = bb.position - ba.position;
                    let dist = delta.length().max(1e-6);
                    let dir = delta / dist;
                    let stretch = dist - rest_length;
                    let rel_vel = (bb.linear_velocity - ba.linear_velocity).dot(dir);
                    let f_mag = stiffness * stretch + damping * rel_vel;
                    Some((body_a, body_b, dir * f_mag))
                }
                _ => None,
            })
            .collect();
        for (a_id, b_id, f) in spring_forces {
            if let Some(ba) = self.bodies.get_mut(&a_id) {
                if ba.motion_type == MotionType::Dynamic {
                    ba.force += f;
                }
            }
            if let Some(bb) = self.bodies.get_mut(&b_id) {
                if bb.motion_type == MotionType::Dynamic {
                    bb.force -= f;
                }
            }
        }

        // 1. Integrate forces & damping on dynamic bodies
        for body in self.bodies.values_mut() {
            if body.motion_type == MotionType::Dynamic && body.inv_mass > 0.0 {
                let acc = self.gravity * body.gravity_factor + body.force * body.inv_mass;
                body.linear_velocity += acc * dt;
                body.linear_velocity *= (1.0 - body.linear_damping * dt).clamp(0.0, 1.0);

                let inv_i = body.world_inv_inertia();
                body.angular_velocity += (inv_i * body.torque) * dt;
                body.angular_velocity *= (1.0 - body.angular_damping * dt).clamp(0.0, 1.0);
            }
            body.force = Vec3::ZERO;
            body.torque = Vec3::ZERO;
        }

        // 2. Broadphase AABB pruning + narrowphase manifold generation
        let ids: Vec<JoltBodyId> = self.bodies.keys().copied().collect();
        let aabbs: Vec<(Vec3, Vec3)> = ids
            .iter()
            .map(|id| {
                let b = &self.bodies[id];
                b.shape.world_aabb(b.position, b.rotation)
            })
            .collect();

        // Build constraint-connected & shared-parent pair exclusion set (mirrors JPH::GroupFilterTable)
        // so articulated ragdoll/chain capsules never explode from internal joint overlap.
        let mut excluded_pairs: std::collections::BTreeSet<(JoltBodyId, JoltBodyId)> =
            std::collections::BTreeSet::new();
        let mut children_by_parent: BTreeMap<JoltBodyId, Vec<JoltBodyId>> = BTreeMap::new();
        for jc in &self.constraints {
            let (a, b) = match *jc {
                JoltConstraint::Fixed { body_a, body_b, .. }
                | JoltConstraint::Point { body_a, body_b, .. }
                | JoltConstraint::Distance { body_a, body_b, .. }
                | JoltConstraint::Hinge { body_a, body_b, .. }
                | JoltConstraint::SwingTwist { body_a, body_b, .. } => (body_a, body_b),
                JoltConstraint::Spring { .. } => continue,
            };
            let pair = if a < b { (a, b) } else { (b, a) };
            excluded_pairs.insert(pair);
            children_by_parent.entry(a).or_default().push(b);
        }
        for kids in children_by_parent.values() {
            for x in 0..kids.len() {
                for y in (x + 1)..kids.len() {
                    let (a, b) = (kids[x], kids[y]);
                    excluded_pairs.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }

        let mut contacts = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                let pair = if ids[i] < ids[j] {
                    (ids[i], ids[j])
                } else {
                    (ids[j], ids[i])
                };
                if excluded_pairs.contains(&pair) {
                    continue;
                }
                let ba = &self.bodies[&ids[i]];
                let bb = &self.bodies[&ids[j]];
                if ba.layer == BroadPhaseLayer::NonMoving && bb.layer == BroadPhaseLayer::NonMoving
                {
                    continue;
                }
                if ba.inv_mass == 0.0 && bb.inv_mass == 0.0 {
                    continue;
                }
                if !aabb_overlaps(aabbs[i], aabbs[j]) {
                    continue;
                }
                if let Some((point, normal, penetration)) = collide_shapes(
                    &ba.shape,
                    ba.position,
                    ba.rotation,
                    &bb.shape,
                    bb.position,
                    bb.rotation,
                ) {
                    contacts.push(JoltContactManifold {
                        body_a: ba.id,
                        body_b: bb.id,
                        label_a: ba.label.clone(),
                        label_b: bb.label.clone(),
                        point,
                        normal,
                        penetration,
                        friction: (ba.friction * bb.friction).sqrt(),
                        restitution: ba.restitution.max(bb.restitution),
                        normal_impulse: 0.0,
                    });
                }
            }
        }

        // 3. Sequential Impulse velocity solver (contacts + joint constraints)
        // Compute restitution velocity bias ONCE from pre-solve impact speed (exact JPH/Box2D PGS)
        // so later velocity iterations do not undo the elastic rebound impulse.
        let contact_rest_biases: Vec<f32> = contacts
            .iter()
            .map(|c| {
                let ba = &self.bodies[&c.body_a];
                let bb = &self.bodies[&c.body_b];
                let va = ba.linear_velocity + ba.angular_velocity.cross(c.point - ba.position);
                let vb = bb.linear_velocity + bb.angular_velocity.cross(c.point - bb.position);
                let vn0 = (vb - va).dot(c.normal);
                if vn0 < -0.5 {
                    -c.restitution * vn0
                } else {
                    0.0
                }
            })
            .collect();
        for _ in 0..self.velocity_steps.max(1) {
            for (ci, c) in contacts.iter_mut().enumerate() {
                solve_contact_velocity(
                    &mut self.bodies,
                    c,
                    dt,
                    self.baumgarte,
                    self.slop,
                    contact_rest_biases[ci],
                );
            }
            for jc in &self.constraints {
                solve_joint_velocity(&mut self.bodies, jc, dt, self.baumgarte);
            }
        }

        // 4. Integrate positions & orientations (with conservative speed caps for stiff chains)
        for body in self.bodies.values_mut() {
            if body.motion_type != MotionType::Static {
                let v_len = body.linear_velocity.length();
                if !v_len.is_finite() {
                    body.linear_velocity = Vec3::ZERO;
                } else if v_len > 30.0 {
                    body.linear_velocity *= 30.0 / v_len;
                }
                let w_len = body.angular_velocity.length();
                if !w_len.is_finite() {
                    body.angular_velocity = Vec3::ZERO;
                } else if w_len > 25.0 {
                    body.angular_velocity *= 25.0 / w_len;
                }
                body.position += body.linear_velocity * dt;
                let w = body.angular_velocity;
                let w_mag = w.length();
                if w_mag > 1e-6 {
                    let dq = Quat::from_axis_angle(w / w_mag, w_mag * dt);
                    let next_r = dq * body.rotation;
                    if next_r.is_finite() && next_r.length_squared() > 1e-8 {
                        body.rotation = next_r.normalize();
                    }
                }
            }
        }

        // 5. Positional projection (Baumgarte / NGS split impulse) to eliminate resting penetration
        for _ in 0..self.position_steps.max(1) {
            for c in &contacts {
                solve_contact_position(&mut self.bodies, c, self.slop);
            }
            for jc in &self.constraints {
                solve_joint_position(&mut self.bodies, jc);
            }
        }

        self.last_contacts = contacts;
        &self.last_contacts
    }
}
