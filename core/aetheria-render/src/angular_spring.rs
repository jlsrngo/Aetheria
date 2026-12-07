//! Stateless Chained Angular Pendulum Bone Springs (adapted from AniCraft ADR 0084).
//!
//! Each sprung bone carries a pitch/roll angular offset `phi` off its keyed local rotation, driven by
//! joint linear acceleration perpendicular to the bone plus keyed angular acceleration, integrated
//! with unconditionally stable 4-substep Backward Euler over a bounded tapered lookback window.
//! Zero mutable simulation state is stored, so random timeline scrubbing is 100% bit-deterministic.

use crate::schema::BoneSpringSpec;
use crate::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Integration substeps per sampled frame (matches AniCraft backward-Euler stability).
const SUBSTEPS: u32 = 4;
/// Bounded lookback frames (at 24fps, 14 frames = ~0.58s, fast & smoothly tapered).
const LOOKBACK_FRAMES: usize = 14;

#[derive(Debug, Clone, Copy)]
pub struct AngularSpringConfig {
    pub bone: BoneId,
    /// Natural frequency control `0.0..=1.0` (maps 0.8 Hz .. 6.5 Hz).
    pub strength: f32,
    /// Damping ratio control `0.0..=1.0` (`~0.65` critical, `1.0` rigid).
    pub damping: f32,
    /// Maximum angular swing off keyed angle (radians).
    pub max_swing_rad: f32,
    /// Sensitivity multiplier for linear/angular inertial drive.
    pub gain: f32,
}

impl AngularSpringConfig {
    /// Natural default follow-through springs for lively human motion (Head + Forearms).
    pub fn default_human_rig() -> Vec<Self> {
        vec![
            Self {
                bone: BoneId::Head,
                strength: 0.44,
                damping: 0.62,
                max_swing_rad: 0.18,
                gain: 0.14,
            },
            Self {
                bone: BoneId::ForeArmL,
                strength: 0.48,
                damping: 0.64,
                max_swing_rad: 0.24,
                gain: 0.16,
            },
            Self {
                bone: BoneId::ForeArmR,
                strength: 0.48,
                damping: 0.64,
                max_swing_rad: 0.24,
                gain: 0.16,
            },
        ]
    }

    pub fn from_specs(specs: &[BoneSpringSpec]) -> Vec<Self> {
        if specs.is_empty() {
            return Self::default_human_rig();
        }
        specs
            .iter()
            .filter_map(|s| {
                let bone = BoneId::from_name(&s.bone)?;
                Some(Self {
                    bone,
                    strength: s.strength.clamp(0.0, 1.0),
                    damping: s.damping.clamp(0.0, 1.0),
                    max_swing_rad: s.max_swing_deg.to_radians().clamp(0.0, PI * 0.5),
                    gain: s.gain.clamp(0.0, 1.0),
                })
            })
            .collect()
    }
}

/// Natural angular frequency `omega` (rad/s) from normalized strength `0..=1`.
pub fn omega(strength: f32) -> f32 {
    TAU * 0.8 * 8.0f32.powf(strength.clamp(0.0, 1.0))
}

/// Damping ratio `zeta` from normalized damping `0..=1` (`1.0` disables oscillation).
pub fn zeta(damping: f32) -> f32 {
    let d = damping.clamp(0.0, 1.0);
    if d >= 0.999 {
        1e6
    } else {
        0.55 * d / (1.0 - d)
    }
}

/// Smooth cubic taper over the older half of the lookback window so leaving the window never pops.
pub fn window_taper(age: usize, window: usize) -> f32 {
    let x = age as f32 / window.max(1) as f32;
    if x <= 0.5 {
        return 1.0;
    }
    let s = ((x - 0.5) * 2.0).clamp(0.0, 1.0);
    1.0 - s * s * (3.0 - 2.0 * s)
}

#[derive(Clone, Copy, Default)]
struct PendulumState {
    phi_x: f32,
    vel_x: f32,
    phi_z: f32,
    vel_z: f32,
    prev_pos: Option<[Vec3; 2]>,
}

