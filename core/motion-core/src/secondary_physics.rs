//! Deterministic Secondary Animation Physics (`secondary_physics.rs`).
//!
//! Single-authority CPU physics module in `motion-core` holding:
//! - Ballistic gravity jump kinematics & volume-preserving squash-and-stretch (`evaluate_ballistic_jump`)
//! - Stateless 4-substep backward-Euler damped harmonic oscillator (`evaluate_stateless_spring`)
//! - Stateless chained angular pendulum integrator (`step_angular_pendulum_substeps`)
//! - VRM SpringBone Verlet strand & sphere/capsule collider projection (`evaluate_vrm_spring_bone_tip`)
//!
//! Previously duplicated inside `aetheria-render`; consolidated here so `aetheria-render`
//! remains a pure GPU renderer with zero physics solvers (`docs/RENDER.md`, `docs/MOTION.md`).

use glam::Vec3;
use std::f32::consts::TAU;

pub const GRAVITY_M_S2: f32 = 9.81;

// ============================================================================
// 1. BALLISTIC GRAVITY JUMP & VOLUME-PRESERVING SQUASH-AND-STRETCH
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct BallisticJumpSample {
    /// Pelvis vertical offset in meters (`< 0` crouch/landing squash, `> 0` airborne height).
    pub pelvis_y: f32,
    /// Vertical velocity in m/s (`> 0` rising, `< 0` falling).
    pub vel_y: f32,
    /// Airborne foot lift height above floor in meters (`0` when grounded).
    pub foot_air_y: f32,
    /// True when character is in parabolic free-fall flight.
    pub airborne: bool,
    /// Forward torso lean angle in radians (crouches forward on wind-up & landing, opens in air).
    pub torso_lean: f32,
    /// Volume-preserving squash & stretch multiplier `(sx, sy, sz)` with `sx * sy * sz ≈ 1.0`.
    pub squash_stretch: Vec3,
}

/// Builds a volume-preserving squash & stretch vector from vertical stretch factor `sy` (`0.84..=1.16`).
pub fn volume_preserving_squash(sy: f32) -> Vec3 {
    let sy = sy.clamp(0.84, 1.16);
    let sxz = (1.0 / sy).sqrt();
    Vec3::new(sxz, sy, sxz)
}

/// Evaluates a physically grounded jump (`anticipation -> ballistic gravity flight -> landing impulse`)
/// over normalized beat progress `p in [0, 1]` and total beat duration `dur_sec`.
pub fn evaluate_ballistic_jump(p: f32, dur_sec: f32, scale: f32) -> BallisticJumpSample {
    let p = p.clamp(0.0, 1.0);
    let dur = dur_sec.max(0.45);
    let antic_end = 0.20f32;
    let land_start = 0.78f32;

    if p < antic_end {
        let u = p / antic_end;
        let s = u * u * (3.0 - 2.0 * u);
        let crouch = -0.145 * scale * s;
        BallisticJumpSample {
            pelvis_y: crouch,
            vel_y: 0.0,
            foot_air_y: 0.0,
            airborne: false,
            torso_lean: 0.30 * s,
            squash_stretch: volume_preserving_squash(1.0 - 0.09 * s),
        }
    } else if p <= land_start {
        let air_dur = ((land_start - antic_end) * dur).clamp(0.32, 0.72);
        let u = (p - antic_end) / (land_start - antic_end);
        let tau = u * air_dur;
        let g = GRAVITY_M_S2;
        let v0 = 0.5 * g * air_dur;
        let raw_y = (v0 * tau - 0.5 * g * tau * tau).max(0.0);
        let max_h = 0.44 * scale;
        let peak_raw = (0.5 * v0 * v0 / g).max(1e-4);
        let y_scale = (max_h / peak_raw).min(1.0);
        let air_y = raw_y * y_scale;
        let vel_y = (v0 - g * tau) * y_scale;
        let v_norm = (vel_y.abs() / (v0 * y_scale).max(0.2)).clamp(0.0, 1.0);

        let sy = 1.0 + 0.09 * v_norm;
        let launch_blend = (u / 0.12).clamp(0.0, 1.0);
        let pelvis_y = (-0.145 * scale) * (1.0 - launch_blend) + air_y;
        let knee_tuck = (u * std::f32::consts::PI).sin().powf(1.2) * 0.14 * scale;
        let foot_air_y = (air_y * 0.92 + knee_tuck).max(0.0);

        BallisticJumpSample {
            pelvis_y,
            vel_y,
            foot_air_y,
            airborne: air_y > 0.015 * scale,
            torso_lean: 0.24 * (1.0 - u) - 0.08 * (u * std::f32::consts::PI).sin() + 0.16 * u,
            squash_stretch: volume_preserving_squash(sy),
        }
    } else {
        let u = (p - land_start) / (1.0 - land_start);
        let impact = (u * std::f32::consts::PI).sin() * (-1.6 * u).exp();
        let dip = -0.175 * scale * impact;
        let squash_sy = 1.0 - 0.11 * impact;
        BallisticJumpSample {
            pelvis_y: dip,
            vel_y: 0.0,
            foot_air_y: 0.0,
            airborne: false,
            torso_lean: 0.34 * impact,
            squash_stretch: volume_preserving_squash(squash_sy),
        }
    }
}

