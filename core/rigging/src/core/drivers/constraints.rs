//! Rig Constraints, Parametric Control Drivers, and FABRIK IK Solver (`constraints.rs`).

use crate::core::skeleton::{JointLimits, RigSkeleton};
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
    CopyTransforms {
        name: String,
        bone: String,
        source: String,
        influence: f32,
    },
    LimitRotation {
        name: String,
        bone: String,
        min_deg: Vec3,
        max_deg: Vec3,
        influence: f32,
    },
    LimitLocation {
        name: String,
        bone: String,
        min_pos: Vec3,
        max_pos: Vec3,
        influence: f32,
    },
    /// Dynamic parent-space switching (hand holding/releasing prop or world space switch).
    ChildOf {
        name: String,
        bone: String,
        parent_space: String,
        rest_offset_pos: Vec3,
        rest_offset_rot: Quat,
        influence: f32,
    },
    Driver {
        bone: String,
        channel: DriverChannel,
        source_ctrl: String,
        multiplier: f32,
        offset: f32,
    },
    // --- Blender-style stack additions (kernel parity K-RIG4). Evaluated
    // per-bone in stack order by `constraints_stack::evaluate_rig_constraint_entries`;
    // the legacy phased `evaluate_rig_constraints` ignores these variants.
    CopyLocation {
        name: String,
        bone: String,
        source: String,
        #[serde(default = "default_true_bool")]
        use_x: bool,
        #[serde(default = "default_true_bool")]
        use_y: bool,
        #[serde(default = "default_true_bool")]
        use_z: bool,
        #[serde(default)]
        invert_x: bool,
        #[serde(default)]
        invert_y: bool,
        #[serde(default)]
        invert_z: bool,
        #[serde(default)]
        offset: Vec3,
        influence: f32,
    },
    CopyScale {
        name: String,
        bone: String,
        source: String,
        #[serde(default = "default_true_bool")]
        use_x: bool,
        #[serde(default = "default_true_bool")]
        use_y: bool,
        #[serde(default = "default_true_bool")]
        use_z: bool,
        #[serde(default = "default_one_vec3_rig")]
        power: Vec3,
        #[serde(default)]
        offset: Vec3,
        influence: f32,
    },
    CopyRotation {
        name: String,
        bone: String,
        source: String,
        mix: super::constraints_stack::CopyMixMode,
        influence: f32,
    },
    DampedTrack {
        name: String,
        bone: String,
        target_bone: String,
        track_axis: super::constraints_stack::TrackAxis,
        influence: f32,
    },
    LockedTrack {
        name: String,
        bone: String,
        target_bone: String,
        track_axis: super::constraints_stack::TrackAxis,
        lock_axis: super::constraints_stack::TrackAxis,
        influence: f32,
    },
    TrackTo {
        name: String,
        bone: String,
        target_bone: String,
        track_axis: super::constraints_stack::TrackAxis,
        up_axis: super::constraints_stack::TrackUp,
        #[serde(default)]
        use_target_z_up: bool,
        influence: f32,
    },
    LimitScale {
        name: String,
        bone: String,
        min_scale: Vec3,
        max_scale: Vec3,
        influence: f32,
    },
    LimitDistance {
        name: String,
        bone: String,
        target_bone: String,
        distance: f32,
        mode: super::constraints_stack::LimitDistanceMode,
        influence: f32,
    },
    Floor {
        name: String,
        bone: String,
        target_bone: Option<String>,
        axis: super::constraints_stack::MinMaxAxis,
        offset: f32,
        #[serde(default)]
        use_rotation: bool,
        influence: f32,
    },
    StretchTo {
        name: String,
        bone: String,
        target_bone: String,
        rest_length: f32,
        bulge: f32,
        volume_mode: super::constraints_stack::StretchVolumeMode,
        influence: f32,
    },
    MaintainVolume {
        name: String,
        bone: String,
        #[serde(default = "default_one_f32_rig")]
        volume: f32,
        mode: super::constraints_stack::MaintainVolumeMode,
        free_axis: super::constraints_stack::FreeAxis,
        influence: f32,
    },
    FollowPath {
        name: String,
        bone: String,
        path: Vec<Vec3>,
        offset: f32,
        #[serde(default)]
        follow_rotation: bool,
        influence: f32,
    },
    ClampTo {
        name: String,
        bone: String,
        target_bone: String,
        influence: f32,
    },
    Shrinkwrap {
        name: String,
        bone: String,
        target_bone: String,
        influence: f32,
    },
    Pivot {
        name: String,
        bone: String,
        target_bone: Option<String>,
        offset: Vec3,
        #[serde(default)]
        offset_absolute: bool,
        rot_axis: super::constraints_stack::PivotAxis,
        influence: f32,
    },
    Action {
        name: String,
        bone: String,
        channel_values: std::collections::BTreeMap<String, f32>,
        influence: f32,
    },
    Armature {
        name: String,
        bone: String,
        targets: Vec<(String, f32)>,
        #[serde(default)]
        preserve_volume: bool,
        influence: f32,
    },
}