/// Evaluates stateless chained angular pendulum follow-through on `base_pose` at time `t`.
/// `sample_pose` must return the raw keyed `SkeletonPose` at arbitrary time `tau`.
pub fn apply_angular_springs<F>(
    base_pose: &mut SkeletonPose,
    t: f32,
    fps: f32,
    props: RigProportions,
    scale: f32,
    configs: &[AngularSpringConfig],
    sample_pose: F,
) where
    F: Fn(f32) -> SkeletonPose,
{
    if configs.is_empty() || t <= 1e-4 {
        return;
    }
    let dt = 1.0 / fps.clamp(12.0, 120.0);
    let steps = LOOKBACK_FRAMES.min(((t / dt).ceil() as usize).max(2));
    let mut states = vec![PendulumState::default(); configs.len()];

    for k in 0..=steps {
        let age = steps - k;
        let tau = (t - age as f32 * dt).max(0.0);
        let pose_tau = if age == 0 {
            base_pose.clone()
        } else {
            sample_pose(tau)
        };
        let skel = WorldSkeleton::solve(&pose_tau, props, scale);
        let weight = window_taper(age, steps);

        for (cfg, st) in configs.iter().zip(states.iter_mut()) {
            if cfg.strength <= 0.001 || cfg.damping >= 0.999 || cfg.max_swing_rad <= 1e-4 {
                continue;
            }
            let pos = skel.bone_pos(cfg.bone);
            let rot = skel.bone_rot(cfg.bone);
            let inv_rot = rot.inverse();

            if let Some([p1, p2]) = st.prev_pos {
                // Linear joint acceleration in bone-local frame drives pendulum lag perpendicular to bone axis
                let world_acc = (pos - p1 - (p1 - p2)) / (dt * dt);
                let local_acc = inv_rot * world_acc;
                // Bone length approximation (keeps response physically scaled across limb sizes)
                let bone_len = match cfg.bone {
                    BoneId::Head => (props.head_radius * 1.4 * scale).max(0.15),
                    BoneId::ForeArmL | BoneId::ForeArmR => (props.fore_arm_len * scale).max(0.12),
                    _ => 0.22 * scale,
                };
                // Hanging limbs (-Y) swing +pitch on +Z acceleration; upright Head (+Y) nods -pitch on +Z accel
                let dir_sign = match cfg.bone {
                    BoneId::Head | BoneId::Neck | BoneId::SpineUpper | BoneId::SpineLower => -1.0,
                    _ => 1.0,
                };
                let drive_x =
                    (dir_sign * local_acc.z / bone_len).clamp(-35.0, 35.0) * cfg.gain * weight;
                let drive_z =
                    (-dir_sign * local_acc.x / bone_len).clamp(-35.0, 35.0) * cfg.gain * weight;

                let w = omega(cfg.strength);
                let z = zeta(cfg.damping);
                let h = dt / SUBSTEPS as f32;
                let denom = 1.0 + h * 2.0 * z * w + h * h * w * w;

                for _ in 0..SUBSTEPS {
                    st.vel_x = (st.vel_x + h * (drive_x - w * w * st.phi_x)) / denom;
                    st.phi_x += h * st.vel_x;
                    st.vel_z = (st.vel_z + h * (drive_z - w * w * st.phi_z)) / denom;
                    st.phi_z += h * st.vel_z;
                }

                // Joint limit clamp stops swing cleanly without runaway energy
                if !st.phi_x.is_finite() || !st.vel_x.is_finite() {
                    st.phi_x = 0.0;
                    st.vel_x = 0.0;
                } else if st.phi_x.abs() > cfg.max_swing_rad {
                    st.phi_x = st.phi_x.clamp(-cfg.max_swing_rad, cfg.max_swing_rad);
                    st.vel_x = 0.0;
                }
                if !st.phi_z.is_finite() || !st.vel_z.is_finite() {
                    st.phi_z = 0.0;
                    st.vel_z = 0.0;
                } else if st.phi_z.abs() > cfg.max_swing_rad {
                    st.phi_z = st.phi_z.clamp(-cfg.max_swing_rad, cfg.max_swing_rad);
                    st.vel_z = 0.0;
                }
            }
            st.prev_pos = Some([pos, st.prev_pos.map_or(pos, |h| h[0])]);
        }
    }

    // Apply computed angular follow-through onto local rotations (respecting elbow anatomical flexion)
    for (cfg, st) in configs.iter().zip(states.iter()) {
        if st.phi_x.abs() < 1e-4 && st.phi_z.abs() < 1e-4 {
            continue;
        }
        let mut dx = st.phi_x;
        let dz = st.phi_z;
        // Forearms must not hyperextend backwards past straight
        if matches!(cfg.bone, BoneId::ForeArmL | BoneId::ForeArmR) {
            dx = dx.clamp(-cfg.max_swing_rad, cfg.max_swing_rad * 0.35);
        }
        let delta = Quat::from_euler(glam::EulerRot::YXZ, 0.0, dx, dz);
        let idx = cfg.bone.idx();
        base_pose.local_rot[idx] = (base_pose.local_rot[idx] * delta).normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angular_spring_is_deterministic_lags_sudden_stop_and_clamps_limits() {
        let props = RigProportions::default();
        let cfg = vec![AngularSpringConfig {
            bone: BoneId::Head,
            strength: 0.45,
            damping: 0.45,
            max_swing_rad: 0.22,
            gain: 0.25,
        }];
        let sample = |tau: f32| -> SkeletonPose {
            // Moves fast forward until t = 0.30s then stops abruptly
            let z = if tau < 0.30 { tau * 2.4 } else { 0.30 * 2.4 };
            SkeletonPose {
                root_pos: Vec3::new(0.0, 0.0, z),
                ..Default::default()
            }
        };

        let mut p1 = sample(0.36);
        apply_angular_springs(&mut p1, 0.36, 24.0, props, 1.0, &cfg, &sample);
        let mut p2 = sample(0.36);
        apply_angular_springs(&mut p2, 0.36, 24.0, props, 1.0, &cfg, &sample);

        // 1. Exact bit-determinism across random seeks
        assert_eq!(
            p1.local_rot[BoneId::Head.idx()],
            p2.local_rot[BoneId::Head.idx()]
        );

        // 2. Non-zero follow-through deflection right after sudden deceleration
        let angle = p1.local_rot[BoneId::Head.idx()].angle_between(Quat::IDENTITY);
        assert!(
            angle > 0.005,
            "expected visible angular follow-through, got {:.5}",
            angle
        );
        assert!(
            angle <= 0.225,
            "expected swing clamped to max_swing_rad, got {:.5}",
            angle
        );
    }
}
