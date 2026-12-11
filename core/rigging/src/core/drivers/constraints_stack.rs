//! Per-bone sequential constraint stack (kernel parity K-RIG4): Blender-style
//! constraint entries with name/enabled/influence and owner/target spaces,
//! evaluated in stack order (each entry sees the pose left by previous
//! entries), following `constraint.cc` at the pinned revision for the
//! damped/locked/track-to/stretch/floor/pivot transforms. The legacy phased
//! `evaluate_rig_constraints` in `constraints.rs` is unchanged.
//!
//! Space handling substrate note: this crate's pose model is channel-based
//! (local_pos/local_rot/scale per bone under identity rest frames), so
//! spaces convert the *desired world transform* of copy/track-style
//! constraints (`World`/`Pose`/`LocalWithParent` pick the source matrix,
//! `Local` uses rest frames, `Custom` uses `constinv` as the space matrix),
//! then convert back to local channels through the parent pose — the same
//! pattern the legacy ChildOf/CopyTransforms evaluators use.

use super::constraints::{DriverChannel, RigConstraint};
use crate::core::graph::skeleton::{
    mat3_to_quat, vec_roll_to_mat3, BoneWorldPose, JointLimits, RigBone, RigSkeleton,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Constraint owner/target space (Blender `Space` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintSpace {
    #[default]
    World,
    Pose,
    LocalWithParent,
    Local,
    Custom,
}

/// Track axis with sign (Blender `TRACK_*` flags 0..5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackAxis {
    PosX,
    NegX,
    #[default]
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl TrackAxis {
    pub fn axis_index(self) -> usize {
        match self {
            TrackAxis::PosX | TrackAxis::NegX => 0,
            TrackAxis::PosY | TrackAxis::NegY => 1,
            TrackAxis::PosZ | TrackAxis::NegZ => 2,
        }
    }
    pub fn is_negative(self) -> bool {
        matches!(self, TrackAxis::NegX | TrackAxis::NegY | TrackAxis::NegZ)
    }
    pub fn unit(self) -> Vec3 {
        let s = if self.is_negative() { -1.0 } else { 1.0 };
        match self.axis_index() {
            0 => Vec3::new(s, 0.0, 0.0),
            1 => Vec3::new(0.0, s, 0.0),
            _ => Vec3::new(0.0, 0.0, s),
        }
    }
}

/// Up axis for TrackTo (Blender `upflag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackUp {
    #[default]
    Y,
    X,
    Z,
}

impl TrackUp {
    pub fn axis_index(self) -> usize {
        match self {
            TrackUp::X => 0,
            TrackUp::Y => 1,
            TrackUp::Z => 2,
        }
    }
}

/// Copy-rotation mix mode (Blender `Copy Rotation` mix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CopyMixMode {
    #[default]
    Replace,
    Add,
    Before,
    After,
}

/// Limit Distance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitDistanceMode {
    Inside,
    Outside,
    #[default]
    OnSurface,
}

/// Floor/MinMax axis (Blender `minmaxflag` TRACK_* encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MinMaxAxis {
    PosX,
    PosY,
    #[default]
    PosZ,
    NegX,
    NegY,
    NegZ,
}

impl MinMaxAxis {
    fn index(self) -> usize {
        match self {
            MinMaxAxis::PosX | MinMaxAxis::NegX => 0,
            MinMaxAxis::PosY | MinMaxAxis::NegY => 1,
            MinMaxAxis::PosZ | MinMaxAxis::NegZ => 2,
        }
    }
    fn positive(self) -> bool {
        matches!(self, MinMaxAxis::PosX | MinMaxAxis::PosY | MinMaxAxis::PosZ)
    }
}

/// StretchTo volume compensation mode (Blender `volmode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StretchVolumeMode {
    #[default]
    Xz,
    X,
    Z,
    None,
}

/// MaintainVolume mode (Blender `SAMEVOL_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaintainVolumeMode {
    #[default]
    Strict,
    Uniform,
    SingleAxis,
}

/// Free (unscaled) axis for MaintainVolume (Blender `SAMEVOL_X/Y/Z`, default Y).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FreeAxis {
    X,
    #[default]
    Y,
    Z,
}

impl FreeAxis {
    pub fn index(self) -> usize {
        match self {
            FreeAxis::X => 0,
            FreeAxis::Y => 1,
            FreeAxis::Z => 2,
        }
    }
}

/// SplineIK Y-scale mode (Blender `CONSTRAINT_SPLINEIK_YS_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplineYScaleMode {
    /// Bones stretch to fit curve fractions (Blender default).
    #[default]
    FitCurve,
    /// Bone length preserved via sphere intersection; pose scale carried.
    Original,
    /// Bone length preserved via sphere intersection at rest length.
    FitRadius,
}

/// SplineIK XZ scale mode (Blender `CONSTRAINT_SPLINEIK_XZS_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplineXzScaleMode {
    #[default]
    None,
    Original,
    Inverse,
    Volumetric,
}

/// Pivot activation axis gate (Blender `PIVOTCON_AXIS_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PivotAxis {
    #[default]
    None,
    NegX,
    NegY,
    NegZ,
    PosX,
    PosY,
    PosZ,
}

fn default_true_entry() -> bool {
    true
}

fn default_one_entry() -> f32 {
    1.0
}

/// One evaluated constraint stack entry: kind plus stack metadata
/// (Blender `bConstraint` name/enabled/influence/spaces/constinv).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigConstraintEntry {
    pub name: String,
    pub kind: RigConstraint,
    #[serde(default = "default_true_entry")]
    pub enabled: bool,
    #[serde(default = "default_one_entry")]
    pub influence: f32,
    #[serde(default)]
    pub owner_space: ConstraintSpace,
    #[serde(default)]
    pub target_space: ConstraintSpace,
    /// Custom space matrix (only used when a space is `Custom`).
    #[serde(default)]
    pub constinv: Option<Mat4>,
}

impl RigConstraintEntry {
    pub fn new(name: impl Into<String>, kind: RigConstraint) -> Self {
        Self {
            name: name.into(),
            kind,
            enabled: true,
            influence: 1.0,
            owner_space: ConstraintSpace::World,
            target_space: ConstraintSpace::World,
            constinv: None,
        }
    }
}

/// Blender `compute_child_of_inverse` equivalent: the inverse offset a
/// ChildOf constraint captures at bind time, `(pos, rot)` such that
/// `parent_world * offset == bone rest world matrix`.
pub fn compute_child_of_inverse(
    parent_world: Mat4,
    bone_rest_head: Vec3,
    bone_rest_rot: Quat,
) -> (Vec3, Quat) {
    let rest_mat = Mat4::from_translation(bone_rest_head) * Mat4::from_quat(bone_rest_rot);
    let inv = parent_world.inverse() * rest_mat;
    let lin = Mat3::from_cols(
        Vec3::new(inv.col(0).x, inv.col(0).y, inv.col(0).z),
        Vec3::new(inv.col(1).x, inv.col(1).y, inv.col(1).z),
        Vec3::new(inv.col(2).x, inv.col(2).y, inv.col(2).z),
    );
    let pos = Vec3::new(inv.col(3).x, inv.col(3).y, inv.col(3).z);
    (pos, mat3_to_quat(lin))
}

fn bone_pose_of<'a>(
    poses: &'a BTreeMap<String, BoneWorldPose>,
    id: &str,
) -> Option<&'a BoneWorldPose> {
    poses.get(id)
}

fn parent_world(
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    bone: &RigBone,
) -> (Vec3, Quat) {
    match bone.parent.as_ref().and_then(|p| poses.get(p)) {
        Some(pw) => (pw.world_head, pw.world_rot),
        None => (Vec3::ZERO, Quat::IDENTITY),
    }
}

/// Rest offset of `bone` from its parent head (or its own head at roots,
/// matching the legacy evaluators' fallback).
fn rest_offset_of(skel: &RigSkeleton, bone: &RigBone) -> Vec3 {
    match bone.parent.as_ref().and_then(|p| skel.bones.get(p)) {
        Some(pb) => bone.head - pb.head,
        None => bone.head,
    }
}

fn parent_lin_of(skel: &RigSkeleton, poses: &BTreeMap<String, BoneWorldPose>, bone: &RigBone) -> Mat3 {
    bone.parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pp| mat4_lin_of(pp.skin_mat))
        .unwrap_or(Mat3::IDENTITY)
}

/// Writes desired world head/rotation into local channels (blended).
fn set_local_from_world(
    skel: &mut RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    bone_id: &str,
    want_head: Vec3,
    want_rot: Quat,
    inf: f32,
) {
    let Some(bone_ref) = skel.bones.get(bone_id).cloned() else {
        return;
    };
    let (pwh, pwr) = parent_world(skel, poses, &bone_ref);
    let rest_off = rest_offset_of(skel, &bone_ref);
    let parent_lin = parent_lin_of(skel, poses, &bone_ref);
    let desired_pos = parent_lin.inverse() * (want_head - pwh) - rest_off;
    let desired_rot = (pwr.inverse() * want_rot).normalize();
    if let Some(b) = skel.bones.get_mut(bone_id) {
        b.local_pos = b.local_pos.lerp(desired_pos, inf);
        b.set_local_rotation(b.local_rotation().slerp(desired_rot, inf));
    }
}

