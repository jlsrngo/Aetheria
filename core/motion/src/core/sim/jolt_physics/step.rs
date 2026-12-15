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
    /// Executes one deterministic `Update(dt)` mirroring `JPH::PhysicsSystem::Update`,
    /// splitting `dt` into at least `self.substeps` equal substeps so slow-FPS frames
    /// never suffer silent `dt` clamping or slow-motion drift (`MOT-03`).
    pub fn update(&mut self, dt: f32) -> &[JoltContactManifold] {
        if !dt.is_finite() || dt <= 0.0 {
            return &self.last_contacts;
        }
        let min_rate_steps = (dt * 60.0).ceil().max(1.0) as usize;
        let n = (self.substeps.max(1) as usize)
            .max(min_rate_steps)
            .min(240);
        let sub_dt = (dt / (n as f32)).max(1e-5);
        let mut step_contacts: Vec<JoltContactManifold> = Vec::new();
        for _ in 0..n {
            for c in self.step_single(sub_dt) {
                if let Some(existing) = step_contacts
                    .iter_mut()
                    .find(|m| m.body_a == c.body_a && m.body_b == c.body_b)
                {
                    *existing = c;
                } else {
                    step_contacts.push(c);
                }
            }
        }
        self.last_contacts = step_contacts;
        self.sim_time_s += dt;
        &self.last_contacts
    }

    fn step_single(&mut self, dt: f32) -> Vec<JoltContactManifold> {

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
                    ..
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

        // 1. Integrate forces & damping on dynamic bodies (K-SIM8: sleeping skipped)
        for body in self.bodies.values_mut() {
            if body.motion_type == MotionType::Dynamic && body.inv_mass > 0.0 && !body.sleeping {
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

        // K-SIM9 breakable check (impulse proxy) before solving.
        {
            let mut broken_idx: Vec<usize> = Vec::new();
            let mut events: Vec<super::system::BrokenConstraintEvent> = Vec::new();
            for (ci, jc) in self.constraints.iter().enumerate() {
                let (threshold, _, _) = super::joint::constraint_meta(jc);
                if threshold <= 0.0 {
                    continue;
                }
                let (a, b) = super::joint::constraint_bodies(jc);
                let (Some(ba), Some(bb)) = (self.bodies.get(&a), self.bodies.get(&b)) else {
                    continue;
                };
                let rel = (bb.linear_velocity + bb.angular_velocity.cross(bb.position - ba.position))
                    - ba.linear_velocity;
                let proxy = rel.length() * (ba.inv_mass + bb.inv_mass).max(0.0);
                if proxy > threshold {
                    broken_idx.push(ci);
                    events.push(super::system::BrokenConstraintEvent {
                        body_a: a,
                        body_b: b,
                        impulse: proxy,
                    });
                }
            }
            if !broken_idx.is_empty() {
                let broken_set: std::collections::BTreeSet<usize> = broken_idx.iter().copied().collect();
                self.constraints = self
                    .constraints
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !broken_set.contains(i))
                    .map(|(_, c)| c.clone())
                    .collect();
                self.broken_constraints.extend(events);
            }
        }

        // Build constraint-connected & shared-parent pair exclusion set (mirrors JPH::GroupFilterTable)
        // so articulated ragdoll/chain capsules never explode from internal joint overlap.
        // K-SIM9: exclusion only when the constraint disables linked collisions.
        let mut excluded_pairs: std::collections::BTreeSet<(JoltBodyId, JoltBodyId)> =
            std::collections::BTreeSet::new();
        let mut children_by_parent: BTreeMap<JoltBodyId, Vec<JoltBodyId>> = BTreeMap::new();
        for jc in &self.constraints {
            let (_, disable_linked, _) = super::joint::constraint_meta(jc);
            if matches!(jc, JoltConstraint::Spring { .. }) {
                continue;
            }
            let (a, b) = super::joint::constraint_bodies(jc);
            if !disable_linked {
                continue;
            }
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
                // K-SIM8 collision collections: both masks nonzero must intersect.
                if ba.collision_collections != 0
                    && bb.collision_collections != 0
                    && (ba.collision_collections & bb.collision_collections) == 0
                {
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
        // K-SIM8: moving bodies wake sleeping contact partners.
        let wake_ids: Vec<JoltBodyId> = contacts
            .iter()
            .filter_map(|c| {
                let ba = &self.bodies[&c.body_a];
                let bb = &self.bodies[&c.body_b];
                if ba.sleeping && !bb.sleeping && bb.linear_velocity.length() > bb.sleep_linear_threshold.max(0.05) {
                    Some(c.body_a)
                } else if bb.sleeping && !ba.sleeping && ba.linear_velocity.length() > ba.sleep_linear_threshold.max(0.05) {
                    Some(c.body_b)
                } else {
                    None
                }
            })
            .collect();
        for id in wake_ids {
            self.wake_body(id);
        }

        // K-SIM9 override iterations: per-constraint iteration budget.
        let max_override = self
            .constraints
            .iter()
            .map(|jc| super::joint::constraint_meta(jc).2 as usize)
            .max()
            .unwrap_or(0);
        let total_iters = self.velocity_steps.max(1).max(max_override);
        for iter in 0..total_iters {
            for (ci, c) in contacts.iter_mut().enumerate() {
                solve_contact_velocity(
                    &mut self.bodies,
                    c,
                    contact_rest_biases[ci],
                );
            }
            for jc in &self.constraints {
                let (_, _, ov) = super::joint::constraint_meta(jc);
                if ov > 0 && iter >= ov as usize {
                    continue;
                }
                solve_joint_velocity(&mut self.bodies, jc, dt, self.baumgarte);
            }
        }

        // 4. Integrate positions & orientations (with conservative speed caps for stiff chains)
        for body in self.bodies.values_mut() {
            if body.sleeping {
                // K-SIM8 sleeping: frozen until woken by impulse/contact.
                continue;
            }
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
            for c in &mut contacts {
                solve_contact_position(&mut self.bodies, c, dt, self.slop);
            }
            for jc in &self.constraints {
                solve_joint_position(&mut self.bodies, jc);
            }
        }

        // K-SIM8 sleep accumulation: slow dynamic bodies sleep after 0.5s.
        if self.allow_sleeping {
            for body in self.bodies.values_mut() {
                if body.motion_type != MotionType::Dynamic || body.inv_mass <= 0.0 || body.sleeping {
                    continue;
                }
                let slow = body.linear_velocity.length() < body.sleep_linear_threshold.max(1e-6)
                    && body.angular_velocity.length() < body.sleep_angular_threshold.max(1e-6);
                if slow {
                    body.sleep_time += dt;
                    if body.sleep_time > 0.5 {
                        body.sleeping = true;
                        body.linear_velocity = Vec3::ZERO;
                        body.angular_velocity = Vec3::ZERO;
                    }
                } else {
                    body.sleep_time = 0.0;
                }
            }
        }

        contacts
    }
}
