//! Stateful Newtonian particle simulation (kernel K-SIM10): stepped
//! integration with substeps, force-field acceleration, sphere/ground
//! collision (Kill/Bounce/Stick), sub-emitters on death/impact, dynamic
//! rotation (Blender `PART_ROT_*` modes), Brownian jitter, and size
//! deflect. Complements the closed-form `evaluate_emitter_particles` path.

use super::force_fields::{eval_force_fields, EffectedPoint, ForceFieldSpec};
use super::particles::{
    rand01, EmitterSourceShape, EmitterSpecV1, Particle3dSample, GRAVITY_Y,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RotationMode {
    #[default]
    None,
    Normal,
    Velocity,
    GlobalX,
    GlobalY,
    GlobalZ,
    ObjectX,
    ObjectY,
    ObjectZ,
    NormalTangent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CollisionMode {
    #[default]
    Bounce,
    Kill,
    Stick,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleSimConfig {
    pub substeps: u32,
    pub brownian: f32,
    pub size_deflect: f32,
    pub rot_mode: RotationMode,
    pub collision: CollisionMode,
    pub bounce_damping: f32,
    pub gravity_scale: f32,
    pub drag: f32,
    pub spin_rate: f32,
    pub seed: u64,
}

impl Default for ParticleSimConfig {
    fn default() -> Self {
        Self {
            substeps: 2,
            brownian: 0.0,
            size_deflect: 0.0,
            rot_mode: RotationMode::Velocity,
            collision: CollisionMode::Bounce,
            bounce_damping: 0.5,
            gravity_scale: 1.0,
            drag: 0.0,
            spin_rate: 2.0,
            seed: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ParticleState {
    pub index: usize,
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub life: f32,
    pub base_size: f32,
    pub size: f32,
    pub rotation: Quat,
    pub spin_axis: Vec3,
    pub alive: bool,
    stuck: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleSim {
    pub particles: Vec<ParticleState>,
    pub config: ParticleSimConfig,
    spec: EmitterSpecV1,
    frame: u64,
    next_index: usize,
}

fn orthonormal(dir: Vec3) -> (Vec3, Vec3, Vec3) {
    let fwd = dir.normalize_or_zero();
    let fwd = if fwd.length_squared() < 1e-6 { Vec3::Y } else { fwd };
    let reference = if fwd.y.abs() > 0.92 { Vec3::X } else { Vec3::Y };
    let right = fwd.cross(reference).normalize();
    let up = right.cross(fwd).normalize();
    (fwd, right, up)
}

impl ParticleSim {
    /// Spawns `count` particles from a spec at `origin` (same sampling math
    /// as the closed-form evaluator: cone/direction/speed/lifetime draws).
    pub fn spawn(spec: &EmitterSpecV1, origin: Vec3, count: usize, config: ParticleSimConfig) -> Self {
        let seed = if config.seed != 0 { config.seed } else { spec.default_seed };
        let (fwd, right, up) = orthonormal(Vec3::from_array(spec.direction));
        let cone = spec.cone_angle_deg.to_radians().clamp(0.0, std::f32::consts::PI);
        let mut particles = Vec::with_capacity(count);
        for i in 0..count {
            let offset = match spec.source_shape {
                EmitterSourceShape::Point => Vec3::ZERO,
                EmitterSourceShape::Disc { radius_m } => {
                    let r = radius_m * rand01(seed, i, 2).sqrt();
                    let th = rand01(seed, i, 3) * std::f32::consts::TAU;
                    Vec3::new(r * th.cos(), 0.0, r * th.sin())
                }
                EmitterSourceShape::Box { half_extents_m } => Vec3::new(
                    (rand01(seed, i, 2) * 2.0 - 1.0) * half_extents_m[0],
                    (rand01(seed, i, 3) * 2.0 - 1.0) * half_extents_m[1],
                    (rand01(seed, i, 4) * 2.0 - 1.0) * half_extents_m[2],
                ),
                EmitterSourceShape::Line { length_m } => {
                    Vec3::new((rand01(seed, i, 2) - 0.5) * length_m, 0.0, 0.0)
                }
                EmitterSourceShape::MeshVertices => {
                    if spec.mesh_points.is_empty() {
                        Vec3::ZERO
                    } else {
                        let idx = (rand01(seed, i, 20) * spec.mesh_points.len() as f32) as usize;
                        Vec3::from_array(spec.mesh_points[idx.min(spec.mesh_points.len() - 1)])
                    }
                }
                EmitterSourceShape::MeshSurface | EmitterSourceShape::MeshVolume => {
                    // Reuse closed-form evaluator at t=0 for burst sampling:
                    // evaluate age 0 to get the surface offset position.
                    match super::particles::evaluate_emitter_particles(
                        spec,
                        Vec3::ZERO,
                        0.0,
                        1.0,
                        1.0,
                        Some(seed),
                    ) {
                        Ok(samples) => samples
                            .get(i % samples.len().max(1))
                            .map(|s| s.world_pos)
                            .unwrap_or(Vec3::ZERO),
                        Err(_) => Vec3::ZERO,
                    }
                }
            };
            let speed = spec.speed_range_m_s[0]
                + (spec.speed_range_m_s[1] - spec.speed_range_m_s[0]) * rand01(seed, i, 5)
                    * if spec.texture_slots.velocity > 0.0 { spec.texture_slots.velocity } else { 1.0 };
            let theta = cone * rand01(seed, i, 6).sqrt();
            let phi = rand01(seed, i, 7) * std::f32::consts::TAU;
            let dir = (fwd * theta.cos() + (right * phi.cos() + up * phi.sin()) * theta.sin()).normalize_or_zero();
            let life = (spec.lifetime_range_sec[0]
                + (spec.lifetime_range_sec[1] - spec.lifetime_range_sec[0]) * rand01(seed, i, 1))
                .max(1e-3);
            let spin_axis = rotation_axis(config.rot_mode, dir, fwd);
            particles.push(ParticleState {
                index: i,
                position: origin + offset,
                velocity: dir * speed,
                age: 0.0,
                life,
                base_size: 0.05,
                size: 0.05,
                rotation: Quat::IDENTITY,
                spin_axis,
                alive: true,
                stuck: false,
            });
        }
        let next_index = count;
        Self {
            particles,
            config: ParticleSimConfig { seed, ..config },
            spec: spec.clone(),
            frame: 0,
            next_index,
        }
    }

    pub fn alive_count(&self) -> usize {
        self.particles.iter().filter(|p| p.alive).count()
    }

    /// Advances the sim by `dt` (split into configured substeps).
    /// `colliders` are spheres (center, radius); `ground_y` optional plane.
    /// On death/impact, each sub-emitter spec spawns `burst_count` children
    /// at the event position (capped by the global particle budget).
    pub fn step(
        &mut self,
        dt: f32,
        fields: &[ForceFieldSpec],
        colliders: &[(Vec3, f32)],
        ground_y: Option<f32>,
        sub_emitters: &[EmitterSpecV1],
    ) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 / 60.0 };
        let sub = self.config.substeps.max(1);
        let h = dt / sub as f32;
        let mut events: Vec<Vec3> = Vec::new();
        for _ in 0..sub {
            self.frame += 1;
            for p in self.particles.iter_mut() {
                if !p.alive || p.stuck {
                    p.age += h;
                    if p.age > p.life {
                        p.alive = false;
                        events.push(p.position);
                    }
                    continue;
                }
                let mut acc = Vec3::new(0.0, GRAVITY_Y * self.config.gravity_scale, 0.0);
                if !fields.is_empty() {
                    let ep = EffectedPoint {
                        position: p.position,
                        velocity: p.velocity,
                        size: p.size,
                        charge: 1.0,
                    };
                    acc += eval_force_fields(fields, &ep, h, self.frame as f32 * h);
                }
                if self.config.brownian > 0.0 {
                    let seed = self.config.seed ^ (p.index as u64).wrapping_mul(0x517cc1b727220a95);
                    let jitter = Vec3::new(
                        rand01(seed, p.index, self.frame * 3 + 1) - 0.5,
                        rand01(seed, p.index, self.frame * 3 + 2) - 0.5,
                        rand01(seed, p.index, self.frame * 3 + 3) - 0.5,
                    );
                    acc += jitter * (2.0 * self.config.brownian / h.max(1e-6));
                }
                p.velocity += acc * h;
                if self.config.drag > 0.0 {
                    let damp = (-self.config.drag * h).exp();
                    p.velocity *= damp;
                }
                p.position += p.velocity * h;
                p.age += h;
                // Spin integration about the mode axis.
                if self.config.rot_mode != RotationMode::None {
                    let axis = rotation_axis(self.config.rot_mode, p.velocity, p.spin_axis);
                    let q = Quat::from_axis_angle(axis, self.config.spin_rate * h);
                    p.rotation = (q * p.rotation).normalize();
                    p.spin_axis = axis;
                }
                // Size deflect: grow near collider surfaces / ground.
                let mut deflect = 0.0f32;
                for &(center, radius) in colliders {
                    let d = p.position.distance(center) - radius;
                    deflect = deflect.max((-d.max(0.0) * 4.0).exp());
                }
                if let Some(gy) = ground_y {
                    let d = (p.position.y - gy).max(0.0);
                    deflect = deflect.max((-d * 4.0).exp());
                }
                p.size = p.base_size * (1.0 + self.config.size_deflect * deflect);
                // Collisions.
                let mut dead = false;
                let mut hit_pos: Option<Vec3> = None;
                for &(center, radius) in colliders {
                    let rel = p.position - center;
                    let dist = rel.length();
                    if dist < radius && dist > 1e-9 {
                        let n = rel / dist;
                        match self.config.collision {
                            CollisionMode::Kill => {
                                dead = true;
                                hit_pos = Some(p.position);
                            }
                            CollisionMode::Stick => {
                                p.stuck = true;
                                hit_pos = Some(p.position);
                            }
                            CollisionMode::Bounce => {
                                p.position = center + n * radius;
                                let vn = p.velocity.dot(n);
                                if vn < 0.0 {
                                    p.velocity -= n * (vn * (1.0 + self.config.bounce_damping));
                                    hit_pos = Some(p.position);
                                }
                            }
                        }
                    }
                }
                if let Some(gy) = ground_y {
                    if p.position.y < gy {
                        match self.config.collision {
                            CollisionMode::Kill => {
                                dead = true;
                                hit_pos = Some(p.position);
                            }
                            CollisionMode::Stick => {
                                p.position.y = gy;
                                p.stuck = true;
                                hit_pos = Some(p.position);
                            }
                            CollisionMode::Bounce => {
                                p.position.y = gy;
                                if p.velocity.y < 0.0 {
                                    p.velocity.y = -p.velocity.y * self.config.bounce_damping;
                                    hit_pos = Some(p.position);
                                }
                            }
                        }
                    }
                }
                if p.age > p.life {
                    dead = true;
                    hit_pos = Some(p.position);
                }
                if dead {
                    p.alive = false;
                    if let Some(hp) = hit_pos {
                        events.push(hp);
                    }
                } else if p.stuck {
                    if let Some(hp) = hit_pos {
                        events.push(hp);
                    }
                }
            }
        }
        // Sub-emitters (death/impact bursts), budget-capped.
        for pos in events {
            for sub_spec in sub_emitters {
                let count = sub_spec.burst_count.min(256);
                let base = self.next_index;
                let mut child_cfg = self.config.clone();
                child_cfg.seed = self.config.seed ^ 0x5EED_u64.wrapping_add(base as u64);
                let mut child = ParticleSim::spawn(sub_spec, pos, count, child_cfg);
                child.spec = sub_spec.clone();
                for mut cp in child.particles.drain(..) {
                    if self.particles.len() >= super::particles::MAX_PARTICLES_3D {
                        break;
                    }
                    cp.index = self.next_index;
                    self.next_index += 1;
                    self.particles.push(cp);
                }
            }
        }
        self.particles.retain(|p| p.alive);
    }

    /// Alive particles as render samples (size curve + color ramp applied).
    pub fn samples(&self) -> Vec<Particle3dSample> {
        self.particles
            .iter()
            .filter(|p| p.alive)
            .map(|p| {
                let age_norm = (p.age / p.life.max(1e-6)).clamp(0.0, 1.0);
                Particle3dSample {
                    index: p.index,
                    world_pos: p.position,
                    size: p.size * super::particles::sample_curve(&self.spec.size_curve, age_norm),
                    color: super::particles::sample_color_ramp(&self.spec.color_ramp, age_norm),
                    age_norm,
                }
            })
            .collect()
    }

    /// Per-particle orientations for instanced rendering (velocity-aligned
    /// when `rot_mode` is Normal/Velocity — axis already integrated above).
    pub fn orientations(&self) -> Vec<Quat> {
        self.particles.iter().filter(|p| p.alive).map(|p| p.rotation).collect()
    }
}

fn rotation_axis(mode: RotationMode, velocity: Vec3, fallback: Vec3) -> Vec3 {
    match mode {
        RotationMode::None => Vec3::X,
        RotationMode::GlobalX | RotationMode::ObjectX => Vec3::X,
        RotationMode::GlobalY | RotationMode::ObjectY => Vec3::Y,
        RotationMode::GlobalZ | RotationMode::ObjectZ => Vec3::Z,
        RotationMode::Velocity | RotationMode::NormalTangent => {
            let v = velocity.normalize_or_zero();
            let reference = if v.y.abs() > 0.92 { Vec3::X } else { Vec3::Y };
            let axis = v.cross(reference).normalize_or_zero();
            if axis.length_squared() > 1e-9 { axis } else { fallback }
        }
        RotationMode::Normal => {
            let f = fallback.normalize_or_zero();
            if f.length_squared() > 1e-9 { f } else { Vec3::Y }
        }
    }
}

/// Minimal SPH fluid (K-SIM10 Fluid particles): standard Poly6 density /
/// spiky-gradient pressure / viscosity laplacian over neighbor pairs.
pub struct SphFluid {
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub densities: Vec<f32>,
    pub pressures: Vec<f32>,
    pub h: f32,
    pub rest_density: f32,
    pub stiffness: f32,
    pub viscosity: f32,
    pub mass: f32,
}

impl SphFluid {
    pub fn new(positions: Vec<Vec3>, h: f32) -> Self {
        let n = positions.len();
        Self {
            positions,
            velocities: vec![Vec3::ZERO; n],
            densities: vec![0.0; n],
            pressures: vec![0.0; n],
            h,
            rest_density: 1000.0,
            stiffness: 200.0,
            viscosity: 0.1,
            mass: 1.0,
        }
    }

    fn poly6(r: f32, h: f32) -> f32 {
        if r >= h {
            return 0.0;
        }
        let coeff = 315.0 / (64.0 * std::f32::consts::PI * h.powi(9));
        coeff * (h * h - r * r).powi(3)
    }

    fn spiky_grad(r_vec: Vec3, h: f32) -> Vec3 {
        let r = r_vec.length();
        if r >= h || r < 1e-9 {
            return Vec3::ZERO;
        }
        let coeff = -45.0 / (std::f32::consts::PI * h.powi(6));
        r_vec / r * (coeff * (h - r) * (h - r))
    }

    fn viscosity_lap(r_vec: Vec3, h: f32) -> f32 {
        let r = r_vec.length();
        if r >= h || r < 1e-9 {
            return 0.0;
        }
        45.0 / (std::f32::consts::PI * h.powi(6)) * (h - r)
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, ground_y: f32) {
        let n = self.positions.len();
        let h = self.h;
        // Density + pressure.
        for i in 0..n {
            let mut dens = 0.0f32;
            for j in 0..n {
                if i == j {
                    continue;
                }
                let r = (self.positions[j] - self.positions[i]).length();
                dens += self.mass * Self::poly6(r, h);
            }
            // Self term: poly6(0) * mass.
            dens += self.mass * Self::poly6(0.0, h);
            self.densities[i] = dens.max(1e-6);
        }
        for i in 0..n {
            self.pressures[i] = self.stiffness * (self.densities[i] - self.rest_density).max(0.0);
        }
        // Forces.
        let mut acc = vec![gravity; n];
        for i in 0..n {
            for j in 0..n {
                if i == j {
                    continue;
                }
                let r_vec = self.positions[j] - self.positions[i];
                if r_vec.length() >= h {
                    continue;
                }
                let pressure_term = self.mass
                    * (self.pressures[i] + self.pressures[j])
                    / (2.0 * self.densities[i] * self.densities[j].max(1e-6));
                acc[i] -= Self::spiky_grad(r_vec, h) * pressure_term;
                let visc = self.mass * self.viscosity * Self::viscosity_lap(r_vec, h)
                    / self.densities[j].max(1e-6);
                acc[i] += (self.velocities[j] - self.velocities[i]) * visc;
            }
        }
        for i in 0..n {
            self.velocities[i] += acc[i] * dt;
            self.positions[i] += self.velocities[i] * dt;
            if self.positions[i].y < ground_y {
                self.positions[i].y = ground_y;
                self.velocities[i].y = self.velocities[i].y.max(0.0);
            }
        }
    }
}

/// Keyed-particle morph (K-SIM10): blends two sample sets pairwise by index
/// (Blender Keyed particles morphing between systems by lifetime pairing).
pub fn morph_keyed_samples(
    from: &[Particle3dSample],
    to: &[Particle3dSample],
    t: f32,
) -> Vec<Particle3dSample> {
    let t = t.clamp(0.0, 1.0);
    let n = from.len().min(to.len());
    let mut out: Vec<Particle3dSample> = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (&from[i], &to[i]);
        out.push(Particle3dSample {
            index: a.index,
            world_pos: a.world_pos.lerp(b.world_pos, t),
            size: a.size + (b.size - a.size) * t,
            color: [
                a.color[0] + (b.color[0] - a.color[0]) * t,
                a.color[1] + (b.color[1] - a.color[1]) * t,
                a.color[2] + (b.color[2] - a.color[2]) * t,
                a.color[3] + (b.color[3] - a.color[3]) * t,
            ],
            age_norm: a.age_norm + (b.age_norm - a.age_norm) * t,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sim::particles::{EmitterSourceShape, EmitterSpecV1};

    fn spec() -> EmitterSpecV1 {
        EmitterSpecV1 {
            schema: "aetheria.emitter/v1".into(),
            id: "test".into(),
            source_shape: EmitterSourceShape::Point,
            rate_hz: 0.0,
            burst_count: 4,
            lifetime_range_sec: [2.0, 2.0],
            speed_range_m_s: [1.0, 1.0],
            cone_angle_deg: 0.0,
            direction: [0.0, 1.0, 0.0],
            gravity_scale: 1.0,
            drag: 0.0,
            size_curve: vec![0.1],
            color_ramp: vec![[1.0, 1.0, 1.0, 1.0]],
            sprite_kind: "halo".into(),
            default_seed: 3,
            mesh_points: Vec::new(),
            mesh_triangles: Vec::new(),
            volume_thickness_m: 0.0,
            texture_slots: Default::default(),
        }
    }

    #[test]
    fn kmot_sim10_stepped_bounce_kill_and_subemitter() {
        // Bounce: particle falls onto ground and rebounds.
        let mut sim = ParticleSim::spawn(
            &spec(),
            Vec3::new(0.0, 1.0, 0.0),
            1,
            ParticleSimConfig { gravity_scale: 1.0, substeps: 4, ..Default::default() },
        );
        sim.particles[0].velocity = Vec3::ZERO;
        let mut bounced = false;
        for _ in 0..240 {
            sim.step(1.0 / 60.0, &[], &[], Some(0.0), &[]);
            if sim.particles[0].velocity.y > 0.5 {
                bounced = true;
                break;
            }
        }
        assert!(bounced, "particle must bounce off ground: vel={}", sim.particles[0].velocity);

        // Kill on sphere contact + sub-emitter children spawned.
        let mut sim = ParticleSim::spawn(
            &spec(),
            Vec3::new(0.0, 1.0, 0.0),
            1,
            ParticleSimConfig { gravity_scale: 0.0, collision: CollisionMode::Kill, ..Default::default() },
        );
        sim.particles[0].velocity = Vec3::new(1.0, 0.0, 0.0);
        let mut child_spec = spec();
        child_spec.id = "child".into();
        child_spec.direction = [0.0, -1.0, 0.0];
        for _ in 0..120 {
            sim.step(1.0 / 60.0, &[], &[(Vec3::new(0.5, 1.0, 0.0), 0.2)], None, &[child_spec.clone()]);
            if sim.particles.len() > 1 {
                break;
            }
        }
        assert!(sim.particles.len() > 1, "sub-emitter must spawn children on kill, count={}", sim.particles.len());
    }

    #[test]
    fn kmot_sim10_sph_and_keyed_morph() {
        // SPH: two close particles repel (pressure) apart.
        let mut fluid = SphFluid::new(vec![Vec3::ZERO, Vec3::new(0.05, 0.0, 0.0)], 0.2);
        fluid.rest_density = 1.0;
        for _ in 0..30 {
            fluid.step(1.0 / 240.0, Vec3::ZERO, -10.0);
        }
        let sep = fluid.positions[0].distance(fluid.positions[1]);
        assert!(sep > 0.05, "SPH pressure must separate close particles: {sep}");
        assert!(fluid.densities.iter().all(|d| *d > 0.0));

        // Keyed morph midpoint is the average.
        let a = vec![Particle3dSample { index: 0, world_pos: Vec3::ZERO, size: 1.0, color: [0.0; 4], age_norm: 0.0 }];
        let b = vec![Particle3dSample { index: 0, world_pos: Vec3::new(2.0, 0.0, 0.0), size: 3.0, color: [1.0; 4], age_norm: 1.0 }];
        let mid = morph_keyed_samples(&a, &b, 0.5);
        assert_eq!(mid[0].world_pos, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(mid[0].size, 2.0);
    }

    #[test]
    fn kmot_sim10_mesh_surface_emission() {
        let mut s = spec();
        s.source_shape = EmitterSourceShape::MeshSurface;
        s.mesh_points = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];
        s.mesh_triangles = vec![[0, 1, 2]];
        s.burst_count = 16;
        let samples = super::super::particles::evaluate_emitter_particles(&s, Vec3::ZERO, 0.0, 1.0, 1.0, Some(9)).unwrap();
        assert!(!samples.is_empty());
        for smp in &samples {
            assert!(
                smp.world_pos.x >= -0.01 && smp.world_pos.y >= -0.01 && smp.world_pos.x + smp.world_pos.y <= 2.01,
                "surface emission must land inside the triangle: {}",
                smp.world_pos
            );
        }
    }
}