/// Writes only the position part of a desired world head.
fn set_local_pos_from_world(
    skel: &mut RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    bone_id: &str,
    want_head: Vec3,
    inf: f32,
) {
    let Some(bone_ref) = skel.bones.get(bone_id).cloned() else {
        return;
    };
    let (pwh, _pwr) = parent_world(skel, poses, &bone_ref);
    let rest_off = rest_offset_of(skel, &bone_ref);
    let parent_lin = parent_lin_of(skel, poses, &bone_ref);
    let desired_pos = parent_lin.inverse() * (want_head - pwh) - rest_off;
    if let Some(b) = skel.bones.get_mut(bone_id) {
        b.local_pos = b.local_pos.lerp(desired_pos, inf);
    }
}

fn pose_mat_of(bone: &RigBone, pose: &BoneWorldPose) -> Mat4 {
    pose.skin_mat * Mat4::from_translation(bone.head)
}

fn space_matrix(
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    target_bone: &str,
    space: ConstraintSpace,
    constinv: Option<Mat4>,
) -> Option<Mat4> {
    match space {
        ConstraintSpace::World => Some(Mat4::IDENTITY),
        ConstraintSpace::Custom => Some(constinv.unwrap_or(Mat4::IDENTITY)),
        ConstraintSpace::Pose => {
            let bone = skel.bones.get(target_bone)?;
            let pose = poses.get(target_bone)?;
            Some(pose_mat_of(bone, pose))
        }
        ConstraintSpace::LocalWithParent => {
            let bone = skel.bones.get(target_bone)?;
            let parent_id = bone.parent.as_ref()?;
            let pbone = skel.bones.get(parent_id)?;
            let ppose = poses.get(parent_id)?;
            Some(pose_mat_of(pbone, ppose))
        }
        ConstraintSpace::Local => {
            let bone = skel.bones.get(target_bone)?;
            Some(
                Mat4::from_translation(bone.head)
                    * Mat4::from_quat(bone.rest_orientation()),
            )
        }
    }
}

