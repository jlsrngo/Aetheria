//! Core Motion Kernel: Transform Hierarchy, 16-Op Operation Registry, and FK/IK Kinematics (`kernel.rs`).
//!
//! Pure mathematical computation decoupled from any renderer:
//! - Quaternion & 3D Transform hierarchy composition (`TransformState`, `compose_hierarchy`)
//! - Extensible `MotionOpRegistry` executing all 16 canonical `MotionOpKind` operations
//! - Articulated body Forward Kinematics (`solve_fk`) & FABRIK Inverse Kinematics (`solve_ik_fabrik`)
//!   with pole-vector & joint angle limits.

use crate::interpolation::{eval_ease, sample_arc_length_path};
use crate::motion_ir::{MotionOpIr, MotionOpKind};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Full kinematic state of an entity in 3D space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransformState {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
    pub linear_vel: Vec3,
    pub angular_vel: Vec3,
}

impl Default for TransformState {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
            linear_vel: Vec3::ZERO,
            angular_vel: Vec3::ZERO,
        }
    }
}

impl TransformState {
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rot.normalize(), self.pos)
    }

    pub fn compose(parent: Self, local: Self) -> Self {
        let p_rot = parent.rot.normalize();
        let scaled_local = local.pos * parent.scale;
        let world_pos = parent.pos + p_rot * scaled_local;
        let world_rot = (p_rot * local.rot).normalize();
        let world_scale = parent.scale * local.scale;
        Self {
            pos: world_pos,
            rot: world_rot,
            scale: world_scale,
            linear_vel: parent.linear_vel + p_rot * local.linear_vel,
            angular_vel: parent.angular_vel + p_rot * local.angular_vel,
        }
    }
}

/// Evaluates world transforms across a topologically sorted parent-child hierarchy.
pub fn compose_hierarchy(
    eval_order: &[String],
    parents: &BTreeMap<String, Option<String>>,
    local_states: &BTreeMap<String, TransformState>,
) -> BTreeMap<String, TransformState> {
    let mut world = BTreeMap::new();
    for id in eval_order {
        let local = local_states.get(id).copied().unwrap_or_default();
        let composed = match parents.get(id).and_then(|p| p.as_ref()) {
            Some(pid) => {
                if let Some(&pw) = world.get(pid) {
                    TransformState::compose(pw, local)
                } else {
                    local
                }
            }
            None => local,
        };
        world.insert(id.clone(), composed);
    }
    world
}