fn default_true_bool() -> bool {
    true
}

fn default_one_vec3_rig() -> Vec3 {
    Vec3::ONE
}

fn default_one_f32_rig() -> f32 {
    1.0
}

/// Evaluates all drivers and constraints (AimAt, CopyRot, FABRIK IK) onto `skel`.
pub fn evaluate_rig_constraints(
    skel: &mut RigSkeleton,
    controls: &BTreeMap<String, f32>,
    constraints: &[RigConstraint],
) -> Result<(), String> {
    // 1. Apply parametric control drivers + pre-space Limit constraints on input pose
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
    apply_limit_constraints(skel, constraints);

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

    // 4. Anatomical LimitRotation & LimitLocation clamping (post-IK),
    //    then ChildOf / CopyTransforms attachments follow the final limited/IK skeleton poses!
    apply_limit_constraints(skel, constraints);
    apply_space_constraints(skel, constraints)?;

    Ok(())
}

fn apply_limit_constraints(skel: &mut RigSkeleton, constraints: &[RigConstraint]) {
    for c in constraints {
        match c {
            RigConstraint::LimitRotation {
                bone,
                min_deg,
                max_deg,
                influence,
                ..
            } => {
                let inf = influence.clamp(0.0, 1.0);
                if inf <= 1e-6 {
                    continue;
                }
                if let Some(b) = skel.bones.get_mut(bone) {
                    let lim = JointLimits::from_deg(*min_deg, *max_deg);
                    let clamped = lim.clamp_quat(b.local_rot);
                    b.local_rot = b.local_rot.slerp(clamped, inf).normalize();
                }
            }
            RigConstraint::LimitLocation {
                bone,
                min_pos,
                max_pos,
                influence,
                ..
            } => {
                let inf = influence.clamp(0.0, 1.0);
                if inf <= 1e-6 {
                    continue;
                }
                if let Some(b) = skel.bones.get_mut(bone) {
                    let clamped = b.local_pos.clamp(*min_pos, *max_pos);
                    b.local_pos = b.local_pos.lerp(clamped, inf);
                }
            }
            _ => {}
        }
    }
}

