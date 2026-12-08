//! Rig Constraints, Parametric Control Drivers, and FABRIK IK Solver (`constraints.rs`).

use crate::skeleton::RigSkeleton;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Target channel driven by a parametric control (`ctrl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverChannel {
    RotX,
    RotY,
    RotZ,
    PosX,
    PosY,
    PosZ,
}

impl DriverChannel {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rot_x" | "rx" => Some(Self::RotX),
            "rot_y" | "ry" => Some(Self::RotY),
            "rot_z" | "rz" => Some(Self::RotZ),
            "pos_x" | "px" => Some(Self::PosX),
            "pos_y" | "py" => Some(Self::PosY),
            "pos_z" | "pz" => Some(Self::PosZ),
            _ => None,
        }
    }
}

/// Compositional constraints & drivers evaluated on any arbitrary `RigSkeleton`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RigConstraint {
    IkChain {
        name: String,
        tip_bone: String,
        chain_len: usize,
        target: Vec3,
        pole: Option<Vec3>,
        weight: f32,
    },
    AimAt {
        name: String,
        bone: String,
        target: Vec3,
        weight: f32,
    },
    CopyRot {
        name: String,
        bone: String,
        source: String,
        influence: f32,
    },
    Driver {
        bone: String,
        channel: DriverChannel,
        source_ctrl: String,
        multiplier: f32,
        offset: f32,
    },
}

/// Evaluates all drivers and constraints (AimAt, CopyRot, FABRIK IK) onto `skel`.
pub fn evaluate_rig_constraints(
    skel: &mut RigSkeleton,
    controls: &BTreeMap<String, f32>,
    constraints: &[RigConstraint],
) -> Result<(), String> {
    // 1. Apply parametric control drivers first
    for c in constraints {
        if let RigConstraint::Driver {
            bone,
            channel,
            source_ctrl,
            multiplier,
            offset,
        } = c
        {
            let ctrl_val = controls.get(source_ctrl).copied().unwrap_or(0.0);
            let v = ctrl_val * *multiplier + *offset;
            if let Some(b) = skel.bones.get_mut(bone) {
                match channel {
                    DriverChannel::RotX => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_x(v.to_radians())).normalize();
                    }
                    DriverChannel::RotY => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_y(v.to_radians())).normalize();
                    }
                    DriverChannel::RotZ => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_z(v.to_radians())).normalize();
                    }
                    DriverChannel::PosX => b.local_pos.x += v,
                    DriverChannel::PosY => b.local_pos.y += v,
                    DriverChannel::PosZ => b.local_pos.z += v,
                }
            }
        }
    }

    // 2. CopyRot & AimAt constraints
    for c in constraints {
        match c {
            RigConstraint::CopyRot {
                bone,
                source,
                influence,
                ..
            } => {
                if let Some(src_rot) = skel.bones.get(source).map(|b| b.local_rot) {
                    if let Some(dst) = skel.bones.get_mut(bone) {
                        dst.local_rot = dst.local_rot.slerp(src_rot, influence.clamp(0.0, 1.0));
                    }
                }
            }
            RigConstraint::AimAt {
                bone,
                target,
                weight,
                ..
            } => {
                let poses = skel.evaluate_world_poses()?;
                if let (Some(wp), Some(b)) = (poses.get(bone), skel.bones.get(bone)) {
                    let cur_dir = (wp.world_tail - wp.world_head).normalize_or_zero();
                    let want_dir = (*target - wp.world_head).normalize_or_zero();
                    if cur_dir.length_squared() > 1e-8 && want_dir.length_squared() > 1e-8 {
                        let parent_rot = b
                            .parent
                            .as_ref()
                            .and_then(|p| poses.get(p))
                            .map(|pw| pw.world_rot)
                            .unwrap_or(Quat::IDENTITY);
                        let delta_world = Quat::from_rotation_arc(cur_dir, want_dir);
                        let new_world = (delta_world * wp.world_rot).normalize();
                        let new_local = (parent_rot.inverse() * new_world).normalize();
                        if let Some(bm) = skel.bones.get_mut(bone) {
                            bm.local_rot = bm.local_rot.slerp(new_local, weight.clamp(0.0, 1.0));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // 3. FABRIK IK chains
    for c in constraints {
        if let RigConstraint::IkChain {
            tip_bone,
            chain_len,
            target,
            pole,
            weight,
            ..
        } = c
        {
            solve_fabrik_on_skeleton(skel, tip_bone, (*chain_len).max(1), *target, *pole, *weight)?;
        }
    }

    Ok(())
}

fn solve_fabrik_on_skeleton(
    skel: &mut RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
    target: Vec3,
    pole: Option<Vec3>,
    weight: f32,
) -> Result<(), String> {
    // Walk up parent pointers from tip_bone to build chain [root_of_chain ..= tip_bone]
    let mut chain = Vec::with_capacity(chain_len);
    let mut cur = Some(tip_bone.to_string());
    for _ in 0..chain_len {
        let Some(id) = cur else { break };
        let b = skel
            .bones
            .get(&id)
            .ok_or_else(|| format!("IK chain bone '{id}' not found"))?;
        chain.push(id.clone());
        cur = b.parent.clone();
    }
    chain.reverse();
    let n = chain.len();
    if n == 0 {
        return Ok(());
    }

    let poses = skel.evaluate_world_poses()?;
    let mut pts = Vec::with_capacity(n + 1);
    let mut lengths = Vec::with_capacity(n);
    for id in &chain {
        let wp = poses[id];
        pts.push(wp.world_head);
        lengths.push((wp.world_tail - wp.world_head).length().max(1e-5));
    }
    pts.push(poses[&chain[n - 1]].world_tail);

    let root = pts[0];
    let total_len: f32 = lengths.iter().sum();
    let eff_target = pts[n].lerp(target, weight.clamp(0.0, 1.0));

    if (eff_target - root).length() >= total_len {
        let dir = (eff_target - root).normalize_or_zero();
        let d = if dir.length_squared() > 1e-8 {
            dir
        } else {
            Vec3::Z
        };
        pts[0] = root;
        for i in 0..n {
            pts[i + 1] = pts[i] + d * lengths[i];
        }
    } else {
        // Delegate runtime FABRIK solving to BoneDry's `bonedry-solve` backend via `bonedry_bridge`.
        let (solved_pts, _err_m, _reachable) =
            crate::bonedry_bridge::solve_cone_limited_fabrik_chain(&pts, eff_target, None, 32);
        if solved_pts.len() == pts.len() {
            pts = solved_pts;
        }
        // Optional pole-vector bend hint for 2+ bone chains
        if let (Some(pole_pt), true) = (pole, n >= 2) {
            let axis = (pts[n] - pts[0]).normalize_or_zero();
            if axis.length_squared() > 1e-8 {
                let mid = pts[1];
                let to_mid = mid - pts[0];
                let proj_mid = to_mid - axis * to_mid.dot(axis);
                let to_pole = pole_pt - pts[0];
                let proj_pole = to_pole - axis * to_pole.dot(axis);
                if proj_mid.length_squared() > 1e-8 && proj_pole.length_squared() > 1e-8 {
                    let q_pole =
                        Quat::from_rotation_arc(proj_mid.normalize(), proj_pole.normalize());
                    let p0 = pts[0];
                    for pt in pts.iter_mut().take(n).skip(1) {
                        *pt = p0 + q_pole * (*pt - p0);
                    }
                }
            }
        }
    }

    // Write back local rotations along the solved chain
    let mut parent_world_rot = skel.bones[&chain[0]]
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pw| pw.world_rot)
        .unwrap_or(Quat::IDENTITY);

    for i in 0..n {
        let id = &chain[i];
        let rest_dir = skel.bones[id].rest_dir();
        let solved_dir = (pts[i + 1] - pts[i]).normalize_or_zero();
        if solved_dir.length_squared() > 1e-8 {
            let world_rot = Quat::from_rotation_arc(rest_dir, solved_dir);
            let mut local_rot = (parent_world_rot.inverse() * world_rot).normalize();
            if let Some(lim) = skel.bones[id].limits {
                local_rot = lim.clamp_quat(local_rot);
            }
            if let Some(b) = skel.bones.get_mut(id) {
                b.local_rot = local_rot;
            }
            parent_world_rot = (parent_world_rot * local_rot).normalize();
        }
    }
    Ok(())
}

/// Per-joint pitch/yaw angular clamp limits (radians) for [`solve_ccd_ik_chain`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CcdJointLimits {
    pub min_pitch: f32,
    pub max_pitch: f32,
    pub min_yaw: f32,
    pub max_yaw: f32,
}

impl Default for CcdJointLimits {
    fn default() -> Self {
        Self {
            min_pitch: -0.75,
            max_pitch: 0.75,
            min_yaw: -0.75,
            max_yaw: 0.75,
        }
    }
}

/// Authoritative Cyclic Coordinate Descent (CCD) IK solver for arbitrary N-bone chains with
/// per-joint angular limits, owned by `rig-core` (Target Architecture Rule 4/11).
pub fn solve_ccd_ik_chain(
    root: Vec3,
    bone_offsets: &[Vec3],
    limits: &[CcdJointLimits],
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
        for i in (0..n).rev() {
            let joint_pos = positions[i];
            let to_end = (positions[n] - joint_pos).normalize_or_zero();
            let to_tgt = (target - joint_pos).normalize_or_zero();
            if to_end.length_squared() < 1e-6 || to_tgt.length_squared() < 1e-6 {
                continue;
            }
            let world_delta = Quat::from_rotation_arc(to_end, to_tgt);
            let mut parent_rot = Quat::IDENTITY;
            for r in &local_rots[..i] {
                parent_rot = (parent_rot * *r).normalize();
            }
            let local_delta = parent_rot.inverse() * world_delta * parent_rot;
            let next_rot = (local_delta * local_rots[i]).normalize();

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