fn kind_influence(kind: &RigConstraint) -> f32 {
    let inf = match kind {
        RigConstraint::IkChain { weight, .. } => *weight,
        RigConstraint::AimAt { weight, .. } => *weight,
        RigConstraint::CopyRot { influence, .. }
        | RigConstraint::CopyTransforms { influence, .. }
        | RigConstraint::LimitRotation { influence, .. }
        | RigConstraint::LimitLocation { influence, .. }
        | RigConstraint::ChildOf { influence, .. }
        | RigConstraint::CopyLocation { influence, .. }
        | RigConstraint::CopyScale { influence, .. }
        | RigConstraint::CopyRotation { influence, .. }
        | RigConstraint::DampedTrack { influence, .. }
        | RigConstraint::LockedTrack { influence, .. }
        | RigConstraint::TrackTo { influence, .. }
        | RigConstraint::LimitScale { influence, .. }
        | RigConstraint::LimitDistance { influence, .. }
        | RigConstraint::Floor { influence, .. }
        | RigConstraint::StretchTo { influence, .. }
        | RigConstraint::MaintainVolume { influence, .. }
        | RigConstraint::FollowPath { influence, .. }
        | RigConstraint::ClampTo { influence, .. }
        | RigConstraint::Shrinkwrap { influence, .. }
        | RigConstraint::Pivot { influence, .. }
        | RigConstraint::Action { influence, .. }
        | RigConstraint::Armature { influence, .. }
        | RigConstraint::SplineIk { influence, .. } => *influence,
        RigConstraint::Driver { .. } => 1.0,
    };
    if inf.is_finite() {
        inf.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Evaluates a Blender-style constraint stack sequentially (per entry, in
/// order, each seeing the previous entries' pose). Per-kind influence is
/// multiplied by the entry influence. Existing legacy phased evaluation
/// (`evaluate_rig_constraints`) is unchanged for old stacks.
pub fn evaluate_rig_constraint_entries(
    skel: &mut RigSkeleton,
    controls: &BTreeMap<String, f32>,
    entries: &[RigConstraintEntry],
) -> Result<(), String> {
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        let inf = entry.influence.clamp(0.0, 1.0) * kind_influence(&entry.kind);
        if inf <= 1e-6 {
            continue;
        }
        evaluate_entry(skel, controls, entry, inf)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn evaluate_entry(
    skel: &mut RigSkeleton,
    controls: &BTreeMap<String, f32>,
    entry: &RigConstraintEntry,
    inf: f32,
) -> Result<(), String> {
    let poses = skel.evaluate_world_poses()?;
    match &entry.kind {
        RigConstraint::Driver {
            bone,
            channel,
            source_ctrl,
            multiplier,
            offset,
        } => {
            let v = controls.get(source_ctrl).copied().unwrap_or(0.0) * multiplier + offset;
            if let Some(b) = skel.bones.get_mut(bone) {
                match channel {
                    DriverChannel::RotX => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_x(v.to_radians())).normalize()
                    }
                    DriverChannel::RotY => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_y(v.to_radians())).normalize()
                    }
                    DriverChannel::RotZ => {
                        b.local_rot =
                            (b.local_rot * Quat::from_rotation_z(v.to_radians())).normalize()
                    }
                    DriverChannel::PosX => b.local_pos.x += v,
                    DriverChannel::PosY => b.local_pos.y += v,
                    DriverChannel::PosZ => b.local_pos.z += v,
                }
            }
        }
        RigConstraint::LimitRotation {
            bone,
            min_deg,
            max_deg,
            ..
        } => {
            if let Some(b) = skel.bones.get_mut(bone) {
                let lim = JointLimits::from_deg(*min_deg, *max_deg);
                let clamped = lim.clamp_quat(b.local_rotation());
                b.set_local_rotation(b.local_rotation().slerp(clamped, inf));
            }
        }
        RigConstraint::LimitLocation {
            bone,
            min_pos,
            max_pos,
            ..
        } => {
            if let Some(b) = skel.bones.get_mut(bone) {
                let clamped = b.local_pos.clamp(*min_pos, *max_pos);
                b.local_pos = b.local_pos.lerp(clamped, inf);
            }
        }
        RigConstraint::LimitScale {
            bone,
            min_scale,
            max_scale,
            ..
        } => {
            if let Some(b) = skel.bones.get_mut(bone) {
                b.scale = b.scale.lerp(b.scale.clamp(*min_scale, *max_scale), inf);
            }
        }
        RigConstraint::CopyRot {
            bone,
            source,
            ..
        } => {
            if let Some(src_rot) = skel.bones.get(source).map(|b| b.local_rot) {
                if let Some(dst) = skel.bones.get_mut(bone) {
                    dst.set_local_rotation(dst.local_rotation().slerp(src_rot, inf));
                }
            }
        }
        RigConstraint::CopyRotation {
            bone,
            source,
            mix,
            ..
        } => {
            if let Some(src_rot) = skel.bones.get(source).map(|b| b.local_rotation()) {
                if let Some(dst) = skel.bones.get_mut(bone) {
                    let cur = dst.local_rotation();
                    let desired = match mix {
                        CopyMixMode::Replace => src_rot,
                        CopyMixMode::Add | CopyMixMode::After => cur * src_rot,
                        CopyMixMode::Before => src_rot * cur,
                    }
                    .normalize();
                    dst.set_local_rotation(cur.slerp(desired, inf));
                }
            }
        }
        RigConstraint::CopyLocation {
            bone,
            source,
            use_x,
            use_y,
            use_z,
            invert_x,
            invert_y,
            invert_z,
            offset,
            ..
        } => {
            let src = skel.bones.get(source).cloned();
            let src_pose = bone_pose_of(&poses, source).copied();
            if let (Some(src_bone), Some(src_pose)) = (src, src_pose) {
                let mask = [*use_x, *use_y, *use_z];
                let inv = [*invert_x, *invert_y, *invert_z];
                let picked = |v: Vec3, fallback: Vec3| -> Vec3 {
                    Vec3::new(
                        if mask[0] {
                            if inv[0] { -v.x } else { v.x }
                        } else {
                            fallback.x
                        },
                        if mask[1] {
                            if inv[1] { -v.y } else { v.y }
                        } else {
                            fallback.y
                        },
                        if mask[2] {
                            if inv[2] { -v.z } else { v.z }
                        } else {
                            fallback.z
                        },
                    )
                };
                if entry.target_space == ConstraintSpace::World
                    && entry.owner_space != ConstraintSpace::Local
                {
                    // World-space copy: masked world-head components are
                    // taken from the source head plus offset (invert applies
                    // to channel values in local spaces, not world axes).
                    if let Some(wp) = bone_pose_of(&poses, bone) {
                        let mut want = wp.world_head;
                        if mask[0] {
                            want.x = src_pose.world_head.x + offset.x;
                        }
                        if mask[1] {
                            want.y = src_pose.world_head.y + offset.y;
                        }
                        if mask[2] {
                            want.z = src_pose.world_head.z + offset.z;
                        }
                        set_local_pos_from_world(skel, &poses, bone, want, inf);
                    }
                } else {
                    if let Some(dst) = skel.bones.get_mut(bone) {
                        let cur = dst.local_pos;
                        let want = picked(src_bone.local_pos, cur) + *offset;
                        dst.local_pos = cur.lerp(want, inf);
                    }
                }
            }
        }
        RigConstraint::CopyScale {
            bone,
            source,
            use_x,
            use_y,
            use_z,
            power,
            offset,
            ..
        } => {
            if let Some(src) = skel.bones.get(source).cloned() {
                let pow = |v: f32, p: f32| -> f32 {
                    if v < 0.0 {
                        -((-v).powf(p))
                    } else {
                        v.powf(p)
                    }
                };
                if let Some(dst) = skel.bones.get_mut(bone) {
                    let want = Vec3::new(
                        if *use_x {
                            pow(src.scale.x, power.x) + offset.x
                        } else {
                            dst.scale.x
                        },
                        if *use_y {
                            pow(src.scale.y, power.y) + offset.y
                        } else {
                            dst.scale.y
                        },
                        if *use_z {
                            pow(src.scale.z, power.z) + offset.z
                        } else {
                            dst.scale.z
                        },
                    );
                    dst.scale = dst.scale.lerp(want, inf);
                }
            }
        }
        RigConstraint::AimAt {
            bone, target, ..
        } => {
            if let Some(wp) = bone_pose_of(&poses, bone) {
                let cur_dir = (wp.world_tail - wp.world_head).normalize_or_zero();
                let want_dir = (*target - wp.world_head).normalize_or_zero();
                if cur_dir.length_squared() > 1e-8 && want_dir.length_squared() > 1e-8 {
                    let delta = Quat::from_rotation_arc(cur_dir, want_dir);
                    let new_world = (delta * wp.world_rot).normalize();
                    set_local_from_world(skel, &poses, bone, wp.world_head, new_world, inf);
                }
            }
        }
        RigConstraint::DampedTrack {
            bone,
            target_bone,
            track_axis,
            ..
        } => {
            if let (Some(wp), Some(tp)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
            ) {
                let obvec = (wp.world_rot * track_axis.unit()).normalize_or_zero();
                let tar = (tp.world_head - wp.world_head).normalize_or_zero();
                if obvec.length_squared() > 1e-8 && tar.length_squared() > 1e-8 {
                    let delta = Quat::from_rotation_arc(obvec, tar);
                    let new_world = (delta * wp.world_rot).normalize();
                    set_local_from_world(skel, &poses, bone, wp.world_head, new_world, inf);
                }
            }
        }
        RigConstraint::LockedTrack {
            bone,
            target_bone,
            track_axis,
            lock_axis,
            ..
        } => {
            if let (Some(wp), Some(tp)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
            ) {
                let lock_vec = wp.world_rot * lock_axis.unit();
                let raw = tp.world_head - wp.world_head;
                let proj = raw - lock_vec * raw.dot(lock_vec);
                if proj.length_squared() > 1e-12 {
                    let track_sign = if track_axis.is_negative() { -1.0 } else { 1.0 };
                    let track_vec = proj.normalize() * track_sign;
                    let (li, ti) = (lock_axis.axis_index(), track_axis.axis_index());
                    if li != ti {
                        let third = 3 - li - ti;
                        let third_vec = {
                            let c = lock_vec.cross(track_vec);
                            // Right-handed frame: third = ±(lock × track) by permutation parity.
                            let cyclic = (li + 1) % 3 == ti && (ti + 1) % 3 == third;
                            if cyclic { c } else { -c }
                        };
                        let mut cols = [Vec3::ZERO; 3];
                        cols[li] = lock_vec;
                        cols[ti] = track_vec;
                        cols[third] = third_vec;
                        let frame = Mat3::from_cols(cols[0], cols[1], cols[2]);
                        let want = mat3_to_quat(frame);
                        set_local_from_world(skel, &poses, bone, wp.world_head, want, inf);
                    }
                }
            }
        }
        RigConstraint::TrackTo {
            bone,
            target_bone,
            track_axis,
            up_axis,
            use_target_z_up,
            ..
        } => {
            if let (Some(wp), Some(tp)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
            ) {
                // vectomat port: n starts as owner-target; positive track
                // axes negate (point at target), negative axes keep.
                let mut n = (wp.world_head - tp.world_head).normalize_or_zero();
                if n.length_squared() <= 1e-12 {
                    n = Vec3::Z;
                }
                let axis_idx = track_axis.axis_index();
                if !track_axis.is_negative() {
                    n = -n;
                }
                let up_src = if *use_target_z_up {
                    tp.world_rot * Vec3::Z
                } else {
                    Vec3::Z
                };
                let mut proj = up_src - n * up_src.dot(n);
                if proj.length_squared() <= 1e-12 {
                    proj = Vec3::Y;
                } else {
                    proj = proj.normalize();
                }
                let up_idx = up_axis.axis_index();
                if axis_idx != up_idx {
                    let third = 3 - axis_idx - up_idx;
                    let mut cols = [Vec3::ZERO; 3];
                    cols[axis_idx] = n;
                    cols[up_idx] = proj;
                    let c = n.cross(proj);
                    let cyclic = (axis_idx + 1) % 3 == up_idx && (up_idx + 1) % 3 == third;
                    cols[third] = if cyclic { c } else { -c };
                    let want = mat3_to_quat(Mat3::from_cols(cols[0], cols[1], cols[2]));
                    set_local_from_world(skel, &poses, bone, wp.world_head, want, inf);
                }
            }
        }
        RigConstraint::LimitDistance {
            bone,
            target_bone,
            distance,
            mode,
            ..
        } => {
            if let (Some(wp), Some(tp)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
            ) {
                let delta = wp.world_head - tp.world_head;
                let dist = delta.length();
                if dist > 1e-9 {
                    let dir = delta / dist;
                    let want_dist = match mode {
                        LimitDistanceMode::Inside => dist.min(*distance),
                        LimitDistanceMode::Outside => dist.max(*distance),
                        LimitDistanceMode::OnSurface => *distance,
                    };
                    let want = tp.world_head + dir * want_dist;
                    set_local_pos_from_world(skel, &poses, bone, want, inf);
                }
            }
        }
        RigConstraint::Floor {
            bone,
            target_bone,
            axis,
            offset,
            use_rotation,
            ..
        } => {
            let idx = axis.index();
            let positive = axis.positive();
            let target_wh = match target_bone {
                Some(tb) => bone_pose_of(&poses, tb).map(|p| p.world_head),
                None => None,
            };
            if let Some(wp) = bone_pose_of(&poses, bone) {
                let comp = |v: Vec3| match idx {
                    0 => v.x,
                    1 => v.y,
                    _ => v.z,
                };
                let set_comp = |v: &mut Vec3, val: f32| match idx {
                    0 => v.x = val,
                    1 => v.y = val,
                    _ => v.z = val,
                };
                let mut want = wp.world_head;
                let clamped = if *use_rotation {
                    if let (Some(tb_id), Some(tp)) = (target_bone, target_bone.as_ref().and_then(|t| bone_pose_of(&poses, t))) {
                        let tbone = skel.bones.get(tb_id);
                        if let Some(tbone) = tbone {
                            let tmat = pose_mat_of(tbone, tp);
                            let inv = tmat.inverse();
                            let mut local = inv.transform_point3(wp.world_head);
                            let lc = comp(local);
                            let violated = if positive { lc - *offset < 0.0 } else { lc - *offset > 0.0 };
                            if violated {
                                set_comp(&mut local, *offset);
                                want = tmat.transform_point3(local);
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    let tc = target_wh.map(|t| comp(t)).unwrap_or(0.0);
                    let oc = comp(wp.world_head);
                    let violated = if positive {
                        oc - *offset < tc
                    } else {
                        oc - *offset > tc
                    };
                    if violated {
                        set_comp(&mut want, tc + *offset);
                        true
                    } else {
                        false
                    }
                };
                if clamped {
                    set_local_pos_from_world(skel, &poses, bone, want, inf);
                }
            }
        }
        RigConstraint::StretchTo {
            bone,
            target_bone,
            rest_length,
            bulge,
            volume_mode,
            ..
        } => {
            if let (Some(wp), Some(tp)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
            ) {
                let bone_ref = skel.bones.get(bone).cloned();
                if let Some(bone_ref) = bone_ref {
                    let rest_len = if *rest_length > 1e-9 {
                        *rest_length
                    } else {
                        bone_ref.length()
                    };
                    let dist = (tp.world_head - wp.world_head).length();
                    if dist > 1e-9 && rest_len > 1e-9 {
                        let stretch = dist / rest_len;
                        let dir_local = bone_ref.rest_dir();
                        let bulge_fac = (rest_len / dist).powf(bulge.clamp(0.0, 4.0));
                        if let Some(dst) = skel.bones.get_mut(bone) {
                            let par = dst.scale.dot(dir_local);
                            let mut want = dst.scale + dir_local * (stretch - par);
                            let perp = want - dir_local * want.dot(dir_local);
                            let perp_scaled = match volume_mode {
                                StretchVolumeMode::None => perp,
                                StretchVolumeMode::Xz => perp * bulge_fac.sqrt(),
                                StretchVolumeMode::X => {
                                    Vec3::new(perp.x * bulge_fac, perp.y, perp.z)
                                }
                                StretchVolumeMode::Z => {
                                    Vec3::new(perp.x, perp.y, perp.z * bulge_fac)
                                }
                            };
                            want = dir_local * stretch + perp_scaled;
                            dst.scale = dst.scale.lerp(want, inf);
                        }
                    }
                }
            }
        }
        RigConstraint::MaintainVolume {
            bone,
            volume,
            mode,
            free_axis,
            ..
        } => {
            if let Some(dst) = skel.bones.get_mut(bone) {
                let s = dst.scale;
                let free = free_axis.index();
                let total = match mode {
                    MaintainVolumeMode::Strict => s.x * s.y * s.z,
                    MaintainVolumeMode::Uniform => s[free].powi(3),
                    MaintainVolumeMode::SingleAxis => s[free],
                };
                if total.abs() > 1e-12 {
                    let fac = (*volume / total).sqrt();
                    let mut want = s;
                    for i in 0..3 {
                        if i != free {
                            match i {
                                0 => want.x *= fac,
                                1 => want.y *= fac,
                                _ => want.z *= fac,
                            }
                        }
                    }
                    dst.scale = s.lerp(want, inf);
                }
            }
        }
        RigConstraint::FollowPath {
            bone,
            path,
            offset,
            follow_rotation,
            ..
        } => {
            if path.len() >= 2 && offset.is_finite() {
                let total: f32 = path.windows(2).map(|w| (w[1] - w[0]).length()).sum();
                if total > 1e-9 {
                    let mut target = (offset.rem_euclid(1.0)) * total;
                    let mut pos = path[path.len() - 1];
                    let mut tangent = path[path.len() - 1] - path[path.len() - 2];
                    let mut acc = 0.0f32;
                    for w in path.windows(2) {
                        let seg = (w[1] - w[0]).length();
                        if target <= acc + seg {
                            let u = if seg > 1e-12 { ((target - acc) / seg).clamp(0.0, 1.0) } else { 0.0 };
                            pos = w[0].lerp(w[1], u);
                            tangent = w[1] - w[0];
                            break;
                        }
                        acc += seg;
                        let _ = &mut target;
                    }
                    if let Some(wp) = bone_pose_of(&poses, bone).copied() {
                        if *follow_rotation && tangent.length_squared() > 1e-12 {
                            let bone_ref = skel.bones.get(bone).cloned();
                            if let Some(bone_ref) = bone_ref {
                                let cur_dir = (wp.world_tail - wp.world_head).normalize_or_zero();
                                let want_dir = tangent.normalize();
                                let delta = Quat::from_rotation_arc(cur_dir, want_dir);
                                let want_rot = (delta * wp.world_rot).normalize();
                                set_local_from_world(skel, &poses, bone, pos, want_rot, inf);
                            }
                        } else {
                            set_local_pos_from_world(skel, &poses, bone, pos, inf);
                        }
                    }
                }
            }
        }
        RigConstraint::ClampTo {
            bone, target_bone, ..
        }
        | RigConstraint::Shrinkwrap {
            bone, target_bone, ..
        } => {
            if let (Some(wp), Some(tp), Some(tbone)) = (
                bone_pose_of(&poses, bone),
                bone_pose_of(&poses, target_bone),
                skel.bones.get(target_bone),
            ) {
                let (a, b) = (tp.world_head, tp.world_tail);
                let ab = b - a;
                let t = if ab.length_squared() > 1e-12 {
                    ((wp.world_head - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let want = a + ab * t;
                let _ = tbone;
                set_local_pos_from_world(skel, &poses, bone, want, inf);
            }
        }
        RigConstraint::Pivot {
            bone,
            target_bone,
            offset,
            offset_absolute,
            rot_axis,
            ..
        } => {
            if let Some(wp) = bone_pose_of(&poses, bone).copied() {
                // Activation gate on the owner's Euler XYZ rotation.
                let (ex, ey, ez) = wp.world_rot.to_euler(glam::EulerRot::XYZ);
                let gated = match rot_axis {
                    PivotAxis::None => false,
                    PivotAxis::NegX => ex > 0.0,
                    PivotAxis::NegY => ey > 0.0,
                    PivotAxis::NegZ => ez > 0.0,
                    PivotAxis::PosX => ex < 0.0,
                    PivotAxis::PosY => ey < 0.0,
                    PivotAxis::PosZ => ez < 0.0,
                };
                if !gated {
                    let pivot = match target_bone {
                        Some(tb) => bone_pose_of(&poses, tb)
                            .map(|tp| tp.world_head + *offset)
                            .unwrap_or(wp.world_head + *offset),
                        None => {
                            if *offset_absolute {
                                *offset
                            } else {
                                wp.world_head + *offset
                            }
                        }
                    };
                    let rot_mat = Mat3::from_quat(wp.world_rot);
                    let (axis, angle) = wp.world_rot.to_axis_angle();
                    let mut pivot_corrected = pivot;
                    if angle.abs() > 1e-9 {
                        let dvec = pivot - wp.world_head;
                        let proj = axis * dvec.dot(axis);
                        pivot_corrected = pivot - proj;
                    }
                    let want = pivot_corrected + rot_mat * (wp.world_head - pivot_corrected);
                    set_local_pos_from_world(skel, &poses, bone, want, inf);
                }
            }
        }
        RigConstraint::Action {
            bone,
            channel_values,
            ..
        } => {
            let bone_ref = skel.bones.get(bone).cloned();
            if let Some(mut b) = bone_ref {
                let old_pos = b.local_pos;
                let old_rot = b.local_rotation();
                let old_scale = b.scale;
                let mut want_pos = old_pos;
                let mut want_scale = old_scale;
                let mut euler = b.euler_rot;
                let mut touched_rot = false;
                for (path, val) in channel_values {
                    match path.as_str() {
                        "loc.x" => want_pos.x = *val,
                        "loc.y" => want_pos.y = *val,
                        "loc.z" => want_pos.z = *val,
                        "rot.x" => {
                            euler.x = val.to_radians();
                            touched_rot = true;
                        }
                        "rot.y" => {
                            euler.y = val.to_radians();
                            touched_rot = true;
                        }
                        "rot.z" => {
                            euler.z = val.to_radians();
                            touched_rot = true;
                        }
                        "scale.x" => want_scale.x = *val,
                        "scale.y" => want_scale.y = *val,
                        "scale.z" => want_scale.z = *val,
                        _ => {}
                    }
                }
                let want_rot = if touched_rot {
                    Quat::from_euler(glam::EulerRot::XYZ, euler.x, euler.y, euler.z)
                } else {
                    old_rot
                };
                if let Some(dst) = skel.bones.get_mut(bone) {
                    dst.local_pos = old_pos.lerp(want_pos, inf);
                    dst.scale = old_scale.lerp(want_scale, inf);
                    dst.set_local_rotation(old_rot.slerp(want_rot, inf));
                }
            }
        }
        RigConstraint::Armature {
            bone,
            targets,
            preserve_volume,
            ..
        } => {
            let mut wsum = 0.0f32;
            let mut want_head = Vec3::ZERO;
            let mut want_scale = Vec3::ZERO;
            let mut acc_rot = Quat::IDENTITY;
            for (tb, w) in targets {
                if *w <= 0.0 || !w.is_finite() {
                    continue;
                }
                if let (Some(tp), Some(tbone)) = (
                    bone_pose_of(&poses, tb),
                    skel.bones.get(tb),
                ) {
                    wsum += *w;
                    want_head += tp.world_head * *w;
                    want_scale += tbone.scale * *w;
                    acc_rot = acc_rot.slerp(tp.world_rot, *w / wsum);
                }
            }
            if wsum > 1e-9 {
                want_head /= wsum;
                want_scale /= wsum;
                if *preserve_volume {
                    let vol = want_scale.x * want_scale.y * want_scale.z;
                    if vol.abs() > 1e-12 {
                        want_scale *= (1.0 / vol).cbrt();
                    }
                }
                set_local_from_world(skel, &poses, bone, want_head, acc_rot, inf);
                if let Some(dst) = skel.bones.get_mut(bone) {
                    dst.scale = dst.scale.lerp(want_scale, inf);
                }
            }
        }
        RigConstraint::SplineIk {
            bone,
            chain_len,
            path,
            path_radii,
            even_splits,
            y_scale_mode,
            xz_scale_mode,
            use_original_scale,
            no_curve_radius,
            bulge,
            use_bulge_min,
            bulge_min,
            use_bulge_max,
            bulge_max,
            bulge_smooth,
            ..
        } => {
            solve_spline_ik(
                skel,
                bone,
                *chain_len,
                path,
                path_radii,
                *even_splits,
                *y_scale_mode,
                *xz_scale_mode,
                *use_original_scale,
                *no_curve_radius,
                *bulge,
                *use_bulge_min,
                *bulge_min,
                *use_bulge_max,
                *bulge_max,
                *bulge_smooth,
                inf,
            )?;
        }
        RigConstraint::ChildOf {
            bone,
            parent_space,
            rest_offset_pos,
            rest_offset_rot,
            ..
        } => {
            if let (Some(space_pose), Some(bone_ref)) = (
                bone_pose_of(&poses, parent_space),
                skel.bones.get(bone).cloned(),
            ) {
                let want_wh =
                    space_pose.world_head + space_pose.world_rot * (*rest_offset_pos);
                let want_wr = (space_pose.world_rot * rest_offset_rot.normalize()).normalize();
                let (pwh, pwr) = parent_world(skel, &poses, &bone_ref);
                let rest_off = rest_offset_of(skel, &bone_ref);
                let desired_pos = pwr.inverse() * (want_wh - pwh) - rest_off;
                let desired_rot = (pwr.inverse() * want_wr).normalize();
                if let Some(dst) = skel.bones.get_mut(bone) {
                    dst.local_pos = dst.local_pos.lerp(desired_pos, inf);
                    dst.set_local_rotation(dst.local_rotation().slerp(desired_rot, inf));
                }
            }
        }
        RigConstraint::CopyTransforms { bone, source, .. } => {
            if let (Some(src_pose), Some(bone_ref)) = (
                bone_pose_of(&poses, source),
                skel.bones.get(bone).cloned(),
            ) {
                set_local_from_world(
                    skel,
                    &poses,
                    bone,
                    src_pose.world_head,
                    src_pose.world_rot,
                    inf,
                );
                let _ = bone_ref;
            }
        }
        RigConstraint::IkChain {
            tip_bone,
            chain_len,
            target,
            pole,
            pole_angle_rad,
            use_tail,
            rot_weight,
            solver,
            ..
        } => {
            crate::core::drivers::constraints::solve_ik_chain(
                skel,
                tip_bone,
                *chain_len,
                *target,
                *pole,
                inf,
                &crate::core::drivers::constraints::IkChainParams {
                    pole_angle_rad: *pole_angle_rad,
                    use_tail: *use_tail,
                    rot_weight: *rot_weight,
                    solver: *solver,
                },
            )?;
        }
    }
    Ok(())
}

fn polar_parts_pub(l: Mat3) -> (Mat3, Vec3) {
    crate::core::graph::skeleton::polar_parts(l)
}

fn mat4_lin_of(m: Mat4) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
        Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
        Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
    )
}

/// Sets a bone's channels from a desired world head + linear part,
/// blending position by `inf_pos` and rotation/scale by `inf_rot`.
fn set_bone_from_desired(
    skel: &mut RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    bone_id: &str,
    want_head: Vec3,
    want_lin: Mat3,
    inf_pos: f32,
    inf_rot: f32,
) {
    let Some(bone_ref) = skel.bones.get(bone_id).cloned() else {
        return;
    };
    let (pwh, pwr) = parent_world(skel, poses, &bone_ref);
    let parent_lin = bone_ref
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pp| mat4_lin_of(pp.skin_mat))
        .unwrap_or(Mat3::IDENTITY);
    let rest_off = rest_offset_of(skel, &bone_ref);
    let _ = pwr;
    let desired_pos = parent_lin.inverse() * (want_head - pwh) - rest_off;
    let local_lin = parent_lin.inverse() * want_lin;
    let (rloc, scales) = polar_parts_pub(local_lin);
    let desired_rot = mat3_to_quat(rloc);
    if let Some(b) = skel.bones.get_mut(bone_id) {
        b.local_pos = b.local_pos.lerp(desired_pos, inf_pos);
        b.set_local_rotation(b.local_rotation().slerp(desired_rot, inf_rot));
        b.scale = b.scale.lerp(scales, inf_rot);
    }
}

fn path_cumlen(path: &[Vec3]) -> Vec<f32> {
    let mut cum = vec![0.0f32; path.len()];
    for i in 1..path.len() {
        cum[i] = cum[i - 1] + (path[i] - path[i - 1]).length();
    }
    cum
}

fn path_point_at(path: &[Vec3], cum: &[f32], t: f32) -> (Vec3, usize, f32) {
    let total = *cum.last().unwrap_or(&0.0);
    if total <= 1e-12 || path.is_empty() {
        return (path.first().copied().unwrap_or(Vec3::ZERO), 0, 0.0);
    }
    let target = (t.clamp(0.0, 1.0)) * total;
    let mut i = 0usize;
    while i + 1 < path.len() - 1 + 1 && i + 1 < cum.len() && cum[i + 1] < target {
        i += 1;
    }
    if i + 1 >= path.len() {
        return (*path.last().unwrap(), path.len() - 1, 0.0);
    }
    let seg = (cum[i + 1] - cum[i]).max(1e-12);
    let f = ((target - cum[i]) / seg).clamp(0.0, 1.0);
    (path[i].lerp(path[i + 1], f), i, f)
}

fn path_radius_at(radii: &[f32], seg: usize, frac: f32) -> f32 {
    if radii.is_empty() {
        return 1.0;
    }
    let r0 = radii[seg.min(radii.len() - 1)];
    let r1 = radii[(seg + 1).min(radii.len() - 1)];
    r0 + (r1 - r0) * frac
}

/// Sphere–polyline intersection (Blender `position_tail_on_spline`
/// simplified): walk segments from `start_seg` for the first crossing of
/// the sphere of `radius` around `head`, solve on that segment
/// (extrapolating the last segment if the path ends inside the sphere).
fn sphere_tail_on_path(
    path: &[Vec3],
    cum: &[f32],
    head: Vec3,
    radius: f32,
    start_seg: usize,
) -> (Vec3, f32, usize) {
    let total = *cum.last().unwrap_or(&0.0);
    for seg in start_seg..path.len().saturating_sub(1) {
        let (a, b) = (path[seg], path[seg + 1]);
        let ab = b - a;
        let len2 = ab.length_squared();
        if len2 <= 1e-18 {
            continue;
        }
        // |a + t*ab - head|^2 = radius^2
        let ao = a - head;
        let ba = ab.dot(ao);
        let cc = ao.length_squared() - radius * radius;
        let disc = ba * ba - len2 * cc;
        if disc < 0.0 {
            continue;
        }
        let sqrt_disc = disc.sqrt();
        let t = (-ba + sqrt_disc) / len2;
        if (0.0..=1.0).contains(&t) || seg == path.len() - 2 {
            let tt = t.clamp(0.0, 1.0).max(0.0);
            let tail = a + ab * tt;
            let pos = if total > 1e-12 {
                (cum[seg] + tt * (cum[seg + 1] - cum[seg])) / total
            } else {
                0.0
            };
            return (tail, pos, seg);
        }
    }
    (*path.last().unwrap(), 1.0, path.len().saturating_sub(2))
}

/// Spline IK solver (kernel parity K-RIG7), ported from
/// `splineik_evaluate_bone` / `position_tail_on_spline` /
/// `splineik_evaluate_init` (armature_update.cc at the pin), adapted to
/// this crate's sequential stack evaluation: bones are processed
/// root→tip with poses re-evaluated per bone (the `locrot_offset`
/// accumulation of Blender). Path points are armature-space (the
/// curve-object transform of Blender's `apply_curve_transform` is the
/// caller's responsibility; `no_root` is stored but math-neutral here).
#[allow(clippy::too_many_arguments)]
fn solve_spline_ik(
    skel: &mut RigSkeleton,
    tip_bone: &str,
    chain_len: usize,
    path: &[Vec3],
    path_radii: &[f32],
    even_splits: bool,
    y_mode: SplineYScaleMode,
    xz_mode: SplineXzScaleMode,
    use_original_scale: bool,
    no_curve_radius: bool,
    bulge_exp: f32,
    use_bulge_min: bool,
    bulge_min: f32,
    use_bulge_max: bool,
    bulge_max: f32,
    bulge_smooth: f32,
    inf: f32,
) -> Result<usize, String> {
    if chain_len == 0 || path.len() < 2 {
        return Ok(0);
    }
    if path.iter().any(|p| !p.is_finite()) {
        return Err("[CHECK] splineik: path contains a non-finite point".into());
    }
    // Chain tip→root collection, then root→tip processing order.
    let mut chain_tip_first: Vec<String> = Vec::new();
    let mut cur = Some(tip_bone.to_string());
    while chain_tip_first.len() < chain_len {
        let Some(id) = cur else { break };
        let b = skel
            .bones
            .get(&id)
            .ok_or_else(|| format!("[CHECK] splineik: bone '{id}' does not exist"))?;
        chain_tip_first.push(id.clone());
        cur = b.parent.clone();
    }
    if chain_tip_first.is_empty() {
        return Ok(0);
    }
    let chain: Vec<String> = chain_tip_first.iter().rev().cloned().collect();
    let segcount = chain.len();
    let rest_lengths: Vec<f32> = chain.iter().map(|id| skel.bones[id].length()).collect();
    let totlength: f32 = rest_lengths.iter().sum();

    // Binding fractions per bone (root order).
    let fracs: Vec<f32> = if even_splits || totlength <= 1e-12 {
        vec![1.0 / segcount as f32; segcount]
    } else {
        rest_lengths.iter().map(|l| l / totlength).collect()
    };
    let cum = path_cumlen(path);
    let path_total = *cum.last().unwrap_or(&0.0);
    let curve_scale_global = if y_mode != SplineYScaleMode::FitCurve && path_total > 1e-12 {
        totlength / path_total
    } else {
        1.0
    };

    let mut curve_pos = 0.0f32;
    let mut prev_tail: Option<Vec3> = None;
    let mut prev_seg_idx = 0usize;
    let mut affected = 0usize;

    for idx in 0..segcount {
        let bone_id = &chain[idx];
        let poses = skel.evaluate_world_poses()?;
        let Some(pose) = poses.get(bone_id).copied() else {
            continue;
        };
        let bone_ref = &skel.bones[bone_id];
        let rest_len = bone_ref.length();
        let point_start = curve_pos;
        // Zero-length bones only move to the curve point (Blender early-out).
        if rest_len < 1e-6 {
            let (p, _, _) = path_point_at(path, &cum, point_start);
            if let Some(bone_ref) = skel.bones.get(bone_id).cloned() {
                let (pwh, pwr) = parent_world(skel, &poses, &bone_ref);
                let rest_off = rest_offset_of(skel, &bone_ref);
                if let Some(b) = skel.bones.get_mut(bone_id) {
                    b.local_pos = pwr.inverse() * (p - pwh) - rest_off;
                }
            }
            prev_tail = Some(p);
            affected += 1;
            continue;
        }
        let bone_len_pose = (pose.world_tail - pose.world_head).length();
        let pose_scale = if rest_len > 1e-12 {
            bone_len_pose / rest_len
        } else {
            1.0
        };
        let base_scale = if y_mode == SplineYScaleMode::Original {
            pose_scale
        } else {
            1.0
        };
        let frac_i = fracs[idx];
        let point_end = point_start + frac_i * base_scale * curve_scale_global;

        let (head_target, head_radius) = if point_start <= 0.0 {
            let (p, seg, f) = path_point_at(path, &cum, 0.0);
            (p, path_radius_at(path_radii, seg, f))
        } else {
            (prev_tail.unwrap_or(pose.world_head), prev_radius(path_radii, &cum, point_start))
        };

        let (tail_target, tail_radius) = if y_mode == SplineYScaleMode::FitCurve {
            let (p, seg, f) = path_point_at(path, &cum, point_end);
            curve_pos = point_end;
            (p, path_radius_at(path_radii, seg, f))
        } else {
            let sphere_radius = if y_mode == SplineYScaleMode::Original {
                bone_len_pose
            } else {
                rest_len
            };
            let (tail, new_pos, seg_idx) =
                sphere_tail_on_path(path, &cum, head_target, sphere_radius, prev_seg_idx);
            prev_seg_idx = seg_idx;
            curve_pos = new_pos;
            let (_, seg_r, frac_r) = path_point_at(path, &cum, new_pos);
            (tail, path_radius_at(path_radii, seg_r, frac_r))
        };

        let spline_vec = tail_target - head_target;
        let scale_fac = spline_vec.length() / rest_len;
        let mut tail_blend = 1.0f32;
        let eff_end = curve_pos;
        if eff_end >= 1.0 {
            let span = (eff_end - point_start).max(1e-9);
            tail_blend = ((1.0 - point_start) / span).clamp(0.0, 1.0);
        }

        if spline_vec.length_squared() > 1e-18 {
            // Rotation: shortest arc from current Y to spline direction,
            // angle scaled by influence * tail blend (Blender Step 3).
            let rmat = Mat3::from_quat(pose.world_rot);
            // Bone direction in world space (identity rest frames here, so
            // this is world_rot applied to the rest direction — Blender's
            // bone-frame Y axis).
            let y_axis = (pose.world_rot * bone_ref.rest_dir()).normalize_or_zero();
            let want_dir = spline_vec.normalize();
            let raxis_raw = y_axis.cross(want_dir);
            let (raxis, rangle) = if raxis_raw.length_squared() <= 1e-12 {
                let dot = y_axis.dot(want_dir).clamp(-1.0, 1.0);
                if dot.acos() < std::f32::consts::PI - 0.01 {
                    (Vec3::ZERO, 0.0f32)
                } else {
                    // Opposite vectors: rotate about the second-largest axis
                    // component basis (Blender axis_sort fallback).
                    let mut order = [0usize, 1, 2];
                    let comps = [want_dir.x.abs(), want_dir.y.abs(), want_dir.z.abs()];
                    order.sort_by(|&a, &b| comps[a].total_cmp(&comps[b]));
                    let mut tmp = Vec3::ZERO;
                    match order[1] {
                        0 => tmp.x = 1.0,
                        1 => tmp.y = 1.0,
                        _ => tmp.z = 1.0,
                    }
                    let ax = y_axis.cross(tmp);
                    if ax.length_squared() <= 1e-12 {
                        (Vec3::ZERO, 0.0f32)
                    } else {
                        (ax.normalize(), std::f32::consts::PI)
                    }
                }
            } else {
                let dot = y_axis.dot(want_dir).clamp(-1.0, 1.0);
                (raxis_raw.normalize(), dot.acos())
            };
            let dmat = if rangle == 0.0 {
                Mat3::IDENTITY
            } else {
                Mat3::from_axis_angle(raxis, rangle * inf * tail_blend)
            };
            let mut pose_lin = dmat * rmat;
            // Orthonormalize columns (Blender normalize_m3), then scale.
            let (rot_only, col_scales) = polar_parts_pub(pose_lin);
            let _ = col_scales;
            pose_lin = rot_only;
            let mut sx = 1.0f32;
            let mut sz = 1.0f32;
            let mut sf = scale_fac;
            if xz_mode == SplineXzScaleMode::Original || use_original_scale {
                let orig_lin = mat4_lin_of(pose.skin_mat);
                sx = orig_lin.col(0).length();
                sz = orig_lin.col(2).length();
                if pose_scale > 1e-9 {
                    sf /= pose_scale;
                }
            }
            match xz_mode {
                SplineXzScaleMode::None | SplineXzScaleMode::Original => {}
                SplineXzScaleMode::Inverse => {
                    let s = if sf.abs() > 1e-12 {
                        (1.0 / sf.abs()).clamp(0.0001, 100000.0)
                    } else {
                        1.0
                    };
                    sx *= s;
                    sz *= s;
                }
                SplineXzScaleMode::Volumetric => {
                    if sf.abs() > 1e-12 {
                        let mut bulge = (1.0 / sf.abs()).powf(bulge_exp);
                        if bulge > 1.0 && use_bulge_max {
                            let bmax = bulge_max.max(1.0);
                            let hard = bulge.min(bmax);
                            let range = bmax - 1.0;
                            let soft = if range > 1e-12 {
                                1.0 + range * ((bulge - 1.0) / range).atan()
                                    / std::f32::consts::FRAC_PI_2
                            } else {
                                bulge
                            };
                            bulge =
                                hard + (soft - hard) * bulge_smooth.clamp(0.0, 1.0);
                        }
                        if bulge < 1.0 && use_bulge_min {
                            let bmin = bulge_min.clamp(0.0, 1.0);
                            let hard = bulge.max(bmin);
                            let range = 1.0 - bmin;
                            let soft = if range > 1e-12 {
                                1.0 - range * ((1.0 - bulge) / range).atan()
                                    / std::f32::consts::FRAC_PI_2
                            } else {
                                bulge
                            };
                            bulge =
                                hard + (soft - hard) * bulge_smooth.clamp(0.0, 1.0);
                        }
                        let s = bulge.sqrt();
                        sx *= s;
                        sz *= s;
                    }
                }
            }
            if !no_curve_radius {
                let radius = (head_radius + tail_radius) * 0.5;
                sx *= radius;
                sz *= radius;
            }
            // Length scaling runs along the bone's rest direction in local
            // space (this crate's identity-rest model), XZ compensation on
            // the perpendicular bone-frame axes — Blender scales matrix
            // columns because its bone frame Y is the length axis.
            let dir_local = bone_ref.rest_dir();
            let a2_raw = dir_local.cross(Vec3::Z);
            let a2 = if a2_raw.length_squared() > 1e-12 {
                a2_raw.normalize()
            } else {
                dir_local.cross(Vec3::X).normalize()
            };
            let a3 = dir_local.cross(a2);
            let outer = |a: Vec3, b: Vec3| -> Mat3 {
                Mat3::from_cols(a * b.x, a * b.y, a * b.z)
            };
            let s_local = outer(dir_local, dir_local) * scale_fac
                + outer(a2, a2) * sx
                + outer(a3, a3) * sz;
            let want_lin = pose_lin * s_local;
            set_bone_from_desired(
                skel,
                &poses,
                bone_id,
                head_target,
                want_lin,
                inf,
                inf * tail_blend,
            );
            affected += 1;
        }
        prev_tail = Some(tail_target);
    }
    Ok(affected)
}

fn prev_radius(radii: &[f32], cum: &[f32], curve_pos: f32) -> f32 {
    let _ = cum;
    if radii.is_empty() {
        1.0
    } else {
        radii[(curve_pos * (radii.len() - 1) as f32).round() as usize % radii.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;

    fn two_bone_skeleton() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "c",
            Some("p".into()),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ))
        .unwrap();
        skel
    }

    fn entry(name: &str, kind: RigConstraint) -> RigConstraintEntry {
        RigConstraintEntry::new(name, kind)
    }

    fn eval_one(skel: &mut RigSkeleton, e: RigConstraintEntry) -> BTreeMap<String, BoneWorldPose> {
        evaluate_rig_constraint_entries(skel, &BTreeMap::new(), &[e]).unwrap();
        skel.evaluate_world_poses().unwrap()
    }

    #[test]
    fn copy_location_scale_and_rotation_modes() {
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("p").unwrap().local_pos = Vec3::new(1.0, 2.0, 3.0);
        let poses = eval_one(
            &mut skel,
            entry(
                "copy_loc",
                RigConstraint::CopyLocation {
                    name: "copy_loc".into(),
                    bone: "c".into(),
                    source: "p".into(),
                    use_x: true,
                    use_y: false,
                    use_z: true,
                    invert_x: true,
                    invert_y: false,
                    invert_z: false,
                    offset: Vec3::new(0.5, 9.0, 0.0),
                    influence: 1.0,
                },
            ),
        );
        // World-space copy: masked components come from the source world
        // head (+offset); unmasked Y keeps the owner's world Y (=1).
        let wh = poses["c"].world_head;
        assert!((wh.x - 1.5).abs() < 1e-5, "world x copied+offset: {wh:?}");
        assert!((wh.y - 3.0).abs() < 1e-5, "world y unmasked stays: {wh:?}");
        assert!((wh.z - 3.0).abs() < 1e-5, "world z copied: {wh:?}");

        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("p").unwrap().scale = Vec3::new(2.0, 4.0, 1.0);
        eval_one(
            &mut skel,
            entry(
                "copy_scale",
                RigConstraint::CopyScale {
                    name: "copy_scale".into(),
                    bone: "c".into(),
                    source: "p".into(),
                    use_x: true,
                    use_y: false,
                    use_z: true,
                    power: Vec3::new(2.0, 1.0, 0.5),
                    offset: Vec3::new(0.5, 0.0, 0.0),
                    influence: 1.0,
                },
            ),
        );
        let c = &skel.bones["c"];
        assert!((c.scale.x - 4.5).abs() < 1e-6, "scale x pow2+off: {}", c.scale.x);
        assert_eq!(c.scale.y, 1.0);
        assert!((c.scale.z - 1.0).abs() < 1e-6, "scale z sqrt(1): {}", c.scale.z);

        // CopyRotation Before: dst = src * dst.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("p").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        skel.bones.get_mut("c").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
        eval_one(
            &mut skel,
            entry(
                "copy_rot",
                RigConstraint::CopyRotation {
                    name: "copy_rot".into(),
                    bone: "c".into(),
                    source: "p".into(),
                    mix: CopyMixMode::Before,
                    influence: 1.0,
                },
            ),
        );
        let expect = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2)
            * Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
        assert!((skel.bones["c"].local_rot - expect).length() < 1e-5);
    }

    #[test]
    fn track_family_oracles() {
        // DampedTrack Y toward target at +X.
        let mut skel = two_bone_skeleton();
        skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "damped",
                RigConstraint::DampedTrack {
                    name: "damped".into(),
                    bone: "c".into(),
                    target_bone: "t".into(),
                    track_axis: TrackAxis::PosY,
                    influence: 1.0,
                },
            ),
        );
        let dir = (poses["c"].world_tail - poses["c"].world_head).normalize();
        assert!((dir - Vec3::X).length() < 1e-4, "damped dir {dir:?}");

        // LockedTrack lock X track Y: X axis stays world X.
        let mut skel = two_bone_skeleton();
        skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 1.0, 1.0), Vec3::new(0.0, 2.0, 1.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "locked",
                RigConstraint::LockedTrack {
                    name: "locked".into(),
                    bone: "c".into(),
                    target_bone: "t".into(),
                    track_axis: TrackAxis::PosY,
                    lock_axis: TrackAxis::PosX,
                    influence: 1.0,
                },
            ),
        );
        let wr = poses["c"].world_rot;
        assert!((wr * Vec3::X - Vec3::X).length() < 1e-4, "lock X preserved");
        // Target offset from owner head (0,1,0) is purely +Z, so the
        // projected track direction is exactly +Z.
        assert!((wr * Vec3::Y - Vec3::Z).length() < 1e-4, "locked Y {:?}", wr * Vec3::Y);

        // TrackTo track Y up Z toward +X target.
        let mut skel = two_bone_skeleton();
        skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "trackto",
                RigConstraint::TrackTo {
                    name: "trackto".into(),
                    bone: "c".into(),
                    target_bone: "t".into(),
                    track_axis: TrackAxis::PosY,
                    up_axis: TrackUp::Z,
                    use_target_z_up: false,
                    influence: 1.0,
                },
            ),
        );
        let wr = poses["c"].world_rot;
        assert!((wr * Vec3::Y - Vec3::X).length() < 1e-4, "track Y to target");
        assert!((wr * Vec3::Z - Vec3::Z).length() < 1e-4, "up Z preserved");
    }

    #[test]
    fn limit_floor_stretch_volume_and_path_oracles() {
        // LimitScale clamp.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("c").unwrap().scale = Vec3::new(5.0, 5.0, 5.0);
        eval_one(
            &mut skel,
            entry(
                "limscale",
                RigConstraint::LimitScale {
                    name: "limscale".into(),
                    bone: "c".into(),
                    min_scale: Vec3::ONE,
                    max_scale: Vec3::new(2.0, 2.0, 2.0),
                    influence: 1.0,
                },
            ),
        );
        assert_eq!(skel.bones["c"].scale, Vec3::splat(2.0));

        // LimitDistance Inside: pull head to distance 1 from target head.
        let mut skel = two_bone_skeleton();
        skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, 5.0, 0.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "limdist",
                RigConstraint::LimitDistance {
                    name: "limdist".into(),
                    bone: "c".into(),
                    target_bone: "t".into(),
                    distance: 1.0,
                    mode: LimitDistanceMode::Inside,
                    influence: 1.0,
                },
            ),
        );
        let d = (poses["c"].world_head - poses["t"].world_head).length();
        assert!((d - 1.0).abs() < 1e-4, "inside distance {d}");

        // Floor PosZ: owner z clamped to target z + offset.
        let mut skel = two_bone_skeleton();
        skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 1.0, 2.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "floor",
                RigConstraint::Floor {
                    name: "floor".into(),
                    bone: "c".into(),
                    target_bone: Some("t".into()),
                    axis: MinMaxAxis::PosZ,
                    offset: 0.5,
                    use_rotation: false,
                    influence: 1.0,
                },
            ),
        );
        assert!((poses["c"].world_head.z - 2.5).abs() < 1e-4, "floor z {}", poses["c"].world_head.z);

        // StretchTo along +Y with XZ volume preservation.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("c").unwrap().tail = Vec3::new(0.0, 2.0, 0.0); // rest len 1
        skel.add_bone(RigBone::new("t", None, Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, 5.0, 0.0)))
            .unwrap();
        eval_one(
            &mut skel,
            entry(
                "stretch",
                RigConstraint::StretchTo {
                    name: "stretch".into(),
                    bone: "c".into(),
                    target_bone: "t".into(),
                    rest_length: 1.0,
                    bulge: 1.0,
                    volume_mode: StretchVolumeMode::Xz,
                    influence: 1.0,
                },
            ),
        );
        let s = skel.bones["c"].scale;
        assert!((s.y - 3.0).abs() < 1e-4, "stretch y {s:?}");
        assert!((s.x - (1.0 / 3.0f32).sqrt()).abs() < 1e-4, "volume xz {s:?}");

        // MaintainVolume strict free Y.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("c").unwrap().scale = Vec3::splat(2.0);
        eval_one(
            &mut skel,
            entry(
                "maintainvol",
                RigConstraint::MaintainVolume {
                    name: "maintainvol".into(),
                    bone: "c".into(),
                    volume: 1.0,
                    mode: MaintainVolumeMode::Strict,
                    free_axis: FreeAxis::Y,
                    influence: 1.0,
                },
            ),
        );
        let s = skel.bones["c"].scale;
        assert!((s.x - 2.0f32.sqrt() / 2.0).abs() < 1e-4, "maintain x {s:?}");
        assert_eq!(s.y, 2.0);

        // FollowPath at offset 0.25 of a 4-long path.
        let mut skel = two_bone_skeleton();
        let poses = eval_one(
            &mut skel,
            entry(
                "follow",
                RigConstraint::FollowPath {
                    name: "follow".into(),
                    bone: "c".into(),
                    path: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0)],
                    offset: 0.25,
                    follow_rotation: false,
                    influence: 1.0,
                },
            ),
        );
        assert!((poses["c"].world_head - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn pivot_action_armature_and_childof_inverse() {
        // Pivot about target point: bone rotated 90° about Z pivots its head.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("c").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        skel.add_bone(RigBone::new("t", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0)))
            .unwrap();
        let poses = eval_one(
            &mut skel,
            entry(
                "pivot",
                RigConstraint::Pivot {
                    name: "pivot".into(),
                    bone: "c".into(),
                    target_bone: Some("t".into()),
                    offset: Vec3::ZERO,
                    offset_absolute: false,
                    rot_axis: PivotAxis::None,
                    influence: 1.0,
                },
            ),
        );
        // Head was (0,1,0) (parent unrotated, child head rest), pivot (1,1,0),
        // rotated by owner's 90°: (1,1,0) + Rz90*(-1,0,0) = (1,0,0).
        assert!(
            (poses["c"].world_head - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4,
            "pivot head {:?}",
            poses["c"].world_head
        );

        // Action channel application.
        let mut skel = two_bone_skeleton();
        let mut ch = BTreeMap::new();
        ch.insert("loc.x".to_string(), 2.0);
        ch.insert("scale.y".to_string(), 3.0);
        eval_one(
            &mut skel,
            entry(
                "act",
                RigConstraint::Action {
                    name: "act".into(),
                    bone: "c".into(),
                    channel_values: ch,
                    influence: 1.0,
                },
            ),
        );
        assert_eq!(skel.bones["c"].local_pos.x, 2.0);
        assert_eq!(skel.bones["c"].scale.y, 3.0);

        // Armature blend midpoint of two target poses.
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("p").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        eval_one(
            &mut skel,
            entry(
                "arm",
                RigConstraint::Armature {
                    name: "arm".into(),
                    bone: "c".into(),
                    targets: vec![
                        ("p".to_string(), 1.0),
                        ("c".to_string(), 1.0),
                    ],
                    preserve_volume: false,
                    influence: 1.0,
                },
            ),
        );
        let poses = skel.evaluate_world_poses().unwrap();
        // c world head blends p head (0,0,0) and own previous head (-1,0,0):
        // resulting head x must lie strictly between.
        assert!(poses["c"].world_head.x > -1.01 && poses["c"].world_head.x < -0.4, "armature blend {:?}", poses["c"].world_head);

        // compute_child_of_inverse round-trip: parent_world * offset == rest mat.
        let parent_world = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0))
            * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let (pos, rot) = compute_child_of_inverse(
            parent_world,
            Vec3::new(0.0, 1.0, 0.0),
            Quat::IDENTITY,
        );
        let rebuilt = parent_world
            * Mat4::from_translation(pos)
            * Mat4::from_quat(rot);
        let rest = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
        for c in 0..4 {
            let a = rebuilt.col(c);
            let b = rest.col(c);
            assert!((a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5 && (a.w - b.w).abs() < 1e-5, "col {c}");
        }
    }

    #[test]
    fn entry_stack_disabled_and_influence_scale() {
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("p").unwrap().local_pos = Vec3::new(2.0, 0.0, 0.0);
        let mut e = entry(
            "copy",
            RigConstraint::CopyLocation {
                name: "copy".into(),
                bone: "c".into(),
                source: "p".into(),
                use_x: true,
                use_y: true,
                use_z: true,
                invert_x: false,
                invert_y: false,
                invert_z: false,
                offset: Vec3::ZERO,
                influence: 1.0,
            },
        );
        e.influence = 0.5;
        let poses = eval_one(&mut skel, e.clone());
        // World copy at half entry influence: local Y blends halfway to the
        // desired -1 (world Y 0.5); world X already matches the source head.
        assert!((poses["c"].world_head.x - 2.0).abs() < 1e-5, "{}", poses["c"].world_head.x);
        assert!((poses["c"].world_head.y - 0.5).abs() < 1e-5, "{}", poses["c"].world_head.y);
        e.enabled = false;
        skel.bones.get_mut("c").unwrap().local_pos = Vec3::ZERO;
        eval_one(&mut skel, e);
        assert_eq!(skel.bones["c"].local_pos, Vec3::ZERO);
    }

    fn x_chain() -> RigSkeleton {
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

    fn spline_entry(
        path: Vec<Vec3>,
        even: bool,
        y_mode: SplineYScaleMode,
        xz_mode: SplineXzScaleMode,
    ) -> RigConstraintEntry {
        entry(
            "splineik",
            RigConstraint::SplineIk {
                name: "splineik".into(),
                bone: "b2".into(),
                chain_len: 3,
                path,
                path_radii: Vec::new(),
                even_splits: even,
                y_scale_mode: y_mode,
                xz_scale_mode: xz_mode,
                use_original_scale: false,
                no_root: false,
                no_curve_radius: false,
                bulge: 1.0,
                use_bulge_min: false,
                bulge_min: 0.0,
                use_bulge_max: false,
                bulge_max: 1.0,
                bulge_smooth: 0.0,
                influence: 1.0,
            },
        )
    }

    fn dist_point_to_polyline(p: Vec3, path: &[Vec3]) -> f32 {
        let mut best = f32::INFINITY;
        for w in path.windows(2) {
            let ab = w[1] - w[0];
            let t = if ab.length_squared() > 1e-12 {
                ((p - w[0]).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = best.min((p - w[0].lerp(w[1], t)).length());
        }
        best
    }

    #[test]
    fn splineik_fitcurve_follows_path() {
        let mut skel = x_chain();
        let path = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.5, 0.0),
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        let poses = eval_one(
            &mut skel,
            spline_entry(path.clone(), false, SplineYScaleMode::FitCurve, SplineXzScaleMode::None),
        );
        for id in ["b0", "b1", "b2"] {
            let d = dist_point_to_polyline(poses[id].world_head, &path);
            assert!(d < 0.05, "{id} head off path by {d}: {:?}", poses[id].world_head);
        }
        let d = dist_point_to_polyline(poses["b2"].world_tail, &path);
        assert!(d < 0.05, "tip tail off path by {d}");
        assert!(
            (poses["b2"].world_tail - Vec3::new(3.0, 0.0, 0.0)).length() < 0.05,
            "tip at path end: {:?}",
            poses["b2"].world_tail
        );
        // Middle bone must actually bend (head above the X axis).
        assert!(poses["b1"].world_head.y > 0.3, "b1 head y={}", poses["b1"].world_head.y);
    }

    #[test]
    fn splineik_binding_proportional_vs_even() {
        let build = |even: bool| -> RigSkeleton {
            let mut skel = RigSkeleton::new();
            skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(0.5, 0.0, 0.0)))
                .unwrap();
            skel.add_bone(RigBone::new(
                "b1",
                Some("b0".into()),
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(1.5, 0.0, 0.0),
            ))
            .unwrap();
            skel.add_bone(RigBone::new(
                "b2",
                Some("b1".into()),
                Vec3::new(1.5, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
            ))
            .unwrap();
            let path = vec![Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)];
            eval_one(
                &mut skel,
                spline_entry(path, even, SplineYScaleMode::FitCurve, SplineXzScaleMode::None),
            );
            skel
        };
        // Proportional: joints at cumulative length fractions 0.5/3, 1.5/3.
        let prop = build(false).evaluate_world_poses().unwrap();
        assert!((prop["b1"].world_head.x - 0.5).abs() < 0.05, "prop b1 x={}", prop["b1"].world_head.x);
        assert!((prop["b2"].world_head.x - 1.5).abs() < 0.05, "prop b2 x={}", prop["b2"].world_head.x);
        // Even splits: joints at thirds.
        let even = build(true).evaluate_world_poses().unwrap();
        assert!((even["b1"].world_head.x - 1.0).abs() < 0.05, "even b1 x={}", even["b1"].world_head.x);
        assert!((even["b2"].world_head.x - 2.0).abs() < 0.05, "even b2 x={}", even["b2"].world_head.x);
    }

    #[test]
    fn splineik_original_mode_preserves_bone_lengths() {
        let mut skel = x_chain();
        // Path shorter than the chain (length 2 vs chain 3).
        let path = vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)];
        let poses = eval_one(
            &mut skel,
            spline_entry(path, false, SplineYScaleMode::Original, SplineXzScaleMode::None),
        );
        for id in ["b0", "b1", "b2"] {
            let len = (poses[id].world_tail - poses[id].world_head).length();
            assert!((len - 1.0).abs() < 0.1, "{id} length preserved: {len}");
        }
        // Tip extrapolates past the path end with preserved length.
        assert!(poses["b2"].world_tail.x > 2.3, "tip beyond path end: {:?}", poses["b2"].world_tail);
    }

    #[test]
    fn splineik_inverse_xz_volume_compensation() {
        let mut skel = x_chain();
        // Path twice the chain length: stretch factor 2, inverse XZ = 0.5.
        let path = vec![Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)];
        eval_one(
            &mut skel,
            spline_entry(path, false, SplineYScaleMode::FitCurve, SplineXzScaleMode::Inverse),
        );
        let s = skel.bones["b0"].scale;
        // Chain runs along +X here: length stretch lands on scale.x,
        // inverse-XZ compensation on the perpendicular y/z components.
        assert!((s.x - 2.0).abs() < 0.2, "fit-curve X stretch: {s:?}");
        assert!((s.y - 0.5).abs() < 0.15, "inverse XZ y scale: {s:?}");
        assert!((s.z - 0.5).abs() < 0.15, "inverse XZ z scale: {s:?}");
    }
}
