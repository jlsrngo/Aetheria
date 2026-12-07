//! Physics Kernel: Rigid Body Dynamics, Collision Detection/Response, Constraint Solver,
//! Cloth (PBD) & Particle Simulation (`physics.rs`).
//!
//! Pure-Rust deterministic fixed-timestep physics solver decoupled from any renderer.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Collision geometry primitives supported by the Physics Kernel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ColliderShape {
    Sphere {
        radius: f32,
    },
    Box {
        half_extents: Vec3,
    },
    Plane {
        normal: Vec3,
        offset: f32,
    },
    TriangleMesh {
        tris: Vec<[Vec3; 3]>,
        aabb_min: Vec3,
        aabb_max: Vec3,
    },
}

/// Rigid body physical state & material parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigidBodyState {
    pub id: String,
    pub pos: Vec3,
    pub rot: Quat,
    pub linear_vel: Vec3,
    pub angular_vel: Vec3,
    pub force: Vec3,
    pub torque: Vec3,
    pub mass: f32,
    pub inv_mass: f32,
    pub inv_inertia: Vec3,
    pub restitution: f32,
    pub friction: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub is_static: bool,
    pub collider: ColliderShape,
}

impl RigidBodyState {
    pub fn dynamic_sphere(id: impl Into<String>, pos: Vec3, radius: f32, mass: f32) -> Self {
        let m = mass.max(1e-4);
        let r = radius.max(1e-4);
        let inertia = 0.4 * m * r * r;
        Self {
            id: id.into(),
            pos,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: m,
            inv_mass: 1.0 / m,
            inv_inertia: Vec3::splat(1.0 / inertia.max(1e-6)),
            restitution: 0.45,
            friction: 0.45,
            linear_damping: 0.01,
            angular_damping: 0.02,
            is_static: false,
            collider: ColliderShape::Sphere { radius: r },
        }
    }

    pub fn dynamic_box(id: impl Into<String>, pos: Vec3, half_extents: Vec3, mass: f32) -> Self {
        let m = mass.max(1e-4);
        let he = half_extents.max(Vec3::splat(1e-4));
        let sx = he.x * 2.0;
        let sy = he.y * 2.0;
        let sz = he.z * 2.0;
        let ix = (m / 12.0) * (sy * sy + sz * sz);
        let iy = (m / 12.0) * (sx * sx + sz * sz);
        let iz = (m / 12.0) * (sx * sx + sy * sy);
        Self {
            id: id.into(),
            pos,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: m,
            inv_mass: 1.0 / m,
            inv_inertia: Vec3::new(1.0 / ix.max(1e-6), 1.0 / iy.max(1e-6), 1.0 / iz.max(1e-6)),
            restitution: 0.35,
            friction: 0.5,
            linear_damping: 0.01,
            angular_damping: 0.03,
            is_static: false,
            collider: ColliderShape::Box { half_extents: he },
        }
    }

    pub fn static_plane(id: impl Into<String>, normal: Vec3, offset: f32) -> Self {
        Self {
            id: id.into(),
            pos: normal.normalize_or_zero() * offset,
            rot: Quat::IDENTITY,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            mass: 0.0,
            inv_mass: 0.0,
            inv_inertia: Vec3::ZERO,
            restitution: 0.35,
            friction: 0.6,
            linear_damping: 0.0,
            angular_damping: 0.0,
            is_static: true,
            collider: ColliderShape::Plane {
                normal: normal.normalize_or_zero(),
                offset,
            },
        }
    }

    pub fn apply_force(&mut self, f: Vec3) {
        if !self.is_static {
            self.force += f;
        }
    }

    pub fn apply_torque(&mut self, tau: Vec3) {
        if !self.is_static {
            self.torque += tau;
        }
    }
}

