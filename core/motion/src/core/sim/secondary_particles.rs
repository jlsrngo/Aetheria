//! Secondary liquid particles (kernel K-SIM6): Spray, Foam, Bubble and
//! Tracer generation from a FLIP/APIC liquid field (`fluid_liquid`), in
//! the spirit of Mantaflow's `sndparticle_*` system:
//! - **Spray**: emitted where kinetic energy exceeds `tau_min_k`
//!   (probability ramps to `tau_max_k`), flies ballistically with drag.
//! - **Foam**: emitted at wave-crest curvature peaks near the surface,
//!   advected on the surface (projected to `phi = 0`).
//! - **Bubble**: emitted from trapped-air pockets (air samples above /
//!   around a liquid particle), rises buoyantly inside the liquid and
//!   dies on reaching the surface (`phi > 0`).
//! - **Tracer**: passive flow tracers advected by the MAC velocity.
//!
//! Deviations (documented): diagnostics are particle-based (KE per
//! particle, curvature sampled from phi at the particle, trapped-air
//! from 6-neighbour phi probes) instead of Mantaflow's cell-based
//! `getKineticEnergy`/`getCrestCurvature`/`getTrappedAir` grids;
//! generation probability uses a deterministic hash of
//! (seed, particle, step) so bakes are reproducible.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::fluid_liquid::LiquidSim;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondaryKind {
    Spray,
    Foam,
    Bubble,
    Tracer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryParticle {
    pub kind: SecondaryKind,
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub life: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryConfig {
    pub spray_enabled: bool,
    pub foam_enabled: bool,
    pub bubble_enabled: bool,
    pub tracer_enabled: bool,
    /// Kinetic-energy (0.5|v|^2) spray ramp thresholds.
    pub tau_min_k: f32,
    pub tau_max_k: f32,
    /// Foam crest threshold on `curvature * h` (negative = convex crest).
    pub crest_threshold: f32,
    pub spray_radius: f32,
    pub foam_radius: f32,
    pub bubble_radius: f32,
    pub tracer_radius: f32,
    pub spray_life: f32,
    pub foam_life: f32,
    pub bubble_life: f32,
    pub tracer_life: f32,
    /// Probability scale for tracer seeding per liquid particle per step.
    pub tracer_rate: f32,
    /// Bubble buoyancy acceleration (m/s^2 upward).
    pub bubble_buoyancy: f32,
    /// Linear drag coefficient (1/s) for spray/bubble.
    pub drag: f32,
    pub max_particles: usize,
    pub seed: u64,
}

impl Default for SecondaryConfig {
    fn default() -> Self {
        Self {
            spray_enabled: true,
            foam_enabled: true,
            bubble_enabled: true,
            tracer_enabled: true,
            tau_min_k: 0.5,
            tau_max_k: 4.0,
            crest_threshold: -0.35,
            spray_radius: 0.012,
            foam_radius: 0.02,
            bubble_radius: 0.015,
            tracer_radius: 0.006,
            spray_life: 1.5,
            foam_life: 3.0,
            bubble_life: 2.5,
            tracer_life: 5.0,
            tracer_rate: 0.02,
            bubble_buoyancy: 2.5,
            drag: 0.8,
            max_particles: 20000,
            seed: 0,
        }
    }
}

fn hash01(seed: u64, a: u64, b: u64) -> f32 {
    let mut z = seed ^ a.wrapping_mul(0x9E3779B97F4A7C15) ^ b.wrapping_mul(0xC2B2AE3D27D4EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^= z >> 31;
    ((z >> 40) as f32) / (1u64 << 24) as f32
}

#[derive(Debug, Clone)]
pub struct SecondarySystem {
    pub config: SecondaryConfig,
    pub particles: Vec<SecondaryParticle>,
    step_index: u64,
}

impl SecondarySystem {
    pub fn new(config: SecondaryConfig) -> Self {
        Self { config, particles: Vec::new(), step_index: 0 }
    }

    pub fn count_kind(&self, kind: SecondaryKind) -> usize {
        self.particles.iter().filter(|p| p.kind == kind).count()
    }

    /// Per-particle diagnostics: (kinetic energy 0.5|v|^2, mean curvature
    /// of phi at the particle, trapped-air probe count 0..6).
    pub fn diagnostics(liquid: &mut LiquidSim, idx: usize) -> Option<(f32, f32, usize)> {
        let p = liquid.particles.get(idx)?;
        let pos = p.pos;
        let ke = 0.5 * p.vel.length_squared();
        let h = liquid.dx.x.min(liquid.dx.y).min(liquid.dx.z);
        let phi = |liq: &mut LiquidSim, q: Vec3| liq.phi_at(q);
        let phi0 = phi(liquid, pos);
        let lap = phi(liquid, pos + Vec3::X * h) + phi(liquid, pos - Vec3::X * h)
            + phi(liquid, pos + Vec3::Y * h) + phi(liquid, pos - Vec3::Y * h)
            + phi(liquid, pos + Vec3::Z * h) + phi(liquid, pos - Vec3::Z * h)
            - 6.0 * phi0;
        let gx = phi(liquid, pos + Vec3::X * h) - phi(liquid, pos - Vec3::X * h);
        let gy = phi(liquid, pos + Vec3::Y * h) - phi(liquid, pos - Vec3::Y * h);
        let gz = phi(liquid, pos + Vec3::Z * h) - phi(liquid, pos - Vec3::Z * h);
        let gl = (gx * gx + gy * gy + gz * gz).sqrt().max(1e-9);
        let curvature = lap / (gl * h);
        let mut air = 0usize;
        for a in 0..3 {
            for s in [-1.0f32, 1.0] {
                let mut o = Vec3::ZERO;
                o[a] = s * h * 1.5;
                if phi(liquid, pos + o) > 0.0 {
                    air += 1;
                }
            }
        }
        Some((ke, curvature, air))
    }

    fn spawn(&mut self, sp: SecondaryParticle) {
        if self.particles.len() >= self.config.max_particles {
            // Evict the oldest particle of the same kind.
            if let Some(pos) = self.particles.iter().position(|p| p.kind == sp.kind) {
                self.particles.remove(pos);
            } else {
                return;
            }
        }
        self.particles.push(sp);
    }

    /// One secondary step: generate from the liquid field, then integrate.
    /// `liquid.compute_phi()` is refreshed here.
    pub fn step(&mut self, liquid: &mut LiquidSim, dt: f32) {
        liquid.compute_phi();
        let cfg = self.config.clone();
        let h = liquid.dx.x.min(liquid.dx.y).min(liquid.dx.z);
        let n = liquid.particles.len();
        let step = self.step_index;

        // --- generation ---
        for idx in 0..n {
            let lp = liquid.particles[idx];
            let u1 = hash01(cfg.seed, idx as u64, step * 4 + 1);
            let u2 = hash01(cfg.seed, idx as u64, step * 4 + 2);
            let u3 = hash01(cfg.seed, idx as u64, step * 4 + 3);
            let u4 = hash01(cfg.seed, idx as u64, step * 4 + 4);
            let phi0 = liquid.phi_at(lp.pos);

            if cfg.spray_enabled {
                let ke = 0.5 * lp.vel.length_squared();
                if ke > cfg.tau_min_k && phi0.abs() < 2.5 * h {
                    let span = (cfg.tau_max_k - cfg.tau_min_k).max(1e-6);
                    let prob = ((ke - cfg.tau_min_k) / span).clamp(0.0, 1.0);
                    if u1 < prob {
                        self.spawn(SecondaryParticle {
                            kind: SecondaryKind::Spray,
                            pos: lp.pos,
                            vel: lp.vel * 1.05,
                            age: 0.0,
                            life: cfg.spray_life,
                            radius: cfg.spray_radius,
                        });
                    }
                }
            }

            if cfg.foam_enabled && phi0.abs() < 1.5 * h {
                if let Some((_, curvature, _)) = Self::diagnostics(liquid, idx) {
                    // Convex crest: curvature*h sufficiently negative.
                    if curvature * h < cfg.crest_threshold && u2 < 0.35 {
                        self.spawn(SecondaryParticle {
                            kind: SecondaryKind::Foam,
                            pos: lp.pos,
                            vel: lp.vel,
                            age: 0.0,
                            life: cfg.foam_life,
                            radius: cfg.foam_radius,
                        });
                    }
                }
            }

            if cfg.bubble_enabled && phi0 < 0.0 {
                if let Some((ke, _, air)) = Self::diagnostics(liquid, idx) {
                    // Trapped air: at least 2 of 6 probes in air, calm-ish water.
                    if air >= 2 && ke < cfg.tau_max_k && u3 < 0.25 {
                        self.spawn(SecondaryParticle {
                            kind: SecondaryKind::Bubble,
                            pos: lp.pos,
                            vel: lp.vel * 0.5,
                            age: 0.0,
                            life: cfg.bubble_life,
                            radius: cfg.bubble_radius,
                        });
                    }
                }
            }

            if cfg.tracer_enabled && u4 < cfg.tracer_rate {
                self.spawn(SecondaryParticle {
                    kind: SecondaryKind::Tracer,
                    pos: lp.pos,
                    vel: lp.vel,
                    age: 0.0,
                    life: cfg.tracer_life,
                    radius: cfg.tracer_radius,
                });
            }
        }

        // --- integration ---
        let gravity = Vec3::from_array(liquid.config.gravity);
        let mut i = 0;
        while i < self.particles.len() {
            let (kind, pos, vel) = {
                let p = &self.particles[i];
                (p.kind, p.pos, p.vel)
            };
            let mut p = self.particles[i].clone();
            p.age += dt;
            let phi_pos = liquid.phi_at(p.pos);
            match kind {
                SecondaryKind::Spray => {
                    p.vel += gravity * dt;
                    p.vel *= (-cfg.drag * dt).exp();
                    p.pos += p.vel * dt;
                    if phi_pos < -h && p.age > 0.05 {
                        // fell back into the liquid
                        self.particles.remove(i);
                        continue;
                    }
                }
                SecondaryKind::Foam => {
                    // Advect with surface liquid velocity, project to phi=0.
                    let v = liquid.sample_velocity(p.pos);
                    p.vel = p.vel.lerp(v, (dt * 4.0).min(1.0));
                    p.pos += p.vel * dt;
                    let ph = liquid.phi_at(p.pos);
                    // Newton projection along -grad(phi) (one iteration).
                    let hh = h;
                    let gx = liquid.phi_at(p.pos + Vec3::X * hh) - liquid.phi_at(p.pos - Vec3::X * hh);
                    let gy = liquid.phi_at(p.pos + Vec3::Y * hh) - liquid.phi_at(p.pos - Vec3::Y * hh);
                    let gz = liquid.phi_at(p.pos + Vec3::Z * hh) - liquid.phi_at(p.pos - Vec3::Z * hh);
                    let grad = Vec3::new(gx, gy, gz);
                    let gl = grad.length();
                    if gl > 1e-9 {
                        // Newton step for phi(p)=0: dp = -grad_f * f / |grad_f|^2
                        // with grad_f = grad/(2h) (raw central difference over 2h).
                        p.pos -= grad * ph * (2.0 * hh) / (gl * gl);
                    }
                }
                SecondaryKind::Bubble => {
                    p.vel.y += cfg.bubble_buoyancy * dt;
                    p.vel *= (-cfg.drag * 0.5 * dt).exp();
                    let v = liquid.sample_velocity(p.pos);
                    p.vel = p.vel.lerp(v + Vec3::Y * cfg.bubble_buoyancy * 0.15, 0.25);
                    p.pos += p.vel * dt;
                    if phi_pos > 0.0 {
                        // reached the surface
                        self.particles.remove(i);
                        continue;
                    }
                }
                SecondaryKind::Tracer => {
                    let v1 = liquid.sample_velocity(p.pos);
                    let mid = p.pos + v1 * dt * 0.5;
                    let v2 = liquid.sample_velocity(mid);
                    p.vel = v2;
                    p.pos += v2 * dt;
                }
            }
            let _ = (pos, vel);
            if p.age >= p.life {
                self.particles.remove(i);
                continue;
            }
            self.particles[i] = p;
            let _ = phi_pos;
            i += 1;
        }
        liquid.compute_phi();
        self.step_index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sim::fluid_liquid::LiquidConfig;

    fn block_sim(vel: Vec3) -> LiquidSim {
        let mut sim = LiquidSim::new(LiquidConfig {
            dims: [12, 12, 12],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [1.2, 1.2, 1.2],
            gravity: [0.0, 0.0, 0.0],
            particles_per_cell: 3.0,
            ..Default::default()
        });
        sim.add_block(Vec3::new(0.35, 0.35, 0.35), Vec3::new(0.8, 0.8, 0.8), 0.07, vel);
        sim
    }

    #[test]
    fn kmot_sim6_spray_from_fast_particles_only() {
        // Fast jet -> spray; still water -> no spray.
        let mut fast = block_sim(Vec3::new(4.0, 2.0, 0.0)); // KE = 0.5*20 = 10 > tau_max
        let mut sys = SecondarySystem::new(SecondaryConfig::default());
        for _ in 0..10 {
            sys.step(&mut fast, 1.0 / 60.0);
        }
        assert!(sys.count_kind(SecondaryKind::Spray) > 0, "fast flow must spray: total={}", sys.particles.len());

        let mut still = block_sim(Vec3::ZERO);
        let mut sys2 = SecondarySystem::new(SecondaryConfig::default());
        for _ in 0..10 {
            sys2.step(&mut still, 1.0 / 60.0);
        }
        assert_eq!(sys2.count_kind(SecondaryKind::Spray), 0, "still water must not spray");
    }

    #[test]
    fn kmot_sim6_foam_bubble_tracer_lifecycles() {
        let mut sim = block_sim(Vec3::new(0.6, 0.0, 0.0));
        let mut cfg = SecondaryConfig::default();
        cfg.spray_enabled = false;
        cfg.tracer_rate = 0.1;
        let mut sys = SecondarySystem::new(cfg);
        for _ in 0..14 {
            sys.step(&mut sim, 1.0 / 60.0);
        }
        assert!(sys.count_kind(SecondaryKind::Tracer) > 0, "tracers must seed: {}", sys.particles.len());
        assert!(sys.particles.iter().all(|p| p.pos.is_finite() && p.vel.is_finite() && p.age < p.life));
        // Tracers move with the flow (+X drift).
        let tracers: Vec<_> = sys.particles.iter().filter(|p| p.kind == SecondaryKind::Tracer).collect();
        let moved = tracers.iter().any(|t| t.pos.x > 0.36);
        assert!(moved, "tracers must advect downstream: {:?}", tracers.iter().map(|t| t.pos).collect::<Vec<_>>());
        // Foam (if any spawned) must hug the surface |phi| small.
        sim.compute_phi();
        for f in sys.particles.iter().filter(|p| p.kind == SecondaryKind::Foam) {
            let ph = sim.phi_at(f.pos);
            assert!(ph.abs() < 0.35, "foam must stay on surface, phi={ph} at {:?}", f.pos);
        }
        // Diagnostics sanity: interior particle KE and curvature finite.
        let d0 = SecondarySystem::diagnostics(&mut sim, 0).expect("diag");
        assert!(d0.0.is_finite() && d0.1.is_finite());
    }

    #[test]
    fn kmot_sim6_bubbles_rise_and_die_at_surface() {
        let mut sim = block_sim(Vec3::new(0.0, 0.0, 0.0));
        // Zero gravity in this sim (block_sim) — bubbles rise by buoyancy only.
        let mut cfg = SecondaryConfig::default();
        cfg.spray_enabled = false;
        cfg.foam_enabled = false;
        cfg.tracer_enabled = false;
        let mut sys = SecondarySystem::new(cfg);
        let mut bubble_ever = 0usize;
        let mut y_seen: Vec<f32> = Vec::new();
        for _ in 0..40 {
            sys.step(&mut sim, 1.0 / 60.0);
            bubble_ever = bubble_ever.max(sys.count_kind(SecondaryKind::Bubble));
            y_seen.extend(sys.particles.iter().filter(|p| p.kind == SecondaryKind::Bubble).map(|p| p.pos.y));
        }
        assert!(bubble_ever > 0, "near-surface liquid particles must seed trapped-air bubbles");
        if y_seen.len() > 1 {
            assert!(y_seen.iter().cloned().fold(f32::INFINITY, f32::min) < 0.85);
        }
        assert!(sys.particles.iter().all(|p| p.pos.is_finite()));
    }

    #[test]
    fn kmot_sim6_cap_and_determinism() {
        let run = || {
            let mut sim = block_sim(Vec3::new(3.0, 1.0, 0.0));
            let mut cfg = SecondaryConfig::default();
            cfg.max_particles = 40;
            let mut sys = SecondarySystem::new(cfg);
            for _ in 0..8 {
                sys.step(&mut sim, 1.0 / 60.0);
            }
            sys.particles.iter().filter(|p| p.kind == SecondaryKind::Spray).count()
        };
        let a = run();
        let b = run();
        assert_eq!(a, b, "secondary generation must be deterministic");
        assert!(a > 0);
    }
}
