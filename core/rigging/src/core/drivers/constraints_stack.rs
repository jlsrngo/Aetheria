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
    let desired_pos = pwr.inverse() * (want_head - pwh) - rest_off;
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
    let (pwh, pwr) = parent_world(skel, poses, &bone_ref);
    let rest_off = rest_offset_of(skel, &bone_ref);
    let desired_pos = pwr.inverse() * (want_head - pwh) - rest_off;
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
        | RigConstraint::Armature { influence, .. } => *influence,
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
}
