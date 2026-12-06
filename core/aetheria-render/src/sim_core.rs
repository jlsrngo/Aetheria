//! Unified deterministic simulation core shared across rigid bodies, XPBD cloth,
//! soft bodies, and character secondary physics.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Honest execution mode reported by the simulation runtime and studio bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SimExecutionMode {
    #[default]
    Idle,
    LiveCpu,
    BakedPlayback,
}

/// Shared progress, mode, and invalidation state for simulation domains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimStatus {
    pub mode: SimExecutionMode,
    pub state_version: u64,
    pub active_step: usize,
    pub total_steps: usize,
    pub sim_time_sec: f32,
    pub cancelled: bool,
}

impl Default for SimStatus {
    fn default() -> Self {
        Self {
            mode: SimExecutionMode::Idle,
            state_version: 1,
            active_step: 0,
            total_steps: 0,
            sim_time_sec: 0.0,
            cancelled: false,
        }
    }
}

impl SimStatus {
    pub fn progress_fraction(&self) -> f32 {
        if self.total_steps == 0 {
            0.0
        } else {
            (self.active_step as f32 / self.total_steps as f32).clamp(0.0, 1.0)
        }
    }

    pub fn invalidate(&mut self) {
        self.state_version = self.state_version.wrapping_add(1).max(1);
        self.active_step = 0;
        self.sim_time_sec = 0.0;
        self.cancelled = false;
        self.mode = SimExecutionMode::Idle;
    }
}

/// Shared environmental force field (gravity + wind + traveling gust wave).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimForceField {
    pub gravity: [f32; 3],
    pub wind_accel: [f32; 3],
    pub wind_gust_amp: [f32; 3],
    pub wind_gust_hz: f32,
}

impl Default for SimForceField {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
            wind_accel: [0.0, 0.0, 0.0],
            wind_gust_amp: [0.0, 0.0, 0.0],
            wind_gust_hz: 1.4,
        }
    }
}

impl SimForceField {
    pub fn sample_acceleration(&self, t_sec: f32, phase_offset: f32) -> Vec3 {
        let phase = t_sec * self.wind_gust_hz * TAU + phase_offset;
        let gust = phase.sin();
        Vec3::from_array(self.gravity)
            + Vec3::from_array(self.wind_accel)
            + Vec3::from_array(self.wind_gust_amp) * gust
    }
}

/// Analytic collider proxy shapes shared between Rapier rigid bodies, character bones,
/// XPBD cloth, and soft-body solvers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SimColliderKind {
    Sphere {
        center: [f32; 3],
        radius: f32,
    },
    Capsule {
        a: [f32; 3],
        b: [f32; 3],
        radius: f32,
    },
    Box {
        center: [f32; 3],
        rotation_xyzw: [f32; 4],
        half_extents: [f32; 3],
    },
    Plane {
        point: [f32; 3],
        normal: [f32; 3],
    },
}

/// Shared collider proxy with deterministic ordering ID and surface friction/restitution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimColliderProxy {
    pub id: String,
    pub kind: SimColliderKind,
    pub friction: f32,
    pub restitution: f32,
}