// ============================================================================
// 2. STATELESS BACKWARD-EULER DAMPED HARMONIC SPRING
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub max_offset: f32,
    pub gravity_sag: f32,
}

impl SpringParams {
    /// Default damped spring constant for secondary attachments (N/m, N·s/m, kg, m, m).
    pub const DEFAULT_SECONDARY: Self = Self {
        stiffness: 150.0,
        damping: 14.0,
        mass: 1.0,
        max_offset: 0.055,
        gravity_sag: -0.004,
    };

    /// Stiffer secondary spring for lightweight chest/collar accessories (N/m, N·s/m, kg, m, m).
    pub const BOWTIE: Self = Self {
        stiffness: 220.0,
        damping: 16.0,
        mass: 0.8,
        max_offset: 0.025,
        gravity_sag: -0.002,
    };
}

/// Evaluates deterministic secondary-motion world offset at time `t` by integrating a damped
/// harmonic oscillator with 4 backward-Euler substeps per frame across a fixed `pre_roll_frames`
/// history window.
pub fn evaluate_stateless_spring<F>(
    t: f32,
    fps: f32,
    params: SpringParams,
    pre_roll_frames: usize,
    anchor_fn: F,
) -> Vec3
where
    F: Fn(f32) -> Vec3,
{
    let frame_dt = (1.0 / fps.max(12.0)).min(1.0 / 12.0);
    let steps = pre_roll_frames.clamp(4, 24);
    let substeps = 4usize;

    let t_start = (t - frame_dt * steps as f32).max(0.0);
    let mut pos = anchor_fn(t_start);
    let mut vel = Vec3::ZERO;

    let omega_sq = (params.stiffness / params.mass.max(0.1)).max(1.0);
    let c = (params.damping / params.mass.max(0.1)).max(0.1);
    let total_sub = steps * substeps;
    let span = (t - t_start).max(0.0);
    if span < 1e-6 {
        return Vec3::new(0.0, params.gravity_sag, 0.0);
    }
    let dt = span / total_sub as f32;
    let denom = 1.0 + c * dt + omega_sq * dt * dt;

    for s in 1..=total_sub {
        let tau = t_start + dt * s as f32;
        let target = anchor_fn(tau);
        let accel = omega_sq * (target - pos) - c * vel;
        vel = (vel + accel * dt) / denom;
        pos += vel * dt;
    }

    let current_anchor = anchor_fn(t);
    let mut offset = pos - current_anchor + Vec3::new(0.0, params.gravity_sag, 0.0);
    let len = offset.length();
    if len > params.max_offset {
        offset = offset * (params.max_offset / len);
    }
    offset
}

// ============================================================================
// 3. CHAINED ANGULAR PENDULUM INTEGRATOR
// ============================================================================

/// Natural angular frequency `omega` (rad/s) from normalized strength `0..=1`.
pub fn angular_omega(strength: f32) -> f32 {
    TAU * 0.8 * 8.0f32.powf(strength.clamp(0.0, 1.0))
}

/// Damping ratio `zeta` from normalized damping `0..=1` (`1.0` disables oscillation).
pub fn angular_zeta(damping: f32) -> f32 {
    let d = damping.clamp(0.0, 1.0);
    if d >= 0.999 {
        1e6
    } else {
        0.55 * d / (1.0 - d)
    }
}