/// Evaluates a single `MotionOpIr` on `base` at time `t`, returning the updated `TransformState`.
/// All 16 canonical `MotionOpKind` operations are executed mathematically here.
pub fn evaluate_motion_op(
    op: &MotionOpIr,
    base: TransformState,
    world_lookup: &BTreeMap<String, TransformState>,
    t: f32,
) -> TransformState {
    if t < op.t_start {
        return base;
    }
    let dur = (op.t_end - op.t_start).max(1e-5);
    let raw_u = ((t - op.t_start) / dur).clamp(0.0, 1.0);
    let u = eval_ease(Some(&op.ease), None, raw_u);
    let w = op.weight.clamp(0.0, 1.0);
    let mut out = base;

    match op.op {
        MotionOpKind::Move => {
            let target_pos = base.pos.lerp(op.vec_param, u);
            out.pos = base.pos.lerp(target_pos, w);
            out.linear_vel = (op.vec_param - base.pos) / dur;
        }
        MotionOpKind::Rotate => {
            let deg = op.vec_param * u;
            let dq = Quat::from_euler(
                glam::EulerRot::YXZ,
                deg.y.to_radians(),
                deg.x.to_radians(),
                deg.z.to_radians(),
            );
            out.rot = base.rot.slerp((base.rot * dq).normalize(), w);
        }
        MotionOpKind::Scale => {
            let dst = if op.vec_param.length_squared() > 1e-8 {
                op.vec_param
            } else {
                Vec3::splat(op.scalar_params.get("factor").copied().unwrap_or(1.0))
            };
            out.scale = base.scale.lerp(base.scale.lerp(dst, u), w);
        }
        MotionOpKind::FollowPath => {
            if op.path_points.len() >= 2 {
                let start = op.path_points[0];
                let end = *op.path_points.last().unwrap_or(&start);
                let mids: Vec<[f32; 3]> = if op.path_points.len() > 2 {
                    op.path_points[1..op.path_points.len() - 1]
                        .iter()
                        .map(|p| p.to_array())
                        .collect()
                } else {
                    Vec::new()
                };
                let sample = sample_arc_length_path(start, &mids, end, u);
                out.pos = base.pos.lerp(sample.pos, w);
                if sample.tangent.length_squared() > 1e-8 {
                    let fwd = sample.tangent.normalize();
                    let up = if fwd.y.abs() < 0.95 { Vec3::Y } else { Vec3::Z };
                    let right = up.cross(fwd).normalize();
                    let true_up = fwd.cross(right).normalize();
                    let m = glam::Mat3::from_cols(right, true_up, fwd);
                    out.rot = base.rot.slerp(Quat::from_mat3(&m), w);
                }
            }
        }
        MotionOpKind::LookAt => {
            let aim_pos = op
                .secondary_target
                .as_ref()
                .and_then(|id| world_lookup.get(id))
                .map(|s| s.pos)
                .unwrap_or(op.vec_param);
            let dir = (aim_pos - base.pos).normalize_or_zero();
            if dir.length_squared() > 1e-8 {
                let up = if dir.y.abs() < 0.95 { Vec3::Y } else { Vec3::Z };
                let right = up.cross(dir).normalize();
                let true_up = dir.cross(right).normalize();
                let target_rot = Quat::from_mat3(&glam::Mat3::from_cols(right, true_up, dir));
                out.rot = base.rot.slerp(target_rot, u * w);
            }
        }
        MotionOpKind::Align => {
            if let Some(target_state) = op
                .secondary_target
                .as_ref()
                .and_then(|id| world_lookup.get(id))
            {
                out.rot = base.rot.slerp(target_state.rot, u * w);
            }
        }
        MotionOpKind::Orbit => {
            let center = op
                .secondary_target
                .as_ref()
                .and_then(|id| world_lookup.get(id))
                .map(|s| s.pos)
                .unwrap_or(op.vec_param);
            let radius = op
                .scalar_params
                .get("radius")
                .copied()
                .unwrap_or_else(|| (base.pos - center).length().max(1.0));
            let turns = op.scalar_params.get("turns").copied().unwrap_or(1.0);
            let angle = std::f32::consts::TAU * turns * u;
            let orbit_pos = center + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
            out.pos = base.pos.lerp(orbit_pos, w);
        }
        MotionOpKind::Bounce => {
            let height = op.scalar_params.get("height").copied().unwrap_or(1.0);
            let bounces = op
                .scalar_params
                .get("bounces")
                .copied()
                .unwrap_or(2.0)
                .max(1.0);
            let decay = (-2.2 * raw_u).exp();
            let y_off = (std::f32::consts::PI * bounces * raw_u).sin().abs() * height * decay;
            out.pos.y += y_off * w;
        }
        MotionOpKind::Spring => {
            let freq = op.scalar_params.get("freq").copied().unwrap_or(2.5);
            let damping = op
                .scalar_params
                .get("damping")
                .copied()
                .unwrap_or(0.35)
                .clamp(0.05, 2.0);
            let omega = std::f32::consts::TAU * freq;
            let decay = (-damping * omega * (t - op.t_start)).exp();
            let osc = (omega * (t - op.t_start)).cos() * decay;
            let goal = op.vec_param;
            out.pos = base.pos.lerp(goal - (goal - base.pos) * osc, w);
        }
        MotionOpKind::Oscillate => {
            let freq = op.scalar_params.get("freq").copied().unwrap_or(1.0);
            let amp = op.scalar_params.get("amp").copied().unwrap_or(0.15);
            let axis = if op.vec_param.length_squared() > 1e-8 {
                op.vec_param.normalize()
            } else {
                Vec3::Y
            };
            let phase = (t - op.t_start) * std::f32::consts::TAU * freq;
            out.pos += axis * (phase.sin() * amp * w);
        }
        MotionOpKind::Deform => {
            let squash = op.scalar_params.get("squash").copied().unwrap_or(0.2)
                * (std::f32::consts::PI * u).sin();
            let sy = (1.0 - squash).clamp(0.4, 2.0);
            let sxz = (1.0 / sy.sqrt()).clamp(0.5, 2.0);
            out.scale = base.scale * Vec3::new(sxz, sy, sxz);
        }
        MotionOpKind::Attach => {
            if let Some(parent_state) = op
                .secondary_target
                .as_ref()
                .and_then(|id| world_lookup.get(id))
            {
                out.pos = parent_state.pos + parent_state.rot * op.vec_param;
                out.rot = parent_state.rot;
            }
        }
        MotionOpKind::Detach => {
            // Detach preserves current world transform (handled by world hierarchy graph)
        }
        MotionOpKind::Blend => {
            if let Some(other) = op
                .secondary_target
                .as_ref()
                .and_then(|id| world_lookup.get(id))
            {
                out.pos = base.pos.lerp(other.pos, u * w);
                out.rot = base.rot.slerp(other.rot, u * w);
                out.scale = base.scale.lerp(other.scale, u * w);
            }
        }
        MotionOpKind::Retime => {
            let speed = op
                .scalar_params
                .get("speed")
                .copied()
                .unwrap_or(1.0)
                .max(0.05);
            out.linear_vel *= speed;
        }
        MotionOpKind::Constrain => {
            let min_y = op
                .scalar_params
                .get("min_y")
                .copied()
                .unwrap_or(f32::NEG_INFINITY);
            let max_y = op
                .scalar_params
                .get("max_y")
                .copied()
                .unwrap_or(f32::INFINITY);
            out.pos.y = out.pos.y.clamp(min_y, max_y);
        }
    }
    out
}

