//! Analytic 2-Bone IK solver (legs & arms) with Pole Vector and y=0 Ground Lock.

use glam::{Quat, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct TwoBoneIkResult {
    pub mid_pos: Vec3,
    pub end_pos: Vec3,
    pub upper_rot: Quat,
    pub lower_rot: Quat,
}

/// Computes a quaternion that rotates local `+Y` (or `-Y` if `neg_y`) along `dir` while keeping local `+Z`
/// as aligned as possible with `hint_z`.
pub fn rotation_from_limb_axis(dir: Vec3, hint_z: Vec3, down_axis: bool) -> Quat {
    let y_axis = if down_axis {
        (-dir).normalize_or_zero()
    } else {
        dir.normalize_or_zero()
    };
    if y_axis.length_squared() < 1e-6 {
        return Quat::IDENTITY;
    }
    let mut z_axis = hint_z - y_axis * hint_z.dot(y_axis);
    if z_axis.length_squared() < 1e-6 {
        let fallback = if y_axis.z.abs() < 0.9 {
            Vec3::Z
        } else {
            Vec3::X
        };
        z_axis = fallback - y_axis * fallback.dot(y_axis);
    }
    z_axis = z_axis.normalize();
    let x_axis = y_axis.cross(z_axis).normalize();
    z_axis = x_axis.cross(y_axis).normalize();
    Quat::from_mat3(&glam::Mat3::from_cols(x_axis, y_axis, z_axis))
}

/// Analytic 2-bone IK solver delegating directly to `rig_core::bonedry_bridge::solve_two_bone_analytic_ik`
/// (`bonedry-solve` f64 Law of Cosines).
///
/// - `root`: world-space hip or shoulder joint position.
/// - `target`: desired world-space ankle or wrist position.
/// - `l1`: upper segment length (thigh / upper arm).
/// - `l2`: lower segment length (shin / forearm).
/// - `pole_dir`: world-space direction the knee (`+forward`) or elbow (`-forward`) should bend toward.
pub fn solve_two_bone_ik(
    root: Vec3,
    target: Vec3,
    l1: f32,
    l2: f32,
    pole_dir: Vec3,
) -> TwoBoneIkResult {
    let to_target = target - root;
    let raw_dist = to_target.length();
    let dir = if raw_dist > 1e-5 {
        to_target / raw_dist
    } else {
        Vec3::NEG_Y
    };
    let mut bend_axis = pole_dir - dir * pole_dir.dot(dir);
    if bend_axis.length_squared() < 1e-6 {
        let fallback = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        bend_axis = fallback - dir * fallback.dot(dir);
    }
    bend_axis = bend_axis.normalize();

    let res = rig_core::solve_two_bone_analytic_ik(
        root,
        l1.max(1e-4) as f64,
        l2.max(1e-4) as f64,
        target,
        root + bend_axis,
    );
    let mid_pos = Vec3::new(res.mid.x as f32, res.mid.y as f32, res.mid.z as f32);
    let end_pos = Vec3::new(res.end.x as f32, res.end.y as f32, res.end.z as f32);

    let upper_vec = (mid_pos - root).normalize_or_zero();
    let lower_vec = (end_pos - mid_pos).normalize_or_zero();

    let upper_rot = rotation_from_limb_axis(upper_vec, bend_axis, true);
    let lower_rot = rotation_from_limb_axis(lower_vec, bend_axis, true);

    TwoBoneIkResult {
        mid_pos,
        end_pos,
        upper_rot,
        lower_rot,
    }
}

/// Cone-limited N-bone FABRIK IK solver delegating to `rig_core::bonedry_bridge::solve_cone_limited_fabrik_chain`.
pub fn solve_cone_fabrik_ik(
    positions: &[Vec3],
    target: Vec3,
    max_cone_deg: Option<f64>,
    max_iterations: usize,
) -> (Vec<Vec3>, f64, bool) {
    rig_core::solve_cone_limited_fabrik_chain(positions, target, max_cone_deg, max_iterations)
}

/// Applies Ground Lock so a foot ankle target never penetrates below `floor_y + ankle_height`,
/// and when `locked` is true pins the sole tightly at `floor_y`.
pub fn apply_ground_lock(target: Vec3, floor_y: f32, ankle_height: f32, locked: bool) -> Vec3 {
    let min_y = floor_y + ankle_height;
    if locked {
        Vec3::new(target.x, min_y, target.z)
    } else {
        Vec3::new(target.x, target.y.max(min_y), target.z)
    }
}

/// Anatomical angular limits for a single joint in a multi-bone CCD IK chain (radians).
#[derive(Debug, Clone, Copy)]
pub struct JointLimits {
    pub min_pitch: f32,
    pub max_pitch: f32,
    pub min_yaw: f32,
    pub max_yaw: f32,
}

impl Default for JointLimits {
    fn default() -> Self {
        Self {
            min_pitch: -0.75,
            max_pitch: 0.75,
            min_yaw: -0.75,
            max_yaw: 0.75,
        }
    }
}

/// Cyclic Coordinate Descent (CCD) IK solver for arbitrary N-bone chains with per-joint
/// angular limits (adapted from AniCraft ADR 0043). Useful for multi-segment spine/neck reach
/// or articulated tails/props.
///
/// - `root`: world origin of bone 0.
/// - `bone_offsets`: local bind-pose offset vector for each segment (`len == N`).
/// - `limits`: per-joint pitch/yaw angular clamp (`len == N`).
/// - `target`: desired world-space position of the chain tip.
/// Returns solved local rotations (`len == N`) and final world-space joint positions (`len == N + 1`).
pub fn solve_ccd_ik_chain(
    root: Vec3,
    bone_offsets: &[Vec3],
    limits: &[JointLimits],
    target: Vec3,
    max_iters: usize,
) -> (Vec<Quat>, Vec<Vec3>) {
    let n = bone_offsets.len();
    let mut local_rots = vec![Quat::IDENTITY; n];
    if n == 0 {
        return (local_rots, vec![root]);
    }
    let mut positions = vec![Vec3::ZERO; n + 1];

    let fk = |rots: &[Quat], pos_out: &mut [Vec3]| {
        pos_out[0] = root;
        let mut acc_rot = Quat::IDENTITY;
        for i in 0..n {
            acc_rot = (acc_rot * rots[i]).normalize();
            pos_out[i + 1] = pos_out[i] + acc_rot * bone_offsets[i];
        }
    };

    fk(&local_rots, &mut positions);
    let iters = max_iters.clamp(1, 64);
    for _ in 0..iters {
        if positions[n].distance(target) < 0.002 {
            break;
        }
        // Sweep from distal joint back to root
        for i in (0..n).rev() {
            let joint_pos = positions[i];
            let to_end = (positions[n] - joint_pos).normalize_or_zero();
            let to_tgt = (target - joint_pos).normalize_or_zero();
            if to_end.length_squared() < 1e-6 || to_tgt.length_squared() < 1e-6 {
                continue;
            }
            let world_delta = Quat::from_rotation_arc(to_end, to_tgt);
            // Convert world delta into parent-local frame of joint `i`
            let mut parent_rot = Quat::IDENTITY;
            for r in &local_rots[..i] {
                parent_rot = (parent_rot * *r).normalize();
            }
            let local_delta = parent_rot.inverse() * world_delta * parent_rot;
            let next_rot = (local_delta * local_rots[i]).normalize();

            // Clamp Euler angles to anatomical joint limits
            let (mut yaw, mut pitch, roll) = next_rot.to_euler(glam::EulerRot::YXZ);
            if let Some(lim) = limits.get(i) {
                pitch = pitch.clamp(lim.min_pitch, lim.max_pitch);
                yaw = yaw.clamp(lim.min_yaw, lim.max_yaw);
            }
            local_rots[i] =
                Quat::from_euler(glam::EulerRot::YXZ, yaw, pitch, roll * 0.25).normalize();
            fk(&local_rots, &mut positions);
        }
    }

    (local_rots, positions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bone_ik_reaches_target_and_bends_toward_pole() {
        let l1 = 0.265;
        let l2 = 0.265;
        let ankle_h = 0.055;

        // Test walking contact/passing (pelvis y=0.52) and seated front (pelvis y=0.32)
        for (hip, target_raw) in [
            (Vec3::new(0.10, 0.52, 0.0), Vec3::new(0.10, ankle_h, 0.16)),
            (Vec3::new(0.10, 0.52, 0.0), Vec3::new(0.10, ankle_h, -0.14)),
            (Vec3::new(0.10, 0.32, -0.05), Vec3::new(0.10, ankle_h, 0.22)),
        ] {
            let target = apply_ground_lock(target_raw, 0.0, ankle_h, true);
            let res = solve_two_bone_ik(hip, target, l1, l2, Vec3::Z);
            let err = res.end_pos.distance(target);
            assert!(err < 0.001, "expected IK error < 1mm, got {:.5}m", err);
            assert!(
                (res.end_pos.y - ankle_h).abs() < 0.001,
                "expected ground-locked ankle height {}, got {}",
                ankle_h,
                res.end_pos.y
            );
            // Knee must bend forward (+Z) relative to line from hip to ankle
            let chord_mid = (hip + target) * 0.5;
            assert!(
                res.mid_pos.z >= chord_mid.z - 1e-4,
                "expected knee bent forward (+Z): mid={:?} chord={:?}",
                res.mid_pos,
                chord_mid
            );
        }
    }

    #[test]
    fn ccd_ik_chain_reaches_target_within_joint_limits() {
        let offsets = [
            Vec3::new(0.0, 0.20, 0.0),
            Vec3::new(0.0, 0.20, 0.0),
            Vec3::new(0.0, 0.20, 0.0),
        ];
        let limits = [JointLimits::default(); 3];
        let target = Vec3::new(0.18, 0.48, 0.24);
        let (rots, positions) = solve_ccd_ik_chain(Vec3::ZERO, &offsets, &limits, target, 24);
        let err = positions[3].distance(target);
        assert!(
            err < 0.015,
            "expected CCD tip error < 15mm, got {:.4}m",
            err
        );
        for (r, lim) in rots.iter().zip(limits.iter()) {
            let (yaw, pitch, _) = r.to_euler(glam::EulerRot::YXZ);
            assert!(pitch >= lim.min_pitch - 1e-3 && pitch <= lim.max_pitch + 1e-3);
            assert!(yaw >= lim.min_yaw - 1e-3 && yaw <= lim.max_yaw + 1e-3);
        }
    }
}