/// Smooth cubic taper over the older half of the lookback window so leaving the window never pops.
pub fn angular_window_taper(age: usize, window: usize) -> f32 {
    let x = age as f32 / window.max(1) as f32;
    if x <= 0.5 {
        return 1.0;
    }
    let s = ((x - 0.5) * 2.0).clamp(0.0, 1.0);
    1.0 - s * s * (3.0 - 2.0 * s)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AngularPendulumState {
    pub phi_x: f32,
    pub vel_x: f32,
    pub phi_z: f32,
    pub vel_z: f32,
}

/// Advances a 2-axis angular pendulum oscillator by one frame (`dt`) using backward-Euler substeps
/// and hard angular swing clamping.
pub fn step_angular_pendulum_substeps(
    state: &mut AngularPendulumState,
    drive_x: f32,
    drive_z: f32,
    strength: f32,
    damping: f32,
    max_swing_rad: f32,
    dt: f32,
    substeps: u32,
) {
    let w = angular_omega(strength);
    let z = angular_zeta(damping);
    let sub = substeps.max(1);
    let h = dt / sub as f32;
    let denom = 1.0 + h * 2.0 * z * w + h * h * w * w;

    for _ in 0..sub {
        state.vel_x = (state.vel_x + h * (drive_x - w * w * state.phi_x)) / denom;
        state.phi_x += h * state.vel_x;
        state.vel_z = (state.vel_z + h * (drive_z - w * w * state.phi_z)) / denom;
        state.phi_z += h * state.vel_z;
    }

    if !state.phi_x.is_finite() || !state.vel_x.is_finite() {
        state.phi_x = 0.0;
        state.vel_x = 0.0;
    } else if state.phi_x.abs() > max_swing_rad {
        state.phi_x = state.phi_x.clamp(-max_swing_rad, max_swing_rad);
        state.vel_x = 0.0;
    }
    if !state.phi_z.is_finite() || !state.vel_z.is_finite() {
        state.phi_z = 0.0;
        state.vel_z = 0.0;
    } else if state.phi_z.abs() > max_swing_rad {
        state.phi_z = state.phi_z.clamp(-max_swing_rad, max_swing_rad);
        state.vel_z = 0.0;
    }
}

// ============================================================================
// 4. VRM SPRINGBONE VERLET CHAIN & COLLIDER PROJECTION
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct SpringBoneCollider {
    pub head: Vec3,
    pub tail: Option<Vec3>,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct SpringBoneJointParams {
    pub base_pos: Vec3,
    pub rest_world_dir: Vec3,
    pub bone_length: f32,
    pub stiffness: f32,
    pub drag_force: f32,
    pub gravity_power: f32,
    pub gravity_dir: Vec3,
    pub hit_radius: f32,
    pub joint_index: usize,
    pub phase_seed: f32,
}

/// Pushes a spring-bone tip outside all world-space sphere/capsule colliders while preserving
/// exact bone length from `base_pos`.
pub fn push_spring_tip_out_of_colliders(
    tip: Vec3,
    base_pos: Vec3,
    len: f32,
    hit_radius: f32,
    colliders: &[SpringBoneCollider],
) -> Vec3 {
    if colliders.is_empty() {
        return tip;
    }
    let mut cur = tip;
    for col in colliders {
        let closest = if let Some(tail) = col.tail {
            let ab = tail - col.head;
            let ab_sq = ab.length_squared();
            if ab_sq > 1e-6 {
                let t = ((cur - col.head).dot(ab) / ab_sq).clamp(0.0, 1.0);
                col.head + ab * t
            } else {
                col.head
            }
        } else {
            col.head
        };
        let min_r = col.radius + hit_radius;
        let diff = cur - closest;
        let dist = diff.length();
        if dist < min_r {
            let push_n = if dist > 1e-5 {
                diff / dist
            } else {
                let fallback = (base_pos - closest).normalize_or_zero();
                if fallback.length_squared() > 1e-4 {
                    fallback
                } else {
                    Vec3::Z
                }
            };
            cur = closest + push_n * min_r;
        }
    }
    let dir = (cur - base_pos).normalize_or_zero();
    if dir.length_squared() > 1e-4 {
        base_pos + dir * len
    } else {
        tip
    }
}

/// Evaluates deterministic stateless pre-warmed Verlet spring-bone tip position at `t_sec`
/// with wind gusts, walk bounce, actor inertia, gravity, stiffness restore, and collider pushout.
pub fn evaluate_vrm_spring_bone_tip(
    params: &SpringBoneJointParams,
    actor_world_vel: Vec3,
    t_sec: f32,
    colliders: &[SpringBoneCollider],
) -> Vec3 {
    const STATELESS_STEPS: usize = 40;
    const STATELESS_DT: f32 = 1.0 / 60.0;
    let start_t = (t_sec - (STATELESS_STEPS as f32) * STATELESS_DT).max(0.0);

    let len = params.bone_length.max(0.05);
    let depth_gain = 1.0 + (params.joint_index as f32) * 0.28;
    let walk_speed = actor_world_vel.length().clamp(0.0, 3.2);
    let drag_rate = (params.drag_force * 14.0).clamp(1.5, 22.0);
    let damp = (-drag_rate * STATELESS_DT).exp().clamp(0.30, 0.96);

    let mut prev_tip = params.base_pos + params.rest_world_dir * len;
    let mut tip = prev_tip;

    for step in 0..=STATELESS_STEPS {
        let tau = start_t + step as f32 * STATELESS_DT;
        let vel = (tip - prev_tip) * damp;
        prev_tip = tip;

        let gust_wave = (tau * 1.75 - params.joint_index as f32 * 0.52 + params.phase_seed).sin()
            * 0.72
            + (tau * 2.95 - params.joint_index as f32 * 0.35 + params.phase_seed * 0.6).cos()
                * 0.28;
        let wind = Vec3::new(
            0.58 * gust_wave,
            0.16 * gust_wave.abs(),
            -0.68 * (0.40 + 0.60 * gust_wave.abs()),
        ) * depth_gain;
        let step_bounce = if walk_speed > 0.08 {
            Vec3::new(
                (tau * 3.6 - params.joint_index as f32 * 0.4 + params.phase_seed).cos()
                    * walk_speed
                    * 0.95,
                (tau * 7.2 - params.joint_index as f32 * 0.35).sin() * walk_speed * 1.45,
                0.0,
            ) * depth_gain
        } else {
            Vec3::ZERO
        };
        let vel_clamped = actor_world_vel.clamp_length_max(3.2);
        let inertia = Vec3::new(
            -vel_clamped.x * 2.15,
            -vel_clamped.y * 4.20,
            -vel_clamped.z * 2.15,
        ) * depth_gain;
        let grav = params.gravity_dir * (params.gravity_power * 3.4);
        let restore = params.rest_world_dir * (params.stiffness * 3.4);

        let next_tip = tip
            + vel
            + (restore + grav + inertia + wind + step_bounce) * (STATELESS_DT * STATELESS_DT);
        let dir = (next_tip - params.base_pos).normalize_or_zero();
        let raw_tip = params.base_pos
            + if dir.length_squared() > 1e-4 {
                dir * len
            } else {
                params.rest_world_dir * len
            };
        tip = push_spring_tip_out_of_colliders(
            raw_tip,
            params.base_pos,
            len,
            params.hit_radius,
            colliders,
        );
    }
    tip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballistic_jump_preserves_volume_and_reaches_airborne_apex() {
        let apex = evaluate_ballistic_jump(0.49, 0.8, 1.0);
        assert!(apex.airborne);
        assert!(apex.pelvis_y > 0.15);
        let vol = apex.squash_stretch.x * apex.squash_stretch.y * apex.squash_stretch.z;
        assert!((vol - 1.0).abs() < 1e-4);
    }

    #[test]
    fn stateless_spring_is_deterministic_and_bounded() {
        let anchor = |tau: f32| Vec3::new(tau * 0.5, (tau * 12.0).sin() * 0.1, 0.0);
        let a = evaluate_stateless_spring(0.65, 24.0, SpringParams::DEFAULT_SECONDARY, 12, anchor);
        let b = evaluate_stateless_spring(0.65, 24.0, SpringParams::DEFAULT_SECONDARY, 12, anchor);
        assert_eq!(a.to_array(), b.to_array());
        assert!(a.length() <= SpringParams::DEFAULT_SECONDARY.max_offset + 1e-5);
    }
}