fn apply_space_constraints(
    skel: &mut RigSkeleton,
    constraints: &[RigConstraint],
) -> Result<(), String> {
    for c in constraints {
        match c {
            RigConstraint::ChildOf {
                bone,
                parent_space,
                rest_offset_pos,
                rest_offset_rot,
                influence,
                ..
            } => {
                let inf = influence.clamp(0.0, 1.0);
                if inf <= 1e-6 {
                    continue;
                }
                let poses = skel.evaluate_world_poses()?;
                if let (Some(space_pose), Some(bone_ref)) =
                    (poses.get(parent_space), skel.bones.get(bone).cloned())
                {
                    let target_wh =
                        space_pose.world_head + space_pose.world_rot * *rest_offset_pos;
                    let target_wr =
                        (space_pose.world_rot * rest_offset_rot.normalize()).normalize();
                    let (parent_wh, parent_wr, rest_off) = bone_ref
                        .parent
                        .as_ref()
                        .and_then(|pid| {
                            poses.get(pid).and_then(|pw| {
                                skel.bones.get(pid).map(|pb| {
                                    (pw.world_head, pw.world_rot, bone_ref.head - pb.head)
                                })
                            })
                        })
                        .unwrap_or((Vec3::ZERO, Quat::IDENTITY, bone_ref.head));
                    let desired_local_pos =
                        parent_wr.inverse() * (target_wh - parent_wh) - rest_off;
                    let desired_local_rot = (parent_wr.inverse() * target_wr).normalize();
                    if let Some(bm) = skel.bones.get_mut(bone) {
                        bm.local_pos = bm.local_pos.lerp(desired_local_pos, inf);
                        bm.local_rot = bm.local_rot.slerp(desired_local_rot, inf);
                    }
                }
            }
            RigConstraint::CopyTransforms {
                bone,
                source,
                influence,
                ..
            } => {
                let inf = influence.clamp(0.0, 1.0);
                if inf <= 1e-6 {
                    continue;
                }
                let poses = skel.evaluate_world_poses()?;
                if let (Some(src_pose), Some(bone_ref)) =
                    (poses.get(source), skel.bones.get(bone).cloned())
                {
                    let (parent_wh, parent_wr, rest_off) = bone_ref
                        .parent
                        .as_ref()
                        .and_then(|pid| {
                            poses.get(pid).and_then(|pw| {
                                skel.bones.get(pid).map(|pb| {
                                    (pw.world_head, pw.world_rot, bone_ref.head - pb.head)
                                })
                            })
                        })
                        .unwrap_or((Vec3::ZERO, Quat::IDENTITY, bone_ref.head));
                    let desired_local_pos =
                        parent_wr.inverse() * (src_pose.world_head - parent_wh) - rest_off;
                    let desired_local_rot = (parent_wr.inverse() * src_pose.world_rot).normalize();
                    if let Some(bm) = skel.bones.get_mut(bone) {
                        bm.local_pos = bm.local_pos.lerp(desired_local_pos, inf);
                        bm.local_rot = bm.local_rot.slerp(desired_local_rot, inf);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Seamless IK->FK Visual Keying Snap: evaluates the active constraint stack non-destructively
/// and bakes the solved bone local transforms directly back into `skel` (zero visual pop when disabling IK).
pub fn snap_fk_to_ik(skel: &mut RigSkeleton, constraints: &[RigConstraint]) -> Result<Vec<String>, String> {
    let mut solved = skel.clone();
    evaluate_rig_constraints(&mut solved, &BTreeMap::new(), constraints)?;
    let mut snapped = Vec::new();
    for (id, solved_bone) in &solved.bones {
        if let Some(dst) = skel.bones.get_mut(id) {
            if (dst.local_rot.dot(solved_bone.local_rot).abs() < 0.99999)
                || dst.local_pos.distance(solved_bone.local_pos) > 1e-5
            {
                dst.local_pos = solved_bone.local_pos;
                dst.local_rot = solved_bone.local_rot.normalize();
                snapped.push(id.clone());
            }
        }
    }
    Ok(snapped)
}

/// Seamless FK->IK Target Snap: samples the live FK world position of `tip_bone` and an optional
/// mid-chain pole hint (elbow/knee bend plane) so enabling IK preserves the exact current pose.
pub fn snap_ik_target_from_fk(
    skel: &RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
) -> Result<(Vec3, Option<Vec3>), String> {
    let poses = skel.evaluate_world_poses()?;
    let tip_pose = poses
        .get(tip_bone)
        .ok_or_else(|| format!("snap_ik_target_from_fk: bone '{tip_bone}' not found"))?;
    let target = tip_pose.world_tail;

    let mut chain = Vec::with_capacity(chain_len.max(1));
    let mut cur = Some(tip_bone.to_string());
    for _ in 0..chain_len.max(1) {
        let Some(id) = cur else { break };
        chain.push(id.clone());
        cur = skel.bones.get(&id).and_then(|b| b.parent.clone());
    }
    chain.reverse();

    let pole = if chain.len() >= 2 {
        let p_root = poses[&chain[0]].world_head;
        let p_mid = poses[&chain[1]].world_head;
        let axis = (target - p_root).normalize_or_zero();
        let to_mid = p_mid - p_root;
        let ortho = to_mid - axis * to_mid.dot(axis);
        if ortho.length_squared() > 1e-6 {
            Some(p_mid + ortho.normalize() * 0.35)
        } else {
            None
        }
    } else {
        None
    };

    Ok((target, pole))
}

pub(crate) fn solve_fabrik_on_skeleton(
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
        // Delegate runtime FABRIK solving to BoneDry's `solve` backend via `bridge`.
        let (solved_pts, _err_m, _reachable) =
            crate::core::bridge::solve_cone_limited_fabrik_chain(&pts, eff_target, None, 32);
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