/// Mechanical joints & physical constraints solved by the Physics Kernel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PhysicsConstraint {
    Distance {
        body_a: String,
        body_b: String,
        rest_length: f32,
        /// When true, acts as a flexible rope (only resists stretching > rest_length).
        rope_only: bool,
    },
    Spring {
        body_a: String,
        body_b: String,
        rest_length: f32,
        stiffness: f32,
        damping: f32,
    },
    BallJoint {
        body_a: String,
        body_b: String,
        anchor_a: Vec3,
        anchor_b: Vec3,
    },
    HingeJoint {
        body_a: String,
        body_b: String,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis: Vec3,
        min_angle: f32,
        max_angle: f32,
    },
    FixedJoint {
        body_a: String,
        body_b: String,
        local_offset: Vec3,
        local_rot: Quat,
    },
}

/// Recorded collision contact event from a physics step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactEvent {
    pub body_a: String,
    pub body_b: String,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
}

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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
        let v = d1 / (d1 - d3).max(1e-12);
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
        let w = d2 / (d2 - d6).max(1e-12);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-12);
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc).max(1e-12);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn detect_pair_contact(a: &RigidBodyState, b: &RigidBodyState) -> Option<ContactEvent> {
    if a.is_static && b.is_static {
        return None;
    }
    match (&a.collider, &b.collider) {
        (ColliderShape::Sphere { radius: ra }, ColliderShape::Sphere { radius: rb }) => {
            let delta = b.pos - a.pos;
            let dist = delta.length();
            let sum = ra + rb;
            if dist < sum {
                let n = if dist > 1e-6 { delta / dist } else { Vec3::Y };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: a.pos + n * (*ra),
                    normal: n,
                    penetration: sum - dist,
                });
            }
        }
        (ColliderShape::Sphere { radius }, ColliderShape::Plane { normal, offset }) => {
            let d = a.pos.dot(*normal) - *offset;
            if d < *radius {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: a.pos - *normal * d,
                    normal: -*normal,
                    penetration: *radius - d,
                });
            }
        }
        (ColliderShape::Plane { normal, offset }, ColliderShape::Sphere { radius }) => {
            let d = b.pos.dot(*normal) - *offset;
            if d < *radius {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: b.pos - *normal * d,
                    normal: *normal,
                    penetration: *radius - d,
                });
            }
        }
        (ColliderShape::Box { half_extents }, ColliderShape::Plane { normal, offset }) => {
            let extent = half_extents.x * (a.rot * Vec3::X).dot(*normal).abs()
                + half_extents.y * (a.rot * Vec3::Y).dot(*normal).abs()
                + half_extents.z * (a.rot * Vec3::Z).dot(*normal).abs();
            let d = a.pos.dot(*normal) - *offset;
            if d < extent {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: a.pos - *normal * extent,
                    normal: -*normal,
                    penetration: extent - d,
                });
            }
        }
        (ColliderShape::Plane { normal, offset }, ColliderShape::Box { half_extents }) => {
            let extent = half_extents.x * (b.rot * Vec3::X).dot(*normal).abs()
                + half_extents.y * (b.rot * Vec3::Y).dot(*normal).abs()
                + half_extents.z * (b.rot * Vec3::Z).dot(*normal).abs();
            let d = b.pos.dot(*normal) - *offset;
            if d < extent {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: b.pos - *normal * extent,
                    normal: *normal,
                    penetration: extent - d,
                });
            }
        }
        (ColliderShape::Box { half_extents: ha }, ColliderShape::Box { half_extents: hb }) => {
            let d = b.pos - a.pos;
            let ox = (ha.x + hb.x) - d.x.abs();
            let oy = (ha.y + hb.y) - d.y.abs();
            let oz = (ha.z + hb.z) - d.z.abs();
            if ox > 0.0 && oy > 0.0 && oz > 0.0 {
                let (pen, n) = if ox <= oy && ox <= oz {
                    (ox, Vec3::new(if d.x >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0))
                } else if oy <= oz {
                    (oy, Vec3::new(0.0, if d.y >= 0.0 { 1.0 } else { -1.0 }, 0.0))
                } else {
                    (oz, Vec3::new(0.0, 0.0, if d.z >= 0.0 { 1.0 } else { -1.0 }))
                };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: (a.pos + b.pos) * 0.5,
                    normal: n,
                    penetration: pen,
                });
            }
        }
        (ColliderShape::Sphere { radius }, ColliderShape::Box { half_extents }) => {
            let local_p = b.rot.inverse() * (a.pos - b.pos);
            let clamped = local_p.clamp(-*half_extents, *half_extents);
            let closest_world = b.pos + b.rot * clamped;
            let diff = closest_world - a.pos;
            let dist = diff.length();
            if dist < *radius {
                let n = if dist > 1e-6 { diff / dist } else { Vec3::Y };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: closest_world,
                    normal: n,
                    penetration: *radius - dist,
                });
            }
        }
        (ColliderShape::Box { half_extents }, ColliderShape::Sphere { radius }) => {
            let local_p = a.rot.inverse() * (b.pos - a.pos);
            let clamped = local_p.clamp(-*half_extents, *half_extents);
            let closest_world = a.pos + a.rot * clamped;
            let diff = b.pos - closest_world;
            let dist = diff.length();
            if dist < *radius {
                let n = if dist > 1e-6 { diff / dist } else { Vec3::Y };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: closest_world,
                    normal: n,
                    penetration: *radius - dist,
                });
            }
        }
        (
            ColliderShape::Sphere { radius },
            ColliderShape::TriangleMesh {
                tris,
                aabb_min,
                aabb_max,
            },
        ) => {
            let local_p = b.rot.inverse() * (a.pos - b.pos);
            let pad = Vec3::splat(*radius);
            if local_p.cmplt(*aabb_min - pad).any() || local_p.cmpgt(*aabb_max + pad).any() {
                return None;
            }
            let mut best_d2 = radius * radius;
            let mut best_cp = None;
            for &[v0, v1, v2] in tris {
                let cp = closest_point_on_triangle(local_p, v0, v1, v2);
                let d2 = (local_p - cp).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_cp = Some(cp);
                }
            }
            if let Some(cp_local) = best_cp {
                let cp_world = b.pos + b.rot * cp_local;
                let diff = cp_world - a.pos;
                let dist = diff.length();
                let n = if dist > 1e-6 {
                    diff / dist
                } else {
                    Vec3::NEG_Y
                };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: cp_world,
                    normal: n,
                    penetration: (*radius - dist).max(1e-5),
                });
            }
        }
        (
            ColliderShape::TriangleMesh {
                tris,
                aabb_min,
                aabb_max,
            },
            ColliderShape::Sphere { radius },
        ) => {
            let local_p = a.rot.inverse() * (b.pos - a.pos);
            let pad = Vec3::splat(*radius);
            if local_p.cmplt(*aabb_min - pad).any() || local_p.cmpgt(*aabb_max + pad).any() {
                return None;
            }
            let mut best_d2 = radius * radius;
            let mut best_cp = None;
            for &[v0, v1, v2] in tris {
                let cp = closest_point_on_triangle(local_p, v0, v1, v2);
                let d2 = (local_p - cp).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_cp = Some(cp);
                }
            }
            if let Some(cp_local) = best_cp {
                let cp_world = a.pos + a.rot * cp_local;
                let diff = b.pos - cp_world;
                let dist = diff.length();
                let n = if dist > 1e-6 { diff / dist } else { Vec3::Y };
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: cp_world,
                    normal: n,
                    penetration: (*radius - dist).max(1e-5),
                });
            }
        }
        (
            ColliderShape::TriangleMesh {
                aabb_min, aabb_max, ..
            },
            ColliderShape::Plane { normal, offset },
        ) => {
            let he = (*aabb_max - *aabb_min) * 0.5;
            let center = a.pos + a.rot * ((*aabb_min + *aabb_max) * 0.5);
            let extent = he.x * (a.rot * Vec3::X).dot(*normal).abs()
                + he.y * (a.rot * Vec3::Y).dot(*normal).abs()
                + he.z * (a.rot * Vec3::Z).dot(*normal).abs();
            let d = center.dot(*normal) - *offset;
            if d < extent {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: center - *normal * extent,
                    normal: -*normal,
                    penetration: extent - d,
                });
            }
        }
        (
            ColliderShape::Plane { normal, offset },
            ColliderShape::TriangleMesh {
                aabb_min, aabb_max, ..
            },
        ) => {
            let he = (*aabb_max - *aabb_min) * 0.5;
            let center = b.pos + b.rot * ((*aabb_min + *aabb_max) * 0.5);
            let extent = he.x * (b.rot * Vec3::X).dot(*normal).abs()
                + he.y * (b.rot * Vec3::Y).dot(*normal).abs()
                + he.z * (b.rot * Vec3::Z).dot(*normal).abs();
            let d = center.dot(*normal) - *offset;
            if d < extent {
                return Some(ContactEvent {
                    body_a: a.id.clone(),
                    body_b: b.id.clone(),
                    point: center - *normal * extent,
                    normal: *normal,
                    penetration: extent - d,
                });
            }
        }
        _ => {}
    }
    None
}