impl SimColliderProxy {
    /// Projects a particle position (and previous Verlet position for tangential friction)
    /// outside this collider by at least `thickness`.
    pub fn project_point(&self, pos: Vec3, prev_pos: Vec3, thickness: f32) -> (Vec3, Vec3) {
        let friction = self.friction.clamp(0.0, 1.0);
        match &self.kind {
            SimColliderKind::Sphere { center, radius } => {
                let c = Vec3::from_array(*center);
                let min_d = (*radius).max(0.0) + thickness;
                let d = pos - c;
                let len2 = d.length_squared();
                if len2 < min_d * min_d {
                    let n = if len2 > 1e-10 {
                        d / len2.sqrt()
                    } else {
                        Vec3::Y
                    };
                    let corrected = c + n * min_d;
                    let new_prev = apply_surface_friction(corrected, prev_pos, n, friction);
                    return (corrected, new_prev);
                }
            }
            SimColliderKind::Capsule { a, b, radius } => {
                let pa = Vec3::from_array(*a);
                let pb = Vec3::from_array(*b);
                let ab = pb - pa;
                let ab_len2 = ab.length_squared().max(1e-8);
                let t = ((pos - pa).dot(ab) / ab_len2).clamp(0.0, 1.0);
                let closest = pa + ab * t;
                let min_d = (*radius).max(0.0) + thickness;
                let d = pos - closest;
                let len2 = d.length_squared();
                if len2 < min_d * min_d {
                    let n = if len2 > 1e-10 {
                        d / len2.sqrt()
                    } else {
                        Vec3::Y
                    };
                    let corrected = closest + n * min_d;
                    let new_prev = apply_surface_friction(corrected, prev_pos, n, friction);
                    return (corrected, new_prev);
                }
            }
            SimColliderKind::Box {
                center,
                rotation_xyzw,
                half_extents,
            } => {
                let c = Vec3::from_array(*center);
                let q = Quat::from_xyzw(
                    rotation_xyzw[0],
                    rotation_xyzw[1],
                    rotation_xyzw[2],
                    rotation_xyzw[3],
                )
                .normalize();
                let he = Vec3::from_array(*half_extents).max(Vec3::splat(1e-4))
                    + Vec3::splat(thickness);
                let local = q.inverse() * (pos - c);
                if local.x.abs() < he.x && local.y.abs() < he.y && local.z.abs() < he.z {
                    let dx = he.x - local.x.abs();
                    let dy = he.y - local.y.abs();
                    let dz = he.z - local.z.abs();
                    let mut pushed = local;
                    let local_n = if dx <= dy && dx <= dz {
                        let s = if local.x >= 0.0 { 1.0 } else { -1.0 };
                        pushed.x = s * he.x;
                        Vec3::new(s, 0.0, 0.0)
                    } else if dy <= dz {
                        let s = if local.y >= 0.0 { 1.0 } else { -1.0 };
                        pushed.y = s * he.y;
                        Vec3::new(0.0, s, 0.0)
                    } else {
                        let s = if local.z >= 0.0 { 1.0 } else { -1.0 };
                        pushed.z = s * he.z;
                        Vec3::new(0.0, 0.0, s)
                    };
                    let world_n = (q * local_n).normalize_or_zero();
                    let corrected = c + q * pushed;
                    let new_prev = apply_surface_friction(corrected, prev_pos, world_n, friction);
                    return (corrected, new_prev);
                }
            }
            SimColliderKind::Plane { point, normal } => {
                let p0 = Vec3::from_array(*point);
                let n = Vec3::from_array(*normal).normalize_or_zero();
                if n.length_squared() > 1e-8 {
                    let signed_dist = (pos - p0).dot(n);
                    if signed_dist < thickness {
                        let corrected = pos + n * (thickness - signed_dist);
                        let new_prev = apply_surface_friction(corrected, prev_pos, n, friction);
                        return (corrected, new_prev);
                    }
                }
            }
        }
        (pos, prev_pos)
    }
}

fn apply_surface_friction(corrected: Vec3, prev_pos: Vec3, normal: Vec3, friction: f32) -> Vec3 {
    let disp = corrected - prev_pos;
    let tangent = disp - normal * disp.dot(normal);
    corrected - tangent * (1.0 - friction)
}

/// Deterministic fixed-timestep + substep scheduler shared by simulation domains.
#[derive(Debug, Clone)]
pub struct SimScheduler {
    pub fixed_dt: f32,
    pub substeps: usize,
    pub max_substeps_per_frame: usize,
    accumulator: f32,
    pub step_count: usize,
    pub sim_time_sec: f32,
    pub state_version: u64,
}

impl Default for SimScheduler {
    fn default() -> Self {
        Self::new(1.0 / 120.0, 2)
    }
}

impl SimScheduler {
    pub fn new(fixed_dt: f32, substeps: usize) -> Self {
        Self {
            fixed_dt: fixed_dt.clamp(1.0 / 480.0, 1.0 / 15.0),
            substeps: substeps.clamp(1, 16),
            max_substeps_per_frame: 32,
            accumulator: 0.0,
            step_count: 0,
            sim_time_sec: 0.0,
            state_version: 1,
        }
    }

