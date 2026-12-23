//! Rig Constraints, Parametric Control Drivers, and FABRIK IK Solver (`constraints.rs`).

use crate::core::skeleton::{BoneWorldPose, JointLimits, RigSkeleton};
use glam::{Mat3, Mat4, Quat, Vec3};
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

/// IK solver backend selection for `IkChain` (kernel parity K-RIG6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IkSolverKind {
    /// Legacy cone-limited FABRIK on the skeleton chain.
    #[default]
    Fabrik,
    /// iTaSC-style weighted damped-least-squares twist solver
    /// (`solve::ik_itasc_skeleton`) with position+orientation tasks.
    Itasc,
}

/// Compositional constraints & drivers evaluated on any arbitrary `RigSkeleton`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RigConstraint {
    IkChain {
        name: String,
        tip_bone: String,
        /// Bone count from the tip; `0` means up to the root (Blender semantics).
        chain_len: usize,
        target: Vec3,
        pole: Option<Vec3>,
        weight: f32,
        /// Pole-plane rotation about the root→target axis, radians.
        #[serde(default)]
        pole_angle_rad: f32,
        /// Target applies to the tip bone's tail (true) or head (false).
        #[serde(default = "default_true_bool")]
        use_tail: bool,
        /// End-effector orientation weight: 1 = fully solver-driven,
        /// 0 = keep the tip bone's original world orientation.
        #[serde(default = "default_one_f32_rig")]
        rot_weight: f32,
        /// Solver backend (default Fabrik for old JSON compatibility).
        #[serde(default)]
        solver: IkSolverKind,
        /// Dynamic target bone: when set, the effector target is this
        /// bone's current world tail (overrides the static `target`).
        #[serde(default)]
        target_bone: Option<String>,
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
    /// Spline IK along a polyline path (kernel parity K-RIG7; evaluated by
    /// the sequential stack evaluator, ignored by the legacy phased path).
    SplineIk {
        name: String,
        /// Tip bone of the chain.
        bone: String,
        /// Bones in the chain counting up from the tip (0 = no-op, as in Blender).
        chain_len: usize,
        /// Tessellated curve points in armature space.
        path: Vec<Vec3>,
        /// Per-point curve radii (empty = all 1.0).
        #[serde(default)]
        path_radii: Vec<f32>,
        #[serde(default)]
        even_splits: bool,
        y_scale_mode: super::constraints_stack::SplineYScaleMode,
        xz_scale_mode: super::constraints_stack::SplineXzScaleMode,
        #[serde(default = "default_true_bool")]
        use_original_scale: bool,
        #[serde(default)]
        no_root: bool,
        #[serde(default)]
        no_curve_radius: bool,
        #[serde(default = "default_one_f32_rig")]
        bulge: f32,
        #[serde(default)]
        use_bulge_min: bool,
        bulge_min: f32,
        #[serde(default)]
        use_bulge_max: bool,
        #[serde(default = "default_one_f32_rig")]
        bulge_max: f32,
        #[serde(default)]
        bulge_smooth: f32,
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
            pole_angle_rad,
            use_tail,
            rot_weight,
            solver,
            target_bone,
            ..
        } = c
        {
            solve_ik_chain(
                skel,
                tip_bone,
                *chain_len,
                *target,
                *pole,
                *weight,
                &IkChainParams {
                    pole_angle_rad: *pole_angle_rad,
                    use_tail: *use_tail,
                    rot_weight: *rot_weight,
                    solver: *solver,
                    target_bone: target_bone.clone(),
                },
            )?;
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
                    let clamped = if skel.blender_rest_frame {
                        // Blender Euler('XYZ') is extrinsic XYZ == intrinsic ZYX.
                        let (rz, ry, rx) = b.local_rot.to_euler(glam::EulerRot::ZYX);
                        Quat::from_euler(
                            glam::EulerRot::ZYX,
                            rz.clamp(min_deg.z.to_radians(), max_deg.z.to_radians()),
                            ry.clamp(min_deg.y.to_radians(), max_deg.y.to_radians()),
                            rx.clamp(min_deg.x.to_radians(), max_deg.x.to_radians()),
                        )
                    } else {
                        let lim = JointLimits::from_deg(*min_deg, *max_deg);
                        lim.clamp_quat(b.local_rot)
                    };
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
                    let desired_local_pos_raw =
                        parent_wr.inverse() * (target_wh - parent_wh) - rest_off;
                    let desired_local_rot_raw = (parent_wr.inverse() * target_wr).normalize();
                    let (desired_local_pos, desired_local_rot) = if skel.blender_rest_frame {
                        let rq = bone_ref.rest_orientation();
                        (
                            rq.inverse() * desired_local_pos_raw,
                            (rq.inverse() * desired_local_rot_raw * rq).normalize(),
                        )
                    } else {
                        (desired_local_pos_raw, desired_local_rot_raw)
                    };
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
            if dst.local_rot.dot(solved_bone.local_rot).abs() < 0.99999
                || dst.local_pos.distance(solved_bone.local_pos) > 1e-5
                || (dst.scale - solved_bone.scale).length() > 1e-5
            {
                dst.local_pos = solved_bone.local_pos;
                dst.scale = solved_bone.scale;
                dst.set_local_rotation(solved_bone.local_rotation());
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

    let pole = recover_pole_position(&poses, &chain, target);
    Ok((target, pole))
}

/// Recovers a pole target in the chain's current bend plane (kernel parity
/// K-RIG8): the pole sits one mid-bone length away from the first joint
/// along the direction the joint already bends off the root→tip axis, so
/// enabling IK with this pole reproduces the current bend plane without a
/// pop. Falls back to an arbitrary perpendicular when the chain is straight.
fn recover_pole_position(
    poses: &BTreeMap<String, BoneWorldPose>,
    chain: &[String],
    target: Vec3,
) -> Option<Vec3> {
    if chain.len() < 2 {
        return None;
    }
    let p_root = poses[&chain[0]].world_head;
    let p_mid = poses[&chain[1]].world_head;
    let axis = (target - p_root).normalize_or_zero();
    if axis.length_squared() <= 1e-8 {
        return None;
    }
    let to_mid = p_mid - p_root;
    let mut ortho = to_mid - axis * to_mid.dot(axis);
    if ortho.length_squared() <= 1e-8 {
        // Straight chain: pick any perpendicular (bend plane is free).
        ortho = axis.cross(Vec3::Z);
        if ortho.length_squared() <= 1e-8 {
            ortho = axis.cross(Vec3::X);
        }
        if ortho.length_squared() <= 1e-8 {
            return None;
        }
    }
    let mid_len = (poses[&chain[1]].world_tail - p_mid).length().max(1e-5);
    Some(p_mid + ortho.normalize() * mid_len)
}

/// Full FK→IK snap setup (kernel parity K-RIG8): effector target at the tip
/// bone's tail, recovered pole position in the current bend plane, and the
/// per-bone posed/rest length ratios (stretch) of the chain.
#[derive(Debug, Clone, PartialEq)]
pub struct IkSnapSetup {
    pub target: Vec3,
    pub pole: Option<Vec3>,
    /// Posed/rest length ratio per chain bone (root→tip order).
    pub stretch_factors: Vec<f64>,
}

pub fn snap_ik_setup_from_fk(
    skel: &RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
) -> Result<IkSnapSetup, String> {
    let poses = skel.evaluate_world_poses()?;
    let tip_pose = poses
        .get(tip_bone)
        .ok_or_else(|| format!("snap_ik_setup_from_fk: bone '{tip_bone}' not found"))?;
    let target = tip_pose.world_tail;
    let mut chain = Vec::new();
    let mut cur = Some(tip_bone.to_string());
    let limit = if chain_len == 0 { usize::MAX } else { chain_len };
    while chain.len() < limit {
        let Some(id) = cur else { break };
        chain.push(id.clone());
        cur = skel.bones.get(&id).and_then(|b| b.parent.clone());
    }
    chain.reverse();
    let pole = recover_pole_position(&poses, &chain, target);
    let stretch_factors = chain
        .iter()
        .map(|id| {
            let p = &poses[id];
            let posed = (p.world_tail - p.world_head).length() as f64;
            let rest = skel.bones[id].length() as f64;
            if rest > 1e-9 {
                posed / rest
            } else {
                1.0
            }
        })
        .collect();
    Ok(IkSnapSetup {
        target,
        pole,
        stretch_factors,
    })
}

/// Bakes the fully evaluated constraint stack pose into bone channels
/// (visual keying, kernel parity K-RIG8): every bone's solved
/// pos/rot/scale is copied back. Returns ids whose channels changed.
pub fn bake_visual_keying(
    skel: &mut RigSkeleton,
    constraints: &[RigConstraint],
) -> Result<Vec<String>, String> {
    let mut solved = skel.clone();
    evaluate_rig_constraints(&mut solved, &BTreeMap::new(), constraints)?;
    let mut changed = Vec::new();
    for (id, solved_bone) in &solved.bones {
        if let Some(dst) = skel.bones.get_mut(id) {
            let rot_changed = dst.local_rot.dot(solved_bone.local_rot).abs() < 0.99999;
            let pos_changed = dst.local_pos.distance(solved_bone.local_pos) > 1e-5;
            let scale_changed = (dst.scale - solved_bone.scale).length() > 1e-5;
            if rot_changed || pos_changed || scale_changed {
                dst.local_pos = solved_bone.local_pos;
                dst.scale = solved_bone.scale;
                dst.set_local_rotation(solved_bone.local_rotation());
                changed.push(id.clone());
            }
        }
    }
    Ok(changed)
}

/// Dynamic parent switching state (kernel parity K-RIG8; Blender
/// SwitchParentBuilder): a bone rigged to a weighted blend of target bones
/// through a keep-transform offset captured at switch time.
#[derive(Debug, Clone, PartialEq)]
pub struct ParentSwitch {
    pub bone: String,
    pub targets: Vec<(String, f32)>,
    pub offset_pos: Vec3,
    pub offset_rot: Quat,
    pub offset_scale: Vec3,
}

fn blend_target_world(
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    targets: &[(String, f32)],
) -> Result<(Vec3, Quat, Vec3), String> {
    let mut wsum = 0.0f32;
    let mut head = Vec3::ZERO;
    let mut scale = Vec3::ZERO;
    let mut acc = Quat::IDENTITY;
    for (id, w) in targets {
        if *w <= 0.0 || !w.is_finite() {
            continue;
        }
        let (Some(p), Some(b)) = (poses.get(id), skel.bones.get(id)) else {
            return Err(format!("[CHECK] parent switch: target bone '{id}' not found"));
        };
        wsum += *w;
        head += p.world_head * *w;
        scale += b.scale * *w;
        acc = acc.slerp(p.world_rot, *w / wsum);
    }
    if wsum <= 1e-9 {
        return Err("[CHECK] parent switch: target weights sum to zero".into());
    }
    Ok((head / wsum, acc.normalize(), scale / wsum))
}

/// Captures a keep-transform offset from the current blended target pose.
pub fn compute_parent_switch(
    skel: &RigSkeleton,
    bone: &str,
    targets: &[(String, f32)],
) -> Result<ParentSwitch, String> {
    let poses = skel.evaluate_world_poses()?;
    let bone_ref = skel
        .bones
        .get(bone)
        .ok_or_else(|| format!("[CHECK] parent switch: bone '{bone}' does not exist"))?;
    let bone_pose = poses
        .get(bone)
        .ok_or_else(|| format!("[CHECK] parent switch: bone '{bone}' has no pose"))?;
    let (thead, trot, tscale) = blend_target_world(skel, &poses, targets)?;
    let blend_mat = Mat4::from_cols(
        (trot * Vec3::X * tscale.x).extend(0.0),
        (trot * Vec3::Y * tscale.y).extend(0.0),
        (trot * Vec3::Z * tscale.z).extend(0.0),
        thead.extend(1.0),
    );
    let bone_mat = bone_pose.skin_mat * Mat4::from_translation(bone_ref.head);
    let offset = blend_mat.inverse() * bone_mat;
    let lin = Mat3::from_cols(
        Vec3::new(offset.col(0).x, offset.col(0).y, offset.col(0).z),
        Vec3::new(offset.col(1).x, offset.col(1).y, offset.col(1).z),
        Vec3::new(offset.col(2).x, offset.col(2).y, offset.col(2).z),
    );
    let (rot_part, scales) = crate::core::graph::skeleton::polar_parts(lin);
    Ok(ParentSwitch {
        bone: bone.to_string(),
        targets: targets.to_vec(),
        offset_pos: Vec3::new(offset.col(3).x, offset.col(3).y, offset.col(3).z),
        offset_rot: crate::core::graph::skeleton::mat3_to_quat(rot_part),
        offset_scale: scales,
    })
}

/// Applies a captured parent switch: the bone's world transform becomes
/// `blend(targets) * offset`, blended by `influence` (1 = full switch,
/// and applying right after capture is a no-pop operation by construction).
pub fn apply_parent_switch(
    skel: &mut RigSkeleton,
    switch: &ParentSwitch,
    influence: f32,
) -> Result<(), String> {
    let poses = skel.evaluate_world_poses()?;
    let bone_ref = skel
        .bones
        .get(&switch.bone)
        .ok_or_else(|| format!("[CHECK] parent switch: bone '{}' does not exist", switch.bone))?
        .clone();
    let (thead, trot, tscale) = blend_target_world(skel, &poses, &switch.targets)?;
    let blend_mat = Mat4::from_cols(
        (trot * Vec3::X * tscale.x).extend(0.0),
        (trot * Vec3::Y * tscale.y).extend(0.0),
        (trot * Vec3::Z * tscale.z).extend(0.0),
        thead.extend(1.0),
    );
    let offset_mat = Mat4::from_cols(
        (switch.offset_rot * Vec3::X * switch.offset_scale.x).extend(0.0),
        (switch.offset_rot * Vec3::Y * switch.offset_scale.y).extend(0.0),
        (switch.offset_rot * Vec3::Z * switch.offset_scale.z).extend(0.0),
        switch.offset_pos.extend(1.0),
    );
    let desired = blend_mat * offset_mat;
    let want_head = Vec3::new(desired.col(3).x, desired.col(3).y, desired.col(3).z);
    let want_lin = Mat3::from_cols(
        Vec3::new(desired.col(0).x, desired.col(0).y, desired.col(0).z),
        Vec3::new(desired.col(1).x, desired.col(1).y, desired.col(1).z),
        Vec3::new(desired.col(2).x, desired.col(2).y, desired.col(2).z),
    );
    let (pwh, pwr) = match bone_ref.parent.as_ref().and_then(|p| poses.get(p)) {
        Some(pw) => (pw.world_head, pw.world_rot),
        None => (Vec3::ZERO, Quat::IDENTITY),
    };
    let parent_lin = bone_ref
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pp| {
            Mat3::from_cols(
                Vec3::new(pp.skin_mat.col(0).x, pp.skin_mat.col(0).y, pp.skin_mat.col(0).z),
                Vec3::new(pp.skin_mat.col(1).x, pp.skin_mat.col(1).y, pp.skin_mat.col(1).z),
                Vec3::new(pp.skin_mat.col(2).x, pp.skin_mat.col(2).y, pp.skin_mat.col(2).z),
            )
        })
        .unwrap_or(Mat3::IDENTITY);
    let rest_off = match bone_ref.parent.as_ref().and_then(|p| skel.bones.get(p)) {
        Some(pb) => bone_ref.head - pb.head,
        None => bone_ref.head,
    };
    let inf = influence.clamp(0.0, 1.0);
    let desired_pos = parent_lin.inverse() * (want_head - pwh) - rest_off;
    let local_lin = parent_lin.inverse() * want_lin;
    let (rloc, scales) = crate::core::graph::skeleton::polar_parts(local_lin);
    let desired_rot = crate::core::graph::skeleton::mat3_to_quat(rloc);
    let _ = pwr;
    if let Some(b) = skel.bones.get_mut(&switch.bone) {
        b.local_pos = b.local_pos.lerp(desired_pos, inf);
        b.set_local_rotation(b.local_rotation().slerp(desired_rot, inf));
        b.scale = b.scale.lerp(scales, inf);
    }
    Ok(())
}

/// Standard-IK parameters carried by `RigConstraint::IkChain`
/// (kernel parity K-RIG5).
#[derive(Debug, Clone)]
pub(crate) struct IkChainParams {
    pub pole_angle_rad: f32,
    pub use_tail: bool,
    pub rot_weight: f32,
    pub solver: IkSolverKind,
    pub target_bone: Option<String>,
}

impl Default for IkChainParams {
    fn default() -> Self {
        Self {
            pole_angle_rad: 0.0,
            use_tail: true,
            rot_weight: 1.0,
            solver: IkSolverKind::Fabrik,
            target_bone: None,
        }
    }
}

/// Dispatches an IK chain solve to the selected backend (kernel parity K-RIG6).
pub(crate) fn solve_ik_chain(
    skel: &mut RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
    target: Vec3,
    pole: Option<Vec3>,
    weight: f32,
    params: &IkChainParams,
) -> Result<(), String> {
    match params.solver {
        IkSolverKind::Fabrik => {
            solve_fabrik_on_skeleton(skel, tip_bone, chain_len, target, pole, weight, params)
        }
        IkSolverKind::Itasc => {
            let resolved = match &params.target_bone {
                Some(tb) => {
                    let poses = skel.evaluate_world_poses()?;
                    poses.get(tb).map(|p| p.world_tail).unwrap_or(target)
                }
                None => target,
            };
            let cfg = crate::solve::ItascSkeletonConfig {
                rot_weight: params.rot_weight,
                ..Default::default()
            };
            crate::solve::solve_itasc_on_skeleton(
                skel,
                tip_bone,
                chain_len,
                resolved,
                params.use_tail,
                weight,
                &cfg,
            )?;
            // RIG-07: apply pole-vector + pole_angle_rad alignment about root->tip axis
            // (leaves root and tip positions invariant while aligning the bend plane).
            if let Some(pole_pt) = pole {
                let mut chain = Vec::new();
                let mut cur = Some(tip_bone.to_string());
                while let Some(id) = cur {
                    let b = match skel.bones.get(&id) {
                        Some(b) => b,
                        None => break,
                    };
                    chain.push(id.clone());
                    if chain_len > 0 && chain.len() >= chain_len {
                        break;
                    }
                    cur = b.parent.clone();
                }
                chain.reverse();
                if chain.len() >= 2 {
                    let poses = skel.evaluate_world_poses()?;
                    let root_id = &chain[0];
                    let root_p = poses[root_id].world_head;
                    let mid_p = poses[root_id].world_tail;
                    let tip_p = if params.use_tail {
                        poses[tip_bone].world_tail
                    } else {
                        poses[tip_bone].world_head
                    };
                    let axis = (tip_p - root_p).normalize_or_zero();
                    if axis.length_squared() > 1e-8 {
                        let to_pole = pole_pt - root_p;
                        let mut proj_pole = to_pole - axis * to_pole.dot(axis);
                        if proj_pole.length_squared() > 1e-8 {
                            let eff_pole_angle = if params.pole_angle_rad.abs() > 1e-6 {
                                params.pole_angle_rad - std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            };
                            if eff_pole_angle.abs() > 1e-6 {
                                proj_pole = Quat::from_axis_angle(axis, eff_pole_angle) * proj_pole;
                            }
                            let to_mid = mid_p - root_p;
                            let proj_mid = to_mid - axis * to_mid.dot(axis);
                            if proj_mid.length_squared() > 1e-8 {
                                let q_world = Quat::from_rotation_arc(
                                    proj_mid.normalize(),
                                    proj_pole.normalize(),
                                );
                                let parent_rot = skel.bones[root_id]
                                    .parent
                                    .as_ref()
                                    .and_then(|p| poses.get(p))
                                    .map(|pw| pw.world_rot)
                                    .unwrap_or(Quat::IDENTITY);
                                let cur_world = poses[root_id].world_rot;
                                let new_delta =
                                    (parent_rot.inverse() * q_world * cur_world).normalize();
                                let new_local = if skel.blender_rest_frame {
                                    let rq = skel.bones[root_id].rest_orientation();
                                    (rq.inverse() * new_delta * rq).normalize()
                                } else {
                                    new_delta
                                };
                                if let Some(rb) = skel.bones.get_mut(root_id) {
                                    rb.set_local_rotation(new_local);
                                }
                                // Align each bone's local +X axis with the solved bend-plane normal
                                // (matches Blender's IK pole twist convention for both upper & lower).
                                if chain.len() >= 2 {
                                    let solved = skel.evaluate_world_poses()?;
                                    let p0 = solved[&chain[0]].world_head;
                                    let p1 = solved[&chain[0]].world_tail;
                                    let p2 = solved[&chain[1]].world_tail;
                                    let d0 = (p1 - p0).normalize_or_zero();
                                    let d1 = (p2 - p1).normalize_or_zero();
                                    let bend_n = d1.cross(d0).normalize_or_zero();
                                    if bend_n.length_squared() > 1e-8 {
                                        let mut p_wr = skel.bones[&chain[0]]
                                            .parent
                                            .as_ref()
                                            .and_then(|p| solved.get(p))
                                            .map(|pw| pw.world_rot)
                                            .unwrap_or(Quat::IDENTITY);
                                        for (idx, bid) in chain.iter().take(2).enumerate() {
                                            let sdir = if idx == 0 { d0 } else { d1 };
                                            let rdir = skel.bones[bid].rest_dir();
                                            let mut wr = Quat::from_rotation_arc(rdir, sdir);
                                            let tx = (bend_n - sdir * bend_n.dot(sdir))
                                                .normalize_or_zero();
                                            let cx = wr * Vec3::X;
                                            let cxp = (cx - sdir * cx.dot(sdir))
                                                .normalize_or_zero();
                                            if tx.length_squared() > 1e-8
                                                && cxp.length_squared() > 1e-8
                                            {
                                                wr = (Quat::from_rotation_arc(cxp, tx) * wr)
                                                    .normalize();
                                            }
                                            let nd = (p_wr.inverse() * wr).normalize();
                                            let nl = if skel.blender_rest_frame {
                                                let rq = skel.bones[bid].rest_orientation();
                                                (rq.inverse() * nd * rq).normalize()
                                            } else {
                                                nd
                                            };
                                            if let Some(bm) = skel.bones.get_mut(bid) {
                                                bm.set_local_rotation(nl);
                                            }
                                            p_wr = wr;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

pub(crate) fn solve_fabrik_on_skeleton(
    skel: &mut RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
    target: Vec3,
    pole: Option<Vec3>,
    weight: f32,
    params: &IkChainParams,
) -> Result<(), String> {
    // Walk up parent pointers from tip_bone to build chain [root_of_chain ..= tip_bone].
    // chain_len == 0 means "up to the root" (Blender semantics).
    let limit = if chain_len == 0 { usize::MAX } else { chain_len };
    let mut chain = Vec::new();
    let mut cur = Some(tip_bone.to_string());
    while chain.len() < limit {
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
    // End-effector point index in pts (heads 0..n-1 plus tail at n).
    let end_idx = if params.use_tail { n } else { n - 1 };

    let poses = skel.evaluate_world_poses()?;
    let orig_locals: Vec<Quat> = chain.iter().map(|id| skel.bones[id].local_rotation()).collect();
    let orig_tip_world_rot = poses[tip_bone].world_rot;
    let mut pts = Vec::with_capacity(n + 1);
    let mut lengths = Vec::with_capacity(n);
    for id in &chain {
        let wp = poses[id];
        pts.push(wp.world_head);
        lengths.push((wp.world_tail - wp.world_head).length().max(1e-5));
    }
    pts.push(poses[&chain[n - 1]].world_tail);

    let root = pts[0];
    let resolved_target = match &params.target_bone {
        Some(tb) => poses.get(tb).map(|p| p.world_tail).unwrap_or(target),
        None => target,
    };
    let eff_target = pts[end_idx].lerp(resolved_target, weight.clamp(0.0, 1.0));

    // Per-bone IK stretch: elongate segments toward an out-of-reach target.
    let mut stretch_factors = vec![1.0f32; n];
    {
        let total: f32 = lengths[..end_idx].iter().sum();
        let dist = (eff_target - root).length();
        if dist > total && total > 1e-9 {
            let excess = dist / total;
            for i in 0..end_idx {
                let st = skel.bones[&chain[i]].ik_stretch.clamp(0.0, 1.0);
                stretch_factors[i] = 1.0 + st * (excess - 1.0);
                lengths[i] *= stretch_factors[i];
            }
        }
    }
    let total_len: f32 = lengths[..end_idx].iter().sum();

    // Pole point with bend-plane rotation applied about the chain axis.
    let pole_pt = pole.map(|p| {
        let eff_pole_angle = if params.pole_angle_rad.abs() > 1e-6 {
            params.pole_angle_rad - std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        if eff_pole_angle.abs() > 1e-9 {
            let axis = (eff_target - root).normalize_or_zero();
            if axis.length_squared() > 1e-8 {
                return root + Quat::from_axis_angle(axis, eff_pole_angle) * (p - root);
            }
        }
        p
    });

    if (eff_target - root).length() >= total_len {
        let dir = (eff_target - root).normalize_or_zero();
        let d = if dir.length_squared() > 1e-8 {
            dir
        } else {
            Vec3::Z
        };
        pts[0] = root;
        for i in 0..end_idx {
            pts[i + 1] = pts[i] + d * lengths[i];
        }
    } else {
        // Delegate runtime FABRIK solving to BoneDry's `solve` backend via `bridge`.
        let sub: Vec<Vec3> = pts[..=end_idx].to_vec();
        let (solved_pts, _err_m, _reachable) =
            crate::core::bridge::solve_cone_limited_fabrik_chain(&sub, eff_target, None, 32);
        if solved_pts.len() == sub.len() {
            pts[..=end_idx].copy_from_slice(&solved_pts);
        }
        // Optional pole-vector bend hint for 2+ bone chains
        if let (Some(pole_pt), true) = (pole_pt, end_idx >= 2) {
            let axis = (pts[end_idx] - pts[0]).normalize_or_zero();
            if axis.length_squared() > 1e-8 {
                let to_pole = pole_pt - pts[0];
                let proj_pole = to_pole - axis * to_pole.dot(axis);
                if proj_pole.length_squared() > 1e-8 {
                    // Seed the first joint off-axis toward the pole when the
                    // FABRIK solution is perfectly straight (proj_mid ~ 0):
                    // rotation about the axis cannot create a bend from a
                    // collinear configuration.
                    let mid = pts[1];
                    let to_mid = mid - pts[0];
                    let proj_mid = to_mid - axis * to_mid.dot(axis);
                    if proj_mid.length_squared() <= 1e-8 {
                        pts[1] = pts[0]
                            + axis * lengths[0]
                            + proj_pole.normalize() * lengths[0] * 0.5;
                    }
                    let mid = pts[1];
                    let to_mid = mid - pts[0];
                    let proj_mid = to_mid - axis * to_mid.dot(axis);
                    if proj_mid.length_squared() > 1e-8 {
                        let q_pole =
                            Quat::from_rotation_arc(proj_mid.normalize(), proj_pole.normalize());
                        let p0 = pts[0];
                        for pt in pts.iter_mut().take(end_idx).skip(1) {
                            *pt = p0 + q_pole * (*pt - p0);
                        }
                    }
                }
            }
        }
    }

    // Write back local rotations along the solved chain, with per-bone
    // IK stiffness follow factors, axis locks and IK-only limits applied
    // on Euler-XYZ components (documented approximation of Blender's
    // Jacobian-space stiffness/lock handling).
    let mut parent_world_rot = skel.bones[&chain[0]]
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pw| pw.world_rot)
        .unwrap_or(Quat::IDENTITY);
    let mut tip_parent_world = parent_world_rot;
    let mut tip_solved_world = parent_world_rot;

    for i in 0..end_idx {
        let id = &chain[i];
        let rest_dir = skel.bones[id].rest_dir();
        let solved_dir = (pts[i + 1] - pts[i]).normalize_or_zero();
        if solved_dir.length_squared() <= 1e-8 {
            continue;
        }
        let mut world_rot = Quat::from_rotation_arc(rest_dir, solved_dir);
        if pole.is_some() && end_idx >= 2 && params.pole_angle_rad.abs() > 1e-6 {
            let d0 = (pts[1] - pts[0]).normalize_or_zero();
            let d1 = (pts[2] - pts[1]).normalize_or_zero();
            let bend_n = d1.cross(d0).normalize_or_zero();
            if bend_n.length_squared() > 1e-8 {
                let target_x = (bend_n - solved_dir * bend_n.dot(solved_dir)).normalize_or_zero();
                let cur_x = world_rot * Vec3::X;
                let cur_x_proj = (cur_x - solved_dir * cur_x.dot(solved_dir)).normalize_or_zero();
                if target_x.length_squared() > 1e-8 && cur_x_proj.length_squared() > 1e-8 {
                    let twist = Quat::from_rotation_arc(cur_x_proj, target_x);
                    world_rot = (twist * world_rot).normalize();
                }
            }
        }
        let solved_local = (parent_world_rot.inverse() * world_rot).normalize();
        let orig_local = if skel.blender_rest_frame {
            let rq = skel.bones[id].rest_orientation();
            (rq * orig_locals[i] * rq.inverse()).normalize()
        } else {
            orig_locals[i]
        };
        let (mut ex, mut ey, mut ez) = solved_local.to_euler(glam::EulerRot::XYZ);
        let (ox, oy, oz) = orig_local.to_euler(glam::EulerRot::XYZ);
        let bone = &skel.bones[id];
        let mut comps = [ex, ey, ez];
        let orig_comps = [ox, oy, oz];
        for c in 0..3 {
            if bone.ik_lock[c] {
                comps[c] = orig_comps[c];
            } else {
                let follow = bone.ik_stiffness[c].clamp(0.0, 1.0);
                comps[c] = orig_comps[c] + (comps[c] - orig_comps[c]) * follow;
            }
            if let (Some(mn), Some(mx)) = (bone.ik_limit_min, bone.ik_limit_max) {
                let (lo, hi) = match c {
                    0 => (mn.x, mx.x),
                    1 => (mn.y, mx.y),
                    _ => (mn.z, mx.z),
                };
                comps[c] = comps[c].clamp(lo.min(hi), lo.max(hi));
            }
        }
        (ex, ey, ez) = (comps[0], comps[1], comps[2]);
        let mut delta_rot = Quat::from_euler(glam::EulerRot::XYZ, ex, ey, ez).normalize();
        if let Some(lim) = skel.bones[id].limits {
            delta_rot = lim.clamp_quat(delta_rot);
        }
        let local_rot = if skel.blender_rest_frame {
            let rq = skel.bones[id].rest_orientation();
            (rq.inverse() * delta_rot * rq).normalize()
        } else {
            delta_rot
        };
        if i + 1 == end_idx {
            tip_parent_world = parent_world_rot;
        }
        if let Some(b) = skel.bones.get_mut(id) {
            b.set_local_rotation(local_rot);
            if stretch_factors[i] > 1.0 + 1e-9 {
                // Own-scale factor relative to the accumulated parent stretch
                // (inherited linear parts already carry ancestors' factors,
                // so writing the full factor here would compound lengths).
                let parent_factor = if i > 0 { stretch_factors[i - 1] } else { 1.0 };
                let own_factor = stretch_factors[i] / parent_factor.max(1e-9);
                let dir = b.rest_dir();
                let par = b.scale.dot(dir);
                b.scale += dir * (par * (own_factor - 1.0));
            }
        }
        parent_world_rot = (parent_world_rot * delta_rot).normalize();
        tip_solved_world = parent_world_rot;
    }

    // End-effector orientation weight: blend the tip bone's world rotation
    // back toward its pre-solve orientation.
    let rot_w = params.rot_weight.clamp(0.0, 1.0);
    if rot_w < 0.999 && end_idx >= 1 {
        let tip_id = &chain[end_idx - 1];
        let desired_world = tip_solved_world.slerp(orig_tip_world_rot, 1.0 - rot_w);
        let mut delta_rot = (tip_parent_world.inverse() * desired_world).normalize();
        if let Some(lim) = skel.bones[tip_id].limits {
            delta_rot = lim.clamp_quat(delta_rot);
        }
        let local_rot = if skel.blender_rest_frame {
            let rq = skel.bones[tip_id].rest_orientation();
            (rq.inverse() * delta_rot * rq).normalize()
        } else {
            delta_rot
        };
        if let Some(b) = skel.bones.get_mut(tip_id) {
            b.set_local_rotation(local_rot);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;
    use std::collections::BTreeMap;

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

    fn ik(
        skel: &mut RigSkeleton,
        chain_len: usize,
        target: Vec3,
        pole: Option<Vec3>,
        pole_angle_rad: f32,
        use_tail: bool,
        rot_weight: f32,
    ) {
        let cons = vec![RigConstraint::IkChain {
            name: "ik".into(),
            tip_bone: "b2".into(),
            chain_len,
            target,
            pole,
            weight: 1.0,
            pole_angle_rad,
            use_tail,
            rot_weight,
            solver: IkSolverKind::Fabrik,
            target_bone: None,
        }];
        evaluate_rig_constraints(skel, &BTreeMap::new(), &cons).unwrap();
    }

    fn quat_angle(q: Quat) -> f32 {
        2.0 * q.w.clamp(-1.0, 1.0).acos()
    }

    #[test]
    fn ik_chain_len_zero_and_use_tail() {
        let mut skel = chain3();
        ik(&mut skel, 0, Vec3::new(1.5, 1.0, 0.0), None, 0.0, true, 1.0);
        let poses = skel.evaluate_world_poses().unwrap();
        let d = (poses["b2"].world_tail - Vec3::new(1.5, 1.0, 0.0)).length();
        assert!(d < 0.08, "chain_len=0 (to root) tip reach dist={d}");

        let mut skel = chain3();
        ik(&mut skel, 3, Vec3::new(2.0, 0.6, 0.0), None, 0.0, false, 1.0);
        let poses = skel.evaluate_world_poses().unwrap();
        let dh = (poses["b2"].world_head - Vec3::new(2.0, 0.6, 0.0)).length();
        assert!(dh < 0.15, "use_tail=false head reach dist={dh}");
        let dt = (poses["b2"].world_tail - Vec3::new(2.0, 0.6, 0.0)).length();
        assert!(dt > 0.5, "tail should overshoot past head target, dist={dt}");
    }

    #[test]
    fn ik_pole_angle_flips_bend_plane() {
        let bend_y = |angle: f32| -> f32 {
            let mut skel = chain3();
            ik(
                &mut skel,
                3,
                Vec3::new(1.5, 0.0, 0.0),
                Some(Vec3::new(1.5, 1.0, 0.0)),
                angle,
                true,
                1.0,
            );
            skel.evaluate_world_poses().unwrap()["b1"].world_head.y
        };
        assert!(bend_y(0.0) > 0.08, "pole up bends +Y: {}", bend_y(0.0));
        assert!(bend_y(std::f32::consts::PI) < -0.08, "pole angle pi bends -Y");
    }

    #[test]
    fn ik_stretch_elongates_beyond_reach() {
        let mut skel = chain3();
        ik(&mut skel, 3, Vec3::new(4.5, 0.0, 0.0), None, 0.0, true, 1.0);
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(
            (poses["b2"].world_tail - Vec3::new(4.5, 0.0, 0.0)).length() > 1.0,
            "no-stretch tip must fall short: {:?}",
            poses["b2"].world_tail
        );

        let mut skel = chain3();
        for b in skel.bones.values_mut() {
            b.ik_stretch = 1.0;
        }
        ik(&mut skel, 3, Vec3::new(4.5, 0.0, 0.0), None, 0.0, true, 1.0);
        let poses = skel.evaluate_world_poses().unwrap();
        let d = (poses["b2"].world_tail - Vec3::new(4.5, 0.0, 0.0)).length();
        assert!(d < 0.15, "stretch reaches target, dist={d}");
        assert!(
            (skel.bones["b0"].scale.x - 1.5).abs() < 0.2,
            "b0 stretched scale.x={}",
            skel.bones["b0"].scale.x
        );
    }

    #[test]
    fn ik_stiffness_lock_and_limits() {
        // Stiffness 0 on b1: its local rotation holds the original pose.
        let mut skel = chain3();
        skel.bones.get_mut("b1").unwrap().ik_stiffness = [0.0, 0.0, 0.0];
        ik(&mut skel, 3, Vec3::new(1.5, 1.0, 0.0), None, 0.0, true, 1.0);
        assert!(quat_angle(skel.bones["b1"].local_rotation()) < 1e-4, "stiff b1 holds");

        // Lock Z on b1: solved Euler Z component stays at the original (0).
        let mut skel = chain3();
        skel.bones.get_mut("b1").unwrap().ik_lock = [false, false, true];
        ik(&mut skel, 3, Vec3::new(1.5, 1.0, 0.0), None, 0.0, true, 1.0);
        let (_, _, ez) = skel.bones["b1"].local_rotation().to_euler(glam::EulerRot::XYZ);
        assert!(ez.abs() < 1e-4, "locked Z euler: {ez}");

        // IK limits clamp the solved Euler Z to +-0.1 rad.
        let mut skel = chain3();
        {
            let b = skel.bones.get_mut("b1").unwrap();
            b.ik_limit_min = Some(Vec3::new(-1.0, -1.0, -0.1));
            b.ik_limit_max = Some(Vec3::new(1.0, 1.0, 0.1));
        }
        ik(&mut skel, 3, Vec3::new(1.5, 1.5, 0.0), None, 0.0, true, 1.0);
        let (_, _, ez) = skel.bones["b1"].local_rotation().to_euler(glam::EulerRot::XYZ);
        assert!(ez.abs() <= 0.1001, "ik limit clamps Z euler: {ez}");
    }

    #[test]
    fn ik_rot_weight_preserves_tip_orientation() {
        let mut skel = chain3();
        ik(&mut skel, 3, Vec3::new(1.5, 1.0, 0.0), None, 0.0, true, 0.0);
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(
            quat_angle(poses["b2"].world_rot) < 1e-3,
            "rot_weight=0 keeps tip orientation: {}",
            quat_angle(poses["b2"].world_rot)
        );
        // Orientation-first trade-off of the FABRIK substrate: the tip head
        // must land near the solved chain end (within one bone length of the
        // target) while orientation is preserved exactly.
        let dh = (poses["b2"].world_head - Vec3::new(1.5, 1.0, 0.0)).length();
        assert!(dh < 1.05, "head near solved position, dist={dh}");

        let mut skel = chain3();
        ik(&mut skel, 3, Vec3::new(1.5, 1.0, 0.0), None, 0.0, true, 1.0);
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(
            quat_angle(poses["b2"].world_rot) > 0.1,
            "rot_weight=1 lets tip orientation follow: {}",
            quat_angle(poses["b2"].world_rot)
        );
    }

    #[test]
    fn snap_setup_recovers_pole_in_bend_plane() {
        let mut skel = chain3();
        // Bend the chain: b0 +30deg, b1 -50deg about Z.
        skel.bones.get_mut("b0").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, 30f32.to_radians());
        skel.bones.get_mut("b1").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, -50f32.to_radians());
        let setup = snap_ik_setup_from_fk(&skel, "b2", 3).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let pole = setup.pole.expect("bent chain must recover a pole");
        let root = poses["b0"].world_head;
        let mid = poses["b1"].world_head;
        let axis = (setup.target - root).normalize();
        // Pole offset from the joint is perpendicular to root->target axis
        // and aligned with the joint's existing bend offset direction.
        let off = pole - mid;
        assert!(off.dot(axis).abs() < 1e-4, "pole offset perpendicular: {}", off.dot(axis));
        let bend_dir = mid - root - axis * (mid - root).dot(axis);
        assert!(bend_dir.length() > 0.05, "fixture must actually bend");
        assert!(off.normalize().dot(bend_dir.normalize()) > 0.999, "pole follows bend dir");
        // Distance = mid bone length (1.0).
        assert!((off.length() - 1.0).abs() < 1e-4, "pole distance {}", off.length());
        assert_eq!(setup.stretch_factors.len(), 3);
        assert!(setup.stretch_factors.iter().all(|f| (*f - 1.0).abs() < 1e-4));
    }

    #[test]
    fn snap_fk_to_ik_copies_scale_and_bakes() {
        // Stretch IK changes scales; snap must copy them into FK channels.
        let mut skel = chain3();
        for b in skel.bones.values_mut() {
            b.ik_stretch = 1.0;
        }
        let cons = vec![RigConstraint::IkChain {
            name: "ik".into(),
            tip_bone: "b2".into(),
            chain_len: 3,
            target: Vec3::new(4.5, 0.0, 0.0),
            pole: None,
            weight: 1.0,
            pole_angle_rad: 0.0,
            use_tail: true,
            rot_weight: 1.0,
            solver: IkSolverKind::Fabrik,
            target_bone: None,
        }];
        let snapped = snap_fk_to_ik(&mut skel, &cons).unwrap();
        assert!(!snapped.is_empty());
        assert!(
            skel.bones["b0"].scale.x > 1.2,
            "snap copies stretch scale: {}",
            skel.bones["b0"].scale.x
        );
        // Visual keying bake on a fresh skeleton reaches the same pose.
        let mut skel2 = chain3();
        for b in skel2.bones.values_mut() {
            b.ik_stretch = 1.0;
        }
        let baked = bake_visual_keying(&mut skel2, &cons).unwrap();
        assert!(!baked.is_empty());
        assert_eq!(skel2.bones["b0"].scale, skel.bones["b0"].scale);
    }

    #[test]
    fn parent_switch_no_pop_then_follows() {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("root", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "hand",
            Some("root".into()),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.5, 0.0),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "prop",
            None,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 1.5, 0.0),
        ))
        .unwrap();
        let before = skel.evaluate_world_poses().unwrap()["prop"].world_head;
        let switch = compute_parent_switch(&skel, "prop", &[("hand".to_string(), 1.0)]).unwrap();
        apply_parent_switch(&mut skel, &switch, 1.0).unwrap();
        let after = skel.evaluate_world_poses().unwrap()["prop"].world_head;
        assert!((after - before).length() < 1e-4, "no-pop switch: {before:?} -> {after:?}");
        // Move the hand; the prop must follow by the same delta.
        skel.bones.get_mut("hand").unwrap().local_pos.y += 2.0;
        apply_parent_switch(&mut skel, &switch, 1.0).unwrap();
        let followed = skel.evaluate_world_poses().unwrap()["prop"].world_head;
        assert!(
            (followed - before - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4,
            "prop follows hand delta: {followed:?} vs {before:?}"
        );
        // Validation.
        assert!(compute_parent_switch(&skel, "prop", &[]).is_err());
        assert!(compute_parent_switch(&skel, "nope", &[("hand".into(), 1.0)]).is_err());
    }

    #[test]
    fn rig07_itasc_respects_pole_target() {
        let mut skel = RigSkeleton::new();
        let mut b0 = RigBone::new("b0", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        b0.local_rot = Quat::from_rotation_z(0.2);
        let b1 = RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        );
        skel.add_bone(b0).unwrap();
        skel.add_bone(b1).unwrap();
        let params = IkChainParams {
            solver: IkSolverKind::Itasc,
            rot_weight: 0.0,
            ..Default::default()
        };
        let target = Vec3::new(0.0, 1.2, 0.0);
        let mut skel_pos = skel.clone();
        solve_ik_chain(&mut skel_pos, "b1", 2, target, Some(Vec3::new(1.0, 0.6, 0.0)), 1.0, &params)
            .unwrap();
        let mut skel_neg = skel;
        solve_ik_chain(&mut skel_neg, "b1", 2, target, Some(Vec3::new(-1.0, 0.6, 0.0)), 1.0, &params)
            .unwrap();
        let mid_pos = skel_pos.evaluate_world_poses().unwrap()["b0"].world_tail;
        let mid_neg = skel_neg.evaluate_world_poses().unwrap()["b0"].world_tail;
        assert!(mid_pos.x > 0.1 && mid_neg.x < -0.1, "iTaSC pole must steer elbow: +={mid_pos:?}, -={mid_neg:?}");

        // Blender 5.3.1 bent-rest parity: eb0=(0,0,0)->(0.05,0,1), eb1=(0.05,0,1)->(0,0,2),
        // target=(0,0,1.2), pole=(1,0,0.6) -> Blender b0.tail ~ [0.8005, 0.0401, 0.6001], tip ~ [0, 0, 1.2].
        let mut skel_bl = RigSkeleton::new();
        skel_bl
            .add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(0.05, 0.0, 1.0)))
            .unwrap();
        skel_bl
            .add_bone(RigBone::new(
                "b1",
                Some("b0".into()),
                Vec3::new(0.05, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 2.0),
            ))
            .unwrap();
        solve_ik_chain(
            &mut skel_bl,
            "b1",
            2,
            Vec3::new(0.0, 0.0, 1.2),
            Some(Vec3::new(1.0, 0.0, 0.6)),
            1.0,
            &params,
        )
        .unwrap();
        let poses_bl = skel_bl.evaluate_world_poses().unwrap();
        assert!(
            poses_bl["b0"].world_tail.x > 0.7 && (poses_bl["b1"].world_tail - Vec3::new(0.0, 0.0, 1.2)).length() < 0.02,
            "bent-rest iTaSC pole must match Blender (~[0.80,0,0.60] / [0,0,1.2]): mid={:?}, tip={:?}",
            poses_bl["b0"].world_tail,
            poses_bl["b1"].world_tail
        );
    }
}