/// Deterministic Physics World with sequential impulse collision solver and iterative constraint solver.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsWorld {
    pub gravity: Vec3,
    pub solver_iterations: u32,
    pub bodies: BTreeMap<String, RigidBodyState>,
    pub constraints: Vec<PhysicsConstraint>,
    pub last_contacts: Vec<ContactEvent>,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            solver_iterations: 8,
            bodies: BTreeMap::new(),
            constraints: Vec::new(),
            last_contacts: Vec::new(),
        }
    }
}

impl PhysicsWorld {
    pub fn add_body(&mut self, body: RigidBodyState) {
        self.bodies.insert(body.id.clone(), body);
    }

    pub fn add_constraint(&mut self, c: PhysicsConstraint) {
        self.constraints.push(c);
    }

    /// Advances the physics world by a fixed timestep `dt` using semi-implicit Euler integration,
    /// sequential impulse collision response, and iterative constraint stabilization.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(1e-5, 0.05);

        // 1. Apply spring forces (Hooke's law + velocity damping)
        let spring_forces: Vec<(String, String, Vec3)> = self
            .constraints
            .iter()
            .filter_map(|c| match c {
                PhysicsConstraint::Spring {
                    body_a,
                    body_b,
                    rest_length,
                    stiffness,
                    damping,
                } => {
                    let ba = self.bodies.get(body_a)?;
                    let bb = self.bodies.get(body_b)?;
                    let delta = bb.pos - ba.pos;
                    let dist = delta.length().max(1e-6);
                    let dir = delta / dist;
                    let stretch = dist - *rest_length;
                    let rel_vel = (bb.linear_vel - ba.linear_vel).dot(dir);
                    let f_mag = *stiffness * stretch + *damping * rel_vel;
                    Some((body_a.clone(), body_b.clone(), dir * f_mag))
                }
                _ => None,
            })
            .collect();
        for (a_id, b_id, f) in spring_forces {
            if let Some(ba) = self.bodies.get_mut(&a_id) {
                ba.apply_force(f);
            }
            if let Some(bb) = self.bodies.get_mut(&b_id) {
                bb.apply_force(-f);
            }
        }