    pub fn reset(&mut self) {
        self.accumulator = 0.0;
        self.step_count = 0;
        self.sim_time_sec = 0.0;
    }

    pub fn invalidate(&mut self) {
        self.reset();
        self.state_version = self.state_version.wrapping_add(1).max(1);
    }

    /// Advances simulation time by `frame_dt` in deterministic fixed steps, invoking `on_substep(sub_dt, sub_time_sec)`.
    /// Returns the number of fixed steps executed.
    pub fn advance<F>(&mut self, frame_dt: f32, mut on_substep: F) -> usize
    where
        F: FnMut(f32, f32),
    {
        if !frame_dt.is_finite() || frame_dt <= 0.0 {
            return 0;
        }
        self.accumulator += frame_dt;
        let sub_dt = self.fixed_dt / self.substeps as f32;
        let mut executed = 0usize;
        while self.accumulator + 1e-6 >= self.fixed_dt && executed < self.max_substeps_per_frame {
            self.accumulator = (self.accumulator - self.fixed_dt).max(0.0);
            for s in 0..self.substeps {
                let sub_t = self.sim_time_sec + (s + 1) as f32 * sub_dt;
                on_substep(sub_dt, sub_t);
            }
            self.step_count += 1;
            self.sim_time_sec = self.step_count as f32 * self.fixed_dt;
            executed += 1;
        }
        executed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_is_deterministic_across_frame_dt_splits() {
        let mut a = SimScheduler::new(1.0 / 120.0, 2);
        let mut b = SimScheduler::new(1.0 / 120.0, 2);
        let mut sum_a = 0.0f32;
        let mut sum_b = 0.0f32;

        // 0.5s simulated in 30Hz vs 60Hz chunks
        for _ in 0..15 {
            a.advance(1.0 / 30.0, |sub_dt, _| sum_a += sub_dt);
        }
        for _ in 0..30 {
            b.advance(1.0 / 60.0, |sub_dt, _| sum_b += sub_dt);
        }

        assert_eq!(a.step_count, 60);
        assert_eq!(b.step_count, 60);
        assert!((sum_a - 0.5).abs() < 1e-4);
        assert!((sum_a - sum_b).abs() < 1e-5);
    }

    #[test]
    fn collider_proxies_resolve_penetration_and_preserve_thickness() {
        let sphere = SimColliderProxy {
            id: "s".to_string(),
            kind: SimColliderKind::Sphere {
                center: [0.0, 1.0, 0.0],
                radius: 0.5,
            },
            friction: 0.3,
            restitution: 0.0,
        };
        let (p, _) = sphere.project_point(Vec3::new(0.0, 1.2, 0.0), Vec3::new(0.0, 1.2, 0.0), 0.02);
        assert!((p.distance(Vec3::new(0.0, 1.0, 0.0)) - 0.52).abs() < 1e-4);

        let obb = SimColliderProxy {
            id: "b".to_string(),
            kind: SimColliderKind::Box {
                center: [0.0, 0.0, 0.0],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                half_extents: [1.0, 0.5, 1.0],
            },
            friction: 0.4,
            restitution: 0.0,
        };
        let (bp, _) = obb.project_point(Vec3::new(0.1, 0.4, 0.1), Vec3::new(0.1, 0.4, 0.1), 0.01);
        assert!((bp.y - 0.51).abs() < 1e-4);
    }

    #[test]
    fn status_invalidate_bumps_version_and_resets_counters() {
        let mut st = SimStatus {
            mode: SimExecutionMode::LiveCpu,
            state_version: 3,
            active_step: 42,
            total_steps: 100,
            sim_time_sec: 1.5,
            cancelled: true,
        };
        assert!((st.progress_fraction() - 0.42).abs() < 1e-5);
        st.invalidate();
        assert_eq!(st.state_version, 4);
        assert_eq!(st.active_step, 0);
        assert_eq!(st.mode, SimExecutionMode::Idle);
        assert!(!st.cancelled);
    }
}
