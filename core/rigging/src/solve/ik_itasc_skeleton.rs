//! iTaSC-style weighted damped-least-squares IK directly on `RigSkeleton`
//! (kernel parity K-RIG6): full 3-DOF-per-bone twist Jacobian (axes in each
//! bone's parent frame), position + orientation tasks solved together via
//! SVD-filtered WDLS (`sigma / (sigma^2 + lambda^2)`), with per-axis locks,
//! stiffness follow factors, IK limits and smooth joint-limit weighting.
//! This is the skeleton-native counterpart of Blender's iTaSC WDLS solver;
//! the `RigGraph` hinge-DOF SDLS solver (`ik_sdls`) remains for graph rigs.

use crate::core::graph::math::DMat;
use crate::core::graph::skeleton::RigSkeleton;
use crate::solve::ik_sdls::joint_limit_weight;
use glam::{Quat, Vec3};

/// Configuration for [`solve_itasc_on_skeleton`].
#[derive(Debug, Clone, Copy)]
pub struct ItascSkeletonConfig {
    pub max_iterations: usize,
    pub tolerance_m: f32,
    /// WDLS damping lambda (singular-value filter).
    pub damping: f64,
    /// Max rotation step per bone per iteration, radians.
    pub max_step_rad: f32,
    /// Position task weight (also scaled by the chain weight).
    pub pos_weight: f32,
    /// Orientation task weight toward the tip bone's pre-solve world
    /// orientation (0 disables the orientation task).
    pub rot_weight: f32,
    /// Smooth joint-limit weighting margin (0 disables, see SDLS).
    pub joint_limit_weight_margin: f64,
}