        // 2. Semi-implicit Euler velocity integration
        for body in self.bodies.values_mut() {
            if body.is_static {
                body.force = Vec3::ZERO;
                body.torque = Vec3::ZERO;
                continue;
            }
            let acc = self.gravity + body.force * body.inv_mass;
            body.linear_vel += acc * dt;
            body.linear_vel *= (1.0 - body.linear_damping * dt).clamp(0.0, 1.0);
            body.angular_vel += (body.torque * body.inv_inertia) * dt;
            body.angular_vel *= (1.0 - body.angular_damping * dt).clamp(0.0, 1.0);
            body.force = Vec3::ZERO;
            body.torque = Vec3::ZERO;
        }

        // 3. Broad + narrow-phase contact detection (deterministic BTreeMap key order)
        let ids: Vec<String> = self.bodies.keys().cloned().collect();
        let mut contacts = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                if let (Some(ba), Some(bb)) = (self.bodies.get(&ids[i]), self.bodies.get(&ids[j])) {
                    if let Some(ev) = detect_pair_contact(ba, bb) {
                        contacts.push(ev);
                    }
                }
            }
        }
        self.last_contacts = contacts.clone();

        // 4. Sequential impulse collision response + Coulomb friction + Baumgarte positional correction
        for _ in 0..self.solver_iterations.max(1) {
            for c in &contacts {
                let (inv_ma, inv_mb, va, vb, rest, fric) = {
                    let Some(ba) = self.bodies.get(&c.body_a) else {
                        continue;
                    };
                    let Some(bb) = self.bodies.get(&c.body_b) else {
                        continue;
                    };
                    (
                        ba.inv_mass,
                        bb.inv_mass,
                        ba.linear_vel,
                        bb.linear_vel,
                        ba.restitution.min(bb.restitution),
                        (ba.friction * bb.friction).sqrt(),
                    )
                };
                let inv_sum = inv_ma + inv_mb;
                if inv_sum <= 1e-9 {
                    continue;
                }
                let rv = vb - va;
                let vel_along_n = rv.dot(c.normal);
                if vel_along_n < 0.0 {
                    let j_n = -(1.0 + rest) * vel_along_n / inv_sum;
                    let impulse = c.normal * j_n;
                    if let Some(ba) = self.bodies.get_mut(&c.body_a) {
                        ba.linear_vel -= impulse * inv_ma;
                    }
                    if let Some(bb) = self.bodies.get_mut(&c.body_b) {
                        bb.linear_vel += impulse * inv_mb;
                    }
                    // Coulomb friction tangent impulse
                    let tangent = rv - c.normal * vel_along_n;
                    let t_len = tangent.length();
                    if t_len > 1e-6 {
                        let t_dir = tangent / t_len;
                        let jt = (-rv.dot(t_dir) / inv_sum).clamp(-j_n * fric, j_n * fric);
                        let f_imp = t_dir * jt;
                        if let Some(ba) = self.bodies.get_mut(&c.body_a) {
                            ba.linear_vel -= f_imp * inv_ma;
                        }
                        if let Some(bb) = self.bodies.get_mut(&c.body_b) {
                            bb.linear_vel += f_imp * inv_mb;
                        }
                    }
                }
            }
        }

        // Positional penetration resolution (prevents sinking)
        for c in &contacts {
            let (inv_ma, inv_mb) = match (self.bodies.get(&c.body_a), self.bodies.get(&c.body_b)) {
                (Some(a), Some(b)) => (a.inv_mass, b.inv_mass),
                _ => continue,
            };
            let inv_sum = inv_ma + inv_mb;
            if inv_sum <= 1e-9 {
                continue;
            }
            let corr = c.normal * ((c.penetration - 0.0005).max(0.0) * 0.8 / inv_sum);
            if let Some(ba) = self.bodies.get_mut(&c.body_a) {
                ba.pos -= corr * inv_ma;
            }
            if let Some(bb) = self.bodies.get_mut(&c.body_b) {
                bb.pos += corr * inv_mb;
            }
        }

        // 5. Integrate positions and quaternions
        for body in self.bodies.values_mut() {
            if body.is_static {
                continue;
            }
            body.pos += body.linear_vel * dt;
            let omega = body.angular_vel;
            if omega.length_squared() > 1e-10 {
                let dq = Quat::from_xyzw(
                    omega.x * 0.5 * dt,
                    omega.y * 0.5 * dt,
                    omega.z * 0.5 * dt,
                    0.0,
                ) * body.rot;
                body.rot = Quat::from_xyzw(
                    body.rot.x + dq.x,
                    body.rot.y + dq.y,
                    body.rot.z + dq.z,
                    body.rot.w + dq.w,
                )
                .normalize();
            }
        }

        // 6. Iterative positional constraint solver (Distance / Rope / Ball / Hinge / Fixed)
        let constraints = self.constraints.clone();
        for _ in 0..self.solver_iterations.max(1) {
            for c in &constraints {
                match c {
                    PhysicsConstraint::Distance {
                        body_a,
                        body_b,
                        rest_length,
                        rope_only,
                    } => {
                        let (pa, pb, ima, imb) =
                            match (self.bodies.get(body_a), self.bodies.get(body_b)) {
                                (Some(a), Some(b)) => (a.pos, b.pos, a.inv_mass, b.inv_mass),
                                _ => continue,
                            };
                        let inv_sum = ima + imb;
                        if inv_sum <= 1e-9 {
                            continue;
                        }
                        let delta = pb - pa;
                        let dist = delta.length().max(1e-6);
                        if *rope_only && dist <= *rest_length {
                            continue;
                        }
                        let err = dist - *rest_length;
                        let corr = (delta / dist) * (err / inv_sum);
                        if let Some(a) = self.bodies.get_mut(body_a) {
                            a.pos += corr * ima;
                            a.linear_vel += (corr * ima) * (0.2 / dt);
                        }
                        if let Some(b) = self.bodies.get_mut(body_b) {
                            b.pos -= corr * imb;
                            b.linear_vel -= (corr * imb) * (0.2 / dt);
                        }
                    }
                    PhysicsConstraint::BallJoint {
                        body_a,
                        body_b,
                        anchor_a,
                        anchor_b,
                    }
                    | PhysicsConstraint::HingeJoint {
                        body_a,
                        body_b,
                        anchor_a,
                        anchor_b,
                        ..
                    } => {
                        let (wa, wb, ima, imb) =
                            match (self.bodies.get(body_a), self.bodies.get(body_b)) {
                                (Some(a), Some(b)) => (
                                    a.pos + a.rot * *anchor_a,
                                    b.pos + b.rot * *anchor_b,
                                    a.inv_mass,
                                    b.inv_mass,
                                ),
                                _ => continue,
                            };
                        let inv_sum = ima + imb;
                        if inv_sum <= 1e-9 {
                            continue;
                        }
                        let err = wb - wa;
                        let corr = err / inv_sum;
                        if let Some(a) = self.bodies.get_mut(body_a) {
                            a.pos += corr * ima;
                        }
                        if let Some(b) = self.bodies.get_mut(body_b) {
                            b.pos -= corr * imb;
                        }
                        if let PhysicsConstraint::HingeJoint {
                            axis,
                            min_angle,
                            max_angle,
                            ..
                        } = c
                        {
                            let ax = axis.normalize_or_zero();
                            if ax.length_squared() > 1e-6 {
                                if let Some(b) = self.bodies.get_mut(body_b) {
                                    // Project angular velocity onto hinge axis & clamp rotation angle
                                    let proj = b.angular_vel.dot(ax);
                                    b.angular_vel = ax * proj;
                                    let (rot_ax, ang) = b.rot.to_axis_angle();
                                    let signed = if rot_ax.dot(ax) >= 0.0 { ang } else { -ang };
                                    if signed < *min_angle || signed > *max_angle {
                                        b.rot = Quat::from_axis_angle(
                                            ax,
                                            signed.clamp(*min_angle, *max_angle),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    PhysicsConstraint::FixedJoint {
                        body_a,
                        body_b,
                        local_offset,
                        local_rot,
                    } => {
                        let (pa, ra, va, ima, imb) =
                            match (self.bodies.get(body_a), self.bodies.get(body_b)) {
                                (Some(a), Some(b)) => {
                                    (a.pos, a.rot, a.linear_vel, a.inv_mass, b.inv_mass)
                                }
                                _ => continue,
                            };
                        let target_pos = pa + ra * *local_offset;
                        let target_rot = (ra * *local_rot).normalize();
                        if ima + imb > 1e-9 {
                            if let Some(b) = self.bodies.get_mut(body_b) {
                                if !b.is_static {
                                    b.pos = target_pos;
                                    b.rot = target_rot;
                                    b.linear_vel = va;
                                }
                            }
                        }
                    }
                    PhysicsConstraint::Spring { .. } => {}
                }
            }
        }
    }
}

// ============================================================================
// POSITION-BASED DYNAMICS (PBD) CLOTH / SOFT-BODY GRID
// ============================================================================

/// XPBD-backed Cloth simulation (wrapping `xpbd_softbody::XpbdSoftBody` with compliance edges,
/// Bridson dihedral bend, Kim LRA tethers, and ground friction while preserving the grid API).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClothSim {
    pub nx: usize,
    pub ny: usize,
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub pinned: Vec<bool>,
    pub ground_y: f32,
    pub xpbd: crate::xpbd_softbody::XpbdSoftBody,
}

impl ClothSim {
    pub fn new_grid(origin: Vec3, nx: usize, ny: usize, spacing: f32) -> Self {
        let nx = nx.max(2);
        let ny = ny.max(2);
        let mut positions = Vec::with_capacity(nx * ny);
        let mut pinned = vec![false; nx * ny];
        let mut grid = Vec::with_capacity(ny);
        for iy in 0..ny {
            let mut row = Vec::with_capacity(nx);
            for ix in 0..nx {
                let p = origin + Vec3::new(ix as f32 * spacing, 0.0, iy as f32 * spacing);
                positions.push(p);
                row.push(forma_core::math::Vec3::new(
                    p.x as f64, p.y as f64, p.z as f64,
                ));
            }
            grid.push(row);
        }
        let poly = forma_core::enhanced::surfaces::make_open_sheet(&grid, false, 1)
            .expect("ClothSim::new_grid open_sheet");
        // Pin top-left and top-right corners by default
        pinned[0] = true;
        pinned[nx - 1] = true;
        let pin_indices = vec![0, nx - 1];
        let xpbd = crate::xpbd_softbody::XpbdSoftBody::from_forma_mesh(
            &poly,
            &pin_indices,
            crate::xpbd_softbody::XpbdSoftBodyConfig::default(),
        );

        Self {
            nx,
            ny,
            prev_positions: positions.clone(),
            positions,
            pinned,
            ground_y: 0.0,
            xpbd,
        }
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, iterations: u32) {
        self.xpbd.config.gravity = gravity.to_array();
        self.xpbd.config.ground_y = self.ground_y;
        self.xpbd.config.substeps = (iterations as usize).clamp(1, 16);
        for (i, &p) in self.pinned.iter().enumerate() {
            if i < self.xpbd.inv_mass.len() {
                self.xpbd.inv_mass[i] = if p { 0.0 } else { 1.0 };
                if p && i < self.positions.len() {
                    let pos = self.positions[i].to_array();
                    self.xpbd.positions[i] = pos;
                    self.xpbd.prev_positions[i] = pos;
                }
            }
        }
        self.xpbd.step(dt, &[]);
        for (i, pos) in self.xpbd.positions.iter().enumerate() {
            if i < self.positions.len() {
                self.prev_positions[i] = self.positions[i];
                self.positions[i] = Vec3::from_array(*pos);
            }
        }
    }
}