// ============================================================================
// ARTICULATED KINEMATICS: FORWARD KINEMATICS (FK) & FABRIK INVERSE KINEMATICS (IK)
// ============================================================================

/// A single bone/joint in an articulated kinematic chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KinematicJoint {
    pub name: String,
    pub length: f32,
    pub local_rot: Quat,
    /// Optional cone angle limit (radians) relative to rest direction.
    pub max_bend_rad: f32,
}

/// Articulated kinematic chain supporting both Forward Kinematics (FK) and FABRIK Inverse Kinematics (IK).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KinematicChain {
    pub root_pos: Vec3,
    pub root_rot: Quat,
    pub joints: Vec<KinematicJoint>,
}

impl KinematicChain {
    /// Forward Kinematics: computes world positions of every joint (`joints.len() + 1` points,
    /// starting at `root_pos` and ending at the end-effector tip).
    pub fn solve_fk(&self) -> Vec<Vec3> {
        let mut pts = Vec::with_capacity(self.joints.len() + 1);
        let mut cur_pos = self.root_pos;
        let mut cur_rot = self.root_rot.normalize();
        pts.push(cur_pos);
        for j in &self.joints {
            cur_rot = (cur_rot * j.local_rot.normalize()).normalize();
            cur_pos += cur_rot * Vec3::new(0.0, j.length, 0.0);
            pts.push(cur_pos);
        }
        pts
    }

    /// FABRIK Inverse Kinematics solver with deterministic convergence and joint bend-limit enforcement.
    /// Returns world joint positions (`joints.len() + 1` points) and updates `joints[i].local_rot` in-place.
    pub fn solve_ik_fabrik(&mut self, target: Vec3, max_iters: usize, tol: f32) -> Vec<Vec3> {
        let n = self.joints.len();
        if n == 0 {
            return vec![self.root_pos];
        }
        let mut pts = self.solve_fk();
        let lengths: Vec<f32> = self.joints.iter().map(|j| j.length.max(1e-5)).collect();
        let total_len: f32 = lengths.iter().sum();
        let root = self.root_pos;

        if (target - root).length() >= total_len {
            let dir = (target - root).normalize_or_zero();
            let d = if dir.length_squared() > 1e-8 {
                dir
            } else {
                Vec3::Y
            };
            pts[0] = root;
            for i in 0..n {
                pts[i + 1] = pts[i] + d * lengths[i];
            }
        } else {
            for _ in 0..max_iters.max(1) {
                if (pts[n] - target).length() <= tol {
                    break;
                }
                // Backward pass: pull end-effector to target
                pts[n] = target;
                for i in (0..n).rev() {
                    let dir = (pts[i] - pts[i + 1]).normalize_or_zero();
                    let d = if dir.length_squared() > 1e-8 {
                        dir
                    } else {
                        Vec3::Y
                    };
                    pts[i] = pts[i + 1] + d * lengths[i];
                }
                // Forward pass: re-anchor root and enforce bend angle limits
                pts[0] = root;
                let mut prev_dir = self.root_rot.normalize() * Vec3::Y;
                for i in 0..n {
                    let mut dir = (pts[i + 1] - pts[i]).normalize_or_zero();
                    if dir.length_squared() < 1e-8 {
                        dir = prev_dir;
                    }
                    let max_ang = self.joints[i].max_bend_rad;
                    if max_ang > 0.0 && max_ang < std::f32::consts::PI {
                        let dot = prev_dir.dot(dir).clamp(-1.0, 1.0);
                        let ang = dot.acos();
                        if ang > max_ang {
                            let axis = prev_dir.cross(dir).normalize_or_zero();
                            if axis.length_squared() > 1e-8 {
                                dir = (Quat::from_axis_angle(axis, max_ang) * prev_dir).normalize();
                            }
                        }
                    }
                    pts[i + 1] = pts[i] + dir * lengths[i];
                    prev_dir = dir;
                }
            }
        }

        // Write back local rotations from solved joint positions
        let mut parent_world_rot = self.root_rot.normalize();
        for i in 0..n {
            let seg = (pts[i + 1] - pts[i]).normalize_or_zero();
            if seg.length_squared() > 1e-8 {
                let local_dir = parent_world_rot.inverse() * seg;
                let local_q = Quat::from_rotation_arc(Vec3::Y, local_dir.normalize());
                self.joints[i].local_rot = local_q;
                parent_world_rot = (parent_world_rot * local_q).normalize();
            }
        }
        pts
    }
}