impl Default for ItascSkeletonConfig {
    fn default() -> Self {
        Self {
            max_iterations: 60,
            tolerance_m: 1e-4,
            damping: 0.02,
            max_step_rad: 0.5,
            pos_weight: 1.0,
            rot_weight: 0.0,
            joint_limit_weight_margin: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ItascSkeletonResult {
    pub converged: bool,
    pub iterations: usize,
    pub final_error_m: f32,
}

fn quat_angle(q: Quat) -> f32 {
    2.0 * q.w.clamp(-1.0, 1.0).acos()
}

/// Solves a skeleton bone chain toward `target` with weighted damped
/// least squares over per-bone rotation-vector DOFs. `chain_len == 0`
/// walks to the root. `use_tail` selects tail vs head as the effector.
pub fn solve_itasc_on_skeleton(
    skel: &mut RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
    target: Vec3,
    use_tail: bool,
    weight: f32,
    config: &ItascSkeletonConfig,
) -> Result<ItascSkeletonResult, String> {
    let limit = if chain_len == 0 {
        usize::MAX
    } else {
        chain_len
    };
    let mut chain: Vec<String> = Vec::new();
    let mut cur = Some(tip_bone.to_string());
    while chain.len() < limit {
        let Some(id) = cur else { break };
        let b = skel
            .bones
            .get(&id)
            .ok_or_else(|| format!("itasc: chain bone '{id}' not found"))?;
        chain.push(id.clone());
        cur = b.parent.clone();
    }
    chain.reverse();
    if chain.is_empty() {
        return Ok(ItascSkeletonResult {
            converged: true,
            iterations: 0,
            final_error_m: 0.0,
        });
    }
    let dofs = chain.len() * 3;
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];

    let poses0 = skel.evaluate_world_poses()?;
    let tip_point0 = if use_tail {
        poses0[tip_bone].world_tail
    } else {
        poses0[tip_bone].world_head
    };
    let eff_target = tip_point0.lerp(target, weight.clamp(0.0, 1.0));
    let orig_tip_rot = poses0[tip_bone].world_rot;
    let w_pos = (config.pos_weight * weight).max(1e-6);
    let w_rot = config.rot_weight.clamp(0.0, 1.0);
    let sqrt_wp = w_pos.sqrt();
    let sqrt_wr = w_rot.sqrt();
    let has_rot_task = w_rot > 1e-6;
    let rows = 3 + if has_rot_task { 3 } else { 0 };

    let mut iterations_done = 0usize;
    for iter in 0..config.max_iterations {
        iterations_done = iter + 1;
        let poses = skel.evaluate_world_poses()?;
        let tip_point = if use_tail {
            poses[tip_bone].world_tail
        } else {
            poses[tip_bone].world_head
        };
        let err_pos = eff_target - tip_point;
        let final_err = err_pos.length();
        let tip_rot = poses[tip_bone].world_rot;
        // Orientation error as rotation vector (world frame).
        let err_rot_vec = if has_rot_task {
            let dq = orig_tip_rot * tip_rot.inverse();
            let (axis, angle) = dq.to_axis_angle();
            let signed = if quat_angle(dq) > std::f32::consts::PI {
                -angle
            } else {
                angle
            };
            axis * signed
        } else {
            Vec3::ZERO
        };
        if final_err <= config.tolerance_m
            && (!has_rot_task || err_rot_vec.length() < 0.01)
        {
            return Ok(ItascSkeletonResult {
                converged: true,
                iterations: iterations_done,
                final_error_m: final_err,
            });
        }

        // Build weighted Jacobian + error vector.
        let mut jac = DMat::zeros(rows, dofs);
        let mut err = vec![0.0f64; rows];
        err[0] = err_pos.x as f64 * sqrt_wp as f64;
        err[1] = err_pos.y as f64 * sqrt_wp as f64;
        err[2] = err_pos.z as f64 * sqrt_wp as f64;
        if has_rot_task {
            err[3] = err_rot_vec.x as f64 * sqrt_wr as f64;
            err[4] = err_rot_vec.y as f64 * sqrt_wr as f64;
            err[5] = err_rot_vec.z as f64 * sqrt_wr as f64;
        }
        for (bi, bone_id) in chain.iter().enumerate() {
            let bone = &skel.bones[bone_id];
            let parent_wr = bone
                .parent
                .as_ref()
                .and_then(|p| poses.get(p))
                .map(|pw| pw.world_rot)
                .unwrap_or(Quat::IDENTITY);
            let joint_pos = poses[bone_id].world_head;
            for c in 0..3 {
                if bone.ik_lock[c] {
                    continue;
                }
                let col = bi * 3 + c;
                let a = parent_wr * axes[c];
                let lin = a.cross(tip_point - joint_pos);
                jac.set(0, col, (lin.x * sqrt_wp) as f64);
                jac.set(1, col, (lin.y * sqrt_wp) as f64);
                jac.set(2, col, (lin.z * sqrt_wp) as f64);
                if has_rot_task {
                    jac.set(3, col, (a.x * sqrt_wr) as f64);
                    jac.set(4, col, (a.y * sqrt_wr) as f64);
                    jac.set(5, col, (a.z * sqrt_wr) as f64);
                }
            }
        }

        // WDLS step via SVD filter sigma/(sigma^2+lambda^2).
        let svd = jac.svd_thin();
        let lambda2 = (config.damping as f64) * (config.damping as f64);
        let mut dq = vec![0.0f64; dofs];
        for i in 0..svd.s.len() {
            let sigma = svd.s[i];
            if sigma < 1e-10 {
                continue;
            }
            let mut alpha = 0.0f64;
            for r in 0..rows {
                alpha += svd.u.get(r, i) * err[r];
            }
            let coeff = alpha * sigma / (sigma * sigma + lambda2);
            for col in 0..dofs {
                dq[col] += coeff * svd.v.get(col, i);
            }
        }

        // Per-bone step clamp + stiffness follow + limit weighting, then apply.
        for (bi, bone_id) in chain.iter().enumerate() {
            let mut step = Vec3::new(
                dq[bi * 3] as f32,
                dq[bi * 3 + 1] as f32,
                dq[bi * 3 + 2] as f32,
            );
            let mag = step.length();
            if mag > config.max_step_rad && mag > 1e-12 {
                step *= config.max_step_rad / mag;
            }
            let bone = &skel.bones[bone_id];
            let stiff = bone.ik_stiffness;
            step = Vec3::new(
                step.x * stiff[0].clamp(0.0, 1.0),
                step.y * stiff[1].clamp(0.0, 1.0),
                step.z * stiff[2].clamp(0.0, 1.0),
            );
            if config.joint_limit_weight_margin > 0.0 {
                // Directional weight per axis against the bone's pose limits.
                if let Some(lim) = bone.limits {
                    let euler = bone.local_rotation().to_euler(glam::EulerRot::XYZ);
                    let ranges = [
                        Some((lim.min_rad.x, lim.max_rad.x)),
                        Some((lim.min_rad.y, lim.max_rad.y)),
                        Some((lim.min_rad.z, lim.max_rad.z)),
                    ];
                    let comps = [euler.0, euler.1, euler.2];
                    let steps = [step.x, step.y, step.z];
                    let mut scaled = steps;
                    for c in 0..3 {
                        scaled[c] *= joint_limit_weight(
                            comps[c] as f64,
                            ranges[c].map(|(a, b)| (a as f64, b as f64)),
                            config.joint_limit_weight_margin as f64,
                            steps[c] as f64,
                        ) as f32;
                    }
                    step = Vec3::new(scaled[0], scaled[1], scaled[2]);
                }
            }
            if step.length_squared() <= 1e-18 {
                continue;
            }
            // Incremental rotation in the parent frame, composed per axis.
            let mut dq_quat = Quat::IDENTITY;
            for c in 0..3 {
                let comp = [step.x, step.y, step.z][c];
                if comp != 0.0 {
                    dq_quat = Quat::from_axis_angle(axes[c], comp) * dq_quat;
                }
            }
            let brf = skel.blender_rest_frame;
            let bone_mut = skel.bones.get_mut(bone_id).unwrap();
            let dq_local = if brf {
                let rq = bone_mut.rest_orientation();
                (rq.inverse() * dq_quat * rq).normalize()
            } else {
                dq_quat
            };
            let mut new_local = (dq_local * bone_mut.local_rotation()).normalize();
            if let Some(lim) = bone_mut.limits {
                new_local = lim.clamp_quat(new_local);
            }
            // IK-only limits on Euler components.
            if let (Some(mn), Some(mx)) = (bone_mut.ik_limit_min, bone_mut.ik_limit_max) {
                let (mut ex, mut ey, mut ez) = new_local.to_euler(glam::EulerRot::XYZ);
                ex = ex.clamp(mn.x.min(mx.x), mn.x.max(mx.x));
                ey = ey.clamp(mn.y.min(mx.y), mn.y.max(mx.y));
                ez = ez.clamp(mn.z.min(mx.z), mn.z.max(mx.z));
                new_local = Quat::from_euler(glam::EulerRot::XYZ, ex, ey, ez);
            }
            bone_mut.set_local_rotation(new_local);
        }
    }

    let poses = skel.evaluate_world_poses()?;
    let tip_point = if use_tail {
        poses[tip_bone].world_tail
    } else {
        poses[tip_bone].world_head
    };
    let final_err = (eff_target - tip_point).length();
    Ok(ItascSkeletonResult {
        converged: final_err <= config.tolerance_m,
        iterations: iterations_done,
        final_error_m: final_err,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;

    fn chain3() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "b2",
            Some("b1".into()),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ))
        .unwrap();
        skel
    }

    fn quat_angle(q: Quat) -> f32 {
        2.0 * q.w.clamp(-1.0, 1.0).acos()
    }

    #[test]
    fn itasc_reaches_target_precisely() {
        let mut skel = chain3();
        let cfg = ItascSkeletonConfig::default();
        let res = solve_itasc_on_skeleton(
            &mut skel,
            "b2",
            0,
            Vec3::new(1.5, 1.0, 0.0),
            true,
            1.0,
            &cfg,
        )
        .unwrap();
        assert!(res.converged, "converged err={}", res.final_error_m);
        assert!(res.final_error_m < 0.01, "err={}", res.final_error_m);
    }

    #[test]
    fn itasc_orientation_task_preserves_tip_rotation() {
        let mut skel = chain3();
        let cfg = ItascSkeletonConfig {
            rot_weight: 0.7,
            ..Default::default()
        };
        let res = solve_itasc_on_skeleton(
            &mut skel,
            "b2",
            3,
            Vec3::new(1.5, 1.0, 0.0),
            true,
            1.0,
            &cfg,
        )
        .unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(res.final_error_m < 0.05, "pos err {}", res.final_error_m);
        // With a strong orientation task the tip stays close to its rest
        // orientation (identity) while reaching the position target.
        assert!(
            quat_angle(poses["b2"].world_rot) < 0.35,
            "tip rot angle {}",
            quat_angle(poses["b2"].world_rot)
        );
    }

    #[test]
    fn itasc_lock_freezes_dof_axis() {
        let mut skel = chain3();
        skel.bones.get_mut("b1").unwrap().ik_lock = [false, false, true];
        let cfg = ItascSkeletonConfig::default();
        solve_itasc_on_skeleton(
            &mut skel,
            "b2",
            3,
            Vec3::new(1.5, 1.0, 0.0),
            true,
            1.0,
            &cfg,
        )
        .unwrap();
        let (_, _, ez) = skel.bones["b1"].local_rotation().to_euler(glam::EulerRot::XYZ);
        assert!(ez.abs() < 0.05, "locked Z DOF euler z={ez}");
    }
}
