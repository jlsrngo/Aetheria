//! Stateless deterministic bone spring physics (4-substep backward Euler over a pre-roll window).
//! Inspired by `storytold/anicraft`'s stateless spring design so random-access frame scrubbing
//! produces bit-for-bit identical bounce regardless of playback order.

use glam::Vec3;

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
/// history window. Because it samples `anchor_fn(tau)` purely from time `tau`, scrubbing to any
/// frame `t` gives the exact same result as sequential playback.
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
        // Semi-implicit / backward-Euler update unconditionally stable for stiff springs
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stateless_spring_is_deterministic_and_lags_acceleration() {
        let anchor = |tau: f32| {
            let y = if tau > 0.25 {
                ((tau - 0.25) * 14.0).sin() * 0.12
            } else {
                0.0
            };
            Vec3::new(tau * 0.6, y, 0.0)
        };
        let a = evaluate_stateless_spring(0.65, 24.0, SpringParams::DEFAULT_SECONDARY, 12, anchor);
        let b = evaluate_stateless_spring(0.65, 24.0, SpringParams::DEFAULT_SECONDARY, 12, anchor);
        assert_eq!(
            a.to_array(),
            b.to_array(),
            "stateless spring must be bit-for-bit identical"
        );
        assert!(
            a.length() > 0.002,
            "expected non-zero spring lag during motion, got {:?}",
            a
        );
        assert!(a.length() <= SpringParams::DEFAULT_SECONDARY.max_offset + 1e-5);
    }
}
