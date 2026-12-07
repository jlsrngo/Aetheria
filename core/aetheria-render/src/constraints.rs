//! Blender-class generic rigging constraint stack (`constraints.rs`, Fase 7).
//!
//! Evaluates ordered bone constraints (`CopyLocation`, `CopyRotation`, `LimitLocation`,
//! `LimitRotation`, `TrackTo`, `Floor`, `FollowPath`) with influence blending, cycle
//! guards, and finite `[PERIKSA]` validation, reusing `motion_path::sample_arc_length_path`.

use crate::motion_path::sample_arc_length_path;
use crate::skeleton::BoneId;
use glam::{EulerRot, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn default_one_vec3() -> Vec3 {
    Vec3::ONE
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigBonePose {
    pub position: Vec3,
    pub rotation: Quat,
    #[serde(default = "default_one_vec3")]
    pub scale: Vec3,
    #[serde(default)]
    pub shear_xy: f32,
}

impl Default for RigBonePose {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            shear_xy: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CopyRotationMix {
    #[default]
    Replace,
    Add,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackAxis {
    PosX,
    PosY,
    PosZ,
    NegX,
    NegY,
    NegZ,
}

impl TrackAxis {
    fn unit_vec(self) -> Vec3 {
        match self {
            Self::PosX => Vec3::X,
            Self::PosY => Vec3::Y,
            Self::PosZ => Vec3::Z,
            Self::NegX => Vec3::NEG_X,
            Self::NegY => Vec3::NEG_Y,
            Self::NegZ => Vec3::NEG_Z,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RigConstraintKind {
    CopyLocation {
        #[serde(default)]
        source_bone: Option<BoneId>,
        #[serde(default)]
        source_pos: Option<[f32; 3]>,
        #[serde(default = "all_true")]
        axes: [bool; 3],
        #[serde(default)]
        offset: [f32; 3],
    },
    CopyRotation {
        #[serde(default)]
        source_bone: Option<BoneId>,
        #[serde(default)]
        source_rot_xyzw: Option<[f32; 4]>,
        #[serde(default)]
        mix_mode: CopyRotationMix,
    },
    LimitLocation {
        min: [Option<f32>; 3],
        max: [Option<f32>; 3],
    },
    LimitRotation {
        min_deg: [Option<f32>; 3],
        max_deg: [Option<f32>; 3],
    },
    TrackTo {
        #[serde(default)]
        target_bone: Option<BoneId>,
        #[serde(default)]
        target_pos: Option<[f32; 3]>,
        track_axis: TrackAxis,
        up_axis: TrackAxis,
    },
    Floor {
        floor_y: f32,
        #[serde(default)]
        offset: f32,
    },
    FollowPath {
        points: Vec<[f32; 3]>,
        progress: f32,
        #[serde(default = "default_true")]
        follow_curve_tangent: bool,
    },
    /// Multi-bone Spine-style Path Constraint placing a chain of bones at arc-length `spacing` offsets.
    PathChain {
        chain_bones: Vec<BoneId>,
        points: Vec<[f32; 3]>,
        progress: f32,
        spacing: f32,
        #[serde(default)]
        loop_path: bool,
        #[serde(default = "default_true")]
        follow_curve_tangent: bool,
    },
    /// Multi-channel transform constraint mixing translation, rotation, scale, and XY shear from `source_bone`.
    Transform {
        source_bone: BoneId,
        #[serde(default)]
        mix_rotate: f32,
        #[serde(default)]
        mix_translate: f32,
        #[serde(default)]
        mix_scale: f32,
        #[serde(default)]
        mix_shear: f32,
        #[serde(default)]
        offset_pos: [f32; 3],
        #[serde(default)]
        offset_rot_deg: [f32; 3],
        #[serde(default)]
        offset_scale: [f32; 3],
        #[serde(default)]
        offset_shear_xy: f32,
    },
    /// Normalized 0..1 slider driver optionally driven by `source_bone`'s position axis into target transforms.
    Slider {
        value: f32,
        #[serde(default)]
        source_bone: Option<BoneId>,
        #[serde(default = "default_true")]
        source_axis_x: bool,
        #[serde(default)]
        min_input: f32,
        #[serde(default = "default_influence")]
        max_input: f32,
        #[serde(default)]
        offset_pos: [f32; 3],
        #[serde(default)]
        offset_rot_deg: [f32; 3],
        #[serde(default)]
        offset_scale: [f32; 3],
    },
}

fn all_true() -> [bool; 3] {
    [true, true, true]
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigConstraintSpec {
    pub id: String,
    pub target_bone: BoneId,
    #[serde(default = "default_influence")]
    pub influence: f32,
    pub kind: RigConstraintKind,
}

fn default_influence() -> f32 {
    1.0
}

fn check_vec3(v: [f32; 3], label: &str) -> Result<(), String> {
    if !v.iter().all(|x| x.is_finite()) {
        return Err(format!("[PERIKSA] non-finite vec3 in constraint {}", label));
    }
    Ok(())
}

/// Validates a rigging constraint stack (`influence`, finite vectors, min <= max, cycle check).
pub fn validate_rig_constraint_stack(stack: &[RigConstraintSpec]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let mut edges: BTreeMap<BoneId, Vec<BoneId>> = BTreeMap::new();

    for c in stack {
        if c.id.trim().is_empty() || !ids.insert(c.id.trim().to_string()) {
            return Err(format!(
                "[PERIKSA] empty or duplicate constraint id '{}'",
                c.id
            ));
        }
        if !c.influence.is_finite() || !(0.0..=1.0).contains(&c.influence) {
            return Err(format!(
                "[PERIKSA] constraint '{}' influence ({}) must be in [0, 1]",
                c.id, c.influence
            ));
        }

        let mut dep_bone: Option<BoneId> = None;
        match &c.kind {
            RigConstraintKind::CopyLocation {
                source_bone,
                source_pos,
                offset,
                ..
            } => {
                if source_bone.is_none() && source_pos.is_none() {
                    return Err(format!(
                        "[PERIKSA] CopyLocation '{}' needs source_bone or source_pos",
                        c.id
                    ));
                }
                if let Some(p) = source_pos {
                    check_vec3(*p, &format!("{}.source_pos", c.id))?;
                }
                check_vec3(*offset, &format!("{}.offset", c.id))?;
                dep_bone = *source_bone;
            }
            RigConstraintKind::CopyRotation {
                source_bone,
                source_rot_xyzw,
                ..
            } => {
                if source_bone.is_none() && source_rot_xyzw.is_none() {
                    return Err(format!(
                        "[PERIKSA] CopyRotation '{}' needs source_bone or source_rot",
                        c.id
                    ));
                }
                if let Some(q) = source_rot_xyzw {
                    if !q.iter().all(|x| x.is_finite())
                        || q.iter().map(|x| x * x).sum::<f32>() < 1e-8
                    {
                        return Err(format!(
                            "[PERIKSA] CopyRotation '{}' invalid quaternion",
                            c.id
                        ));
                    }
                }
                dep_bone = *source_bone;
            }
            RigConstraintKind::LimitLocation { min, max } => {
                for a in 0..3 {
                    if let (Some(lo), Some(hi)) = (min[a], max[a]) {
                        if !lo.is_finite() || !hi.is_finite() || lo > hi {
                            return Err(format!(
                                "[PERIKSA] LimitLocation '{}' min > max on axis {}",
                                c.id, a
                            ));
                        }
                    }
                }
            }
            RigConstraintKind::LimitRotation { min_deg, max_deg } => {
                for a in 0..3 {
                    if let (Some(lo), Some(hi)) = (min_deg[a], max_deg[a]) {
                        if !lo.is_finite() || !hi.is_finite() || lo > hi {
                            return Err(format!(
                                "[PERIKSA] LimitRotation '{}' min > max on axis {}",
                                c.id, a
                            ));
                        }
                    }
                }
            }
            RigConstraintKind::TrackTo {
                target_bone,
                target_pos,
                track_axis,
                up_axis,
            } => {
                if target_bone.is_none() && target_pos.is_none() {
                    return Err(format!(
                        "[PERIKSA] TrackTo '{}' needs target_bone or target_pos",
                        c.id
                    ));
                }
                if let Some(p) = target_pos {
                    check_vec3(*p, &format!("{}.target_pos", c.id))?;
                }
                if track_axis
                    .unit_vec()
                    .cross(up_axis.unit_vec())
                    .length_squared()
                    < 1e-6
                {
                    return Err(format!(
                        "[PERIKSA] TrackTo '{}' track_axis and up_axis must not be collinear",
                        c.id
                    ));
                }
                dep_bone = *target_bone;
            }
            RigConstraintKind::Floor { floor_y, offset } => {
                if !floor_y.is_finite() || !offset.is_finite() {
                    return Err(format!("[PERIKSA] Floor '{}' non-finite parameters", c.id));
                }
            }
            RigConstraintKind::FollowPath {
                points, progress, ..
            } => {
                if points.len() < 2 {
                    return Err(format!(
                        "[PERIKSA] FollowPath '{}' needs at least 2 points",
                        c.id
                    ));
                }
                if !progress.is_finite() {
                    return Err(format!(
                        "[PERIKSA] FollowPath '{}' non-finite progress",
                        c.id
                    ));
                }
                for (i, p) in points.iter().enumerate() {
                    check_vec3(*p, &format!("{}.points[{}]", c.id, i))?;
                }
            }
            RigConstraintKind::PathChain {
                chain_bones,
                points,
                progress,
                spacing,
                ..
            } => {
                if chain_bones.is_empty() {
                    return Err(format!(
                        "[PERIKSA] PathChain '{}' needs at least 1 bone",
                        c.id
                    ));
                }
                if points.len() < 2 {
                    return Err(format!(
                        "[PERIKSA] PathChain '{}' needs at least 2 points",
                        c.id
                    ));
                }
                if !progress.is_finite() || !spacing.is_finite() {
                    return Err(format!(
                        "[PERIKSA] PathChain '{}' non-finite progress/spacing",
                        c.id
                    ));
                }
                for (i, p) in points.iter().enumerate() {
                    check_vec3(*p, &format!("{}.points[{}]", c.id, i))?;
                }
            }
            RigConstraintKind::Transform {
                source_bone,
                mix_rotate,
                mix_translate,
                mix_scale,
                mix_shear,
                offset_pos,
                offset_rot_deg,
                offset_scale,
                offset_shear_xy,
            } => {
                for &(name, val) in &[
                    ("mix_rotate", *mix_rotate),
                    ("mix_translate", *mix_translate),
                    ("mix_scale", *mix_scale),
                    ("mix_shear", *mix_shear),
                    ("offset_shear_xy", *offset_shear_xy),
                ] {
                    if !val.is_finite() {
                        return Err(format!(
                            "[PERIKSA] Transform '{}' non-finite {}",
                            c.id, name
                        ));
                    }
                }
                check_vec3(*offset_pos, &format!("{}.offset_pos", c.id))?;
                check_vec3(*offset_rot_deg, &format!("{}.offset_rot_deg", c.id))?;
                check_vec3(*offset_scale, &format!("{}.offset_scale", c.id))?;
                dep_bone = Some(*source_bone);
            }
            RigConstraintKind::Slider {
                value,
                source_bone,
                min_input,
                max_input,
                offset_pos,
                offset_rot_deg,
                offset_scale,
                ..
            } => {
                if !value.is_finite() || !min_input.is_finite() || !max_input.is_finite() {
                    return Err(format!(
                        "[PERIKSA] Slider '{}' non-finite range/value",
                        c.id
                    ));
                }
                if max_input <= min_input {
                    return Err(format!(
                        "[PERIKSA] Slider '{}' max_input ({}) must exceed min_input ({})",
                        c.id, max_input, min_input
                    ));
                }
                check_vec3(*offset_pos, &format!("{}.offset_pos", c.id))?;
                check_vec3(*offset_rot_deg, &format!("{}.offset_rot_deg", c.id))?;
                check_vec3(*offset_scale, &format!("{}.offset_scale", c.id))?;
                dep_bone = *source_bone;
            }
        }

        if let Some(src) = dep_bone {
            if src == c.target_bone {
                return Err(format!(
                    "[PERIKSA] constraint '{}' self-dependency on {:?}",
                    c.id, src
                ));
            }
            edges.entry(c.target_bone).or_default().push(src);
        }
    }

    // DFS cycle detection across bone dependency graph
    let mut state: BTreeMap<BoneId, u8> = BTreeMap::new();
    fn has_cycle(
        node: BoneId,
        edges: &BTreeMap<BoneId, Vec<BoneId>>,
        state: &mut BTreeMap<BoneId, u8>,
    ) -> bool {
        match state.get(&node).copied() {
            Some(1) => return true,
            Some(2) => return false,
            _ => {}
        }
        state.insert(node, 1);
        if let Some(nexts) = edges.get(&node) {
            for &n in nexts {
                if has_cycle(n, edges, state) {
                    return true;
                }
            }
        }
        state.insert(node, 2);
        false
    }
    for &b in edges.keys() {
        if has_cycle(b, &edges, &mut state) {
            return Err(format!(
                "[PERIKSA] cyclic bone constraint dependency detected involving {:?}",
                b
            ));
        }
    }

    Ok(())
}

fn build_basis_for_axes(
    track_axis: TrackAxis,
    track_dir: Vec3,
    up_axis: TrackAxis,
    up_hint: Vec3,
) -> Quat {
    let dir = track_dir.normalize_or_zero();
    if dir.length_squared() < 1e-6 {
        return Quat::IDENTITY;
    }
    let mut ortho_up = up_hint - dir * up_hint.dot(dir);
    if ortho_up.length_squared() < 1e-6 {
        let fb = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        ortho_up = (fb - dir * fb.dot(dir)).normalize();
    } else {
        ortho_up = ortho_up.normalize();
    }

    let local_t = track_axis.unit_vec();
    let local_u = up_axis.unit_vec();
    let local_s = local_t.cross(local_u).normalize();
    let world_s = dir.cross(ortho_up).normalize();

    // Matrix mapping local basis `(local_t, local_u, local_s)` -> `(dir, ortho_up, world_s)`:
    // R = [dir, ortho_up, world_s] * [local_t, local_u, local_s]^T
    let world_m = Mat3::from_cols(dir, ortho_up, world_s);
    let local_m = Mat3::from_cols(local_t, local_u, local_s);
    Quat::from_mat3(&(world_m * local_m.transpose())).normalize()
}

fn apply_path_sample(
    cur: RigBonePose,
    points: &[[f32; 3]],
    progress_01: f32,
    follow_curve_tangent: bool,
    w: f32,
) -> RigBonePose {
    let mut next = cur;
    let start = Vec3::from_array(points[0]);
    let end = Vec3::from_array(points[points.len() - 1]);
    let wps = &points[1..points.len() - 1];
    let sample = sample_arc_length_path(start, wps, end, progress_01);
    next.position = cur.position.lerp(sample.pos, w);
    if follow_curve_tangent {
        let mut qb =
            build_basis_for_axes(TrackAxis::PosZ, sample.tangent, TrackAxis::PosY, Vec3::Y);
        if cur.rotation.dot(qb) < 0.0 {
            qb = -qb;
        }
        next.rotation = cur.rotation.slerp(qb, w);
    }
    next
}

/// Evaluates the validated constraint stack deterministically onto mutable bone poses.
pub fn apply_rig_constraints(
    poses: &mut BTreeMap<BoneId, RigBonePose>,
    stack: &[RigConstraintSpec],
    path_progress_override: Option<f32>,
) -> Result<(), String> {
    validate_rig_constraint_stack(stack)?;

    for c in stack {
        let w = c.influence.clamp(0.0, 1.0);
        if w <= 1e-6 {
            continue;
        }
        let Some(cur) = poses.get(&c.target_bone).copied() else {
            return Err(format!(
                "[PERIKSA] target bone {:?} missing from rig pose map for constraint '{}'",
                c.target_bone, c.id
            ));
        };
        let mut next = cur;

        match &c.kind {
            RigConstraintKind::CopyLocation {
                source_bone,
                source_pos,
                axes,
                offset,
            } => {
                let src = if let Some(sb) = source_bone {
                    poses
                        .get(sb)
                        .ok_or_else(|| format!("[PERIKSA] source bone {:?} missing", sb))?
                        .position
                } else {
                    Vec3::from_array(source_pos.unwrap_or([0.0, 0.0, 0.0]))
                };
                let off = Vec3::from_array(*offset);
                let mut target = cur.position;
                if axes[0] {
                    target.x = src.x + off.x;
                }
                if axes[1] {
                    target.y = src.y + off.y;
                }
                if axes[2] {
                    target.z = src.z + off.z;
                }
                next.position = cur.position.lerp(target, w);
            }
            RigConstraintKind::CopyRotation {
                source_bone,
                source_rot_xyzw,
                mix_mode,
            } => {
                let src_q = if let Some(sb) = source_bone {
                    poses
                        .get(sb)
                        .ok_or_else(|| format!("[PERIKSA] source bone {:?} missing", sb))?
                        .rotation
                } else {
                    let arr = source_rot_xyzw.unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    Quat::from_xyzw(arr[0], arr[1], arr[2], arr[3]).normalize()
                };
                let combined = match mix_mode {
                    CopyRotationMix::Replace => src_q,
                    CopyRotationMix::Add => (cur.rotation * src_q).normalize(),
                };
                let mut qb = combined;
                if cur.rotation.dot(qb) < 0.0 {
                    qb = -qb;
                }
                next.rotation = cur.rotation.slerp(qb, w);
            }
            RigConstraintKind::LimitLocation { min, max } => {
                let mut target = cur.position;
                if let Some(lo) = min[0] {
                    target.x = target.x.max(lo);
                }
                if let Some(hi) = max[0] {
                    target.x = target.x.min(hi);
                }
                if let Some(lo) = min[1] {
                    target.y = target.y.max(lo);
                }
                if let Some(hi) = max[1] {
                    target.y = target.y.min(hi);
                }
                if let Some(lo) = min[2] {
                    target.z = target.z.max(lo);
                }
                if let Some(hi) = max[2] {
                    target.z = target.z.min(hi);
                }
                next.position = cur.position.lerp(target, w);
            }
            RigConstraintKind::LimitRotation { min_deg, max_deg } => {
                let (mut ex, mut ey, mut ez) = cur.rotation.to_euler(EulerRot::XYZ);
                if let Some(lo) = min_deg[0] {
                    ex = ex.max(lo.to_radians());
                }
                if let Some(hi) = max_deg[0] {
                    ex = ex.min(hi.to_radians());
                }
                if let Some(lo) = min_deg[1] {
                    ey = ey.max(lo.to_radians());
                }
                if let Some(hi) = max_deg[1] {
                    ey = ey.min(hi.to_radians());
                }
                if let Some(lo) = min_deg[2] {
                    ez = ez.max(lo.to_radians());
                }
                if let Some(hi) = max_deg[2] {
                    ez = ez.min(hi.to_radians());
                }
                let mut clamped = Quat::from_euler(EulerRot::XYZ, ex, ey, ez).normalize();
                if cur.rotation.dot(clamped) < 0.0 {
                    clamped = -clamped;
                }
                next.rotation = cur.rotation.slerp(clamped, w);
            }
            RigConstraintKind::TrackTo {
                target_bone,
                target_pos,
                track_axis,
                up_axis,
            } => {
                let tgt = if let Some(tb) = target_bone {
                    poses
                        .get(tb)
                        .ok_or_else(|| format!("[PERIKSA] target bone {:?} missing", tb))?
                        .position
                } else {
                    Vec3::from_array(target_pos.unwrap_or([0.0, 0.0, 1.0]))
                };
                let dir = tgt - cur.position;
                let mut aimed = build_basis_for_axes(*track_axis, dir, *up_axis, Vec3::Y);
                if cur.rotation.dot(aimed) < 0.0 {
                    aimed = -aimed;
                }
                next.rotation = cur.rotation.slerp(aimed, w);
            }
            RigConstraintKind::Floor { floor_y, offset } => {
                let target_y = cur.position.y.max(floor_y + offset);
                next.position.y = cur.position.y + (target_y - cur.position.y) * w;
            }
            RigConstraintKind::FollowPath {
                points,
                progress,
                follow_curve_tangent,
            } => {
                let p = path_progress_override.unwrap_or(*progress).clamp(0.0, 1.0);
                next = apply_path_sample(cur, points, p, *follow_curve_tangent, w);
            }
            RigConstraintKind::PathChain {
                chain_bones,
                points,
                progress,
                spacing,
                loop_path,
                follow_curve_tangent,
            } => {
                let base_p = path_progress_override.unwrap_or(*progress);
                for (idx, &bone) in chain_bones.iter().enumerate() {
                    let Some(bone_cur) = poses.get(&bone).copied() else {
                        return Err(format!(
                            "[PERIKSA] chain bone {:?} missing from rig pose map for constraint '{}'",
                            bone, c.id
                        ));
                    };
                    let raw_p = base_p + (idx as f32) * *spacing;
                    let p = if *loop_path {
                        raw_p.rem_euclid(1.0)
                    } else {
                        raw_p.clamp(0.0, 1.0)
                    };
                    let sampled = apply_path_sample(bone_cur, points, p, *follow_curve_tangent, w);
                    poses.insert(bone, sampled);
                }
                // Chain bones are updated directly; preserve target_bone unchanged unless it appeared in chain_bones.
                continue;
            }
            RigConstraintKind::Transform {
                source_bone,
                mix_rotate,
                mix_translate,
                mix_scale,
                mix_shear,
                offset_pos,
                offset_rot_deg,
                offset_scale,
                offset_shear_xy,
            } => {
                let src = poses
                    .get(source_bone)
                    .copied()
                    .ok_or_else(|| format!("[PERIKSA] source bone {:?} missing", source_bone))?;
                let mt = (*mix_translate * w).clamp(-2.0, 2.0);
                let mr = (*mix_rotate * w).clamp(0.0, 1.0);
                let ms = (*mix_scale * w).clamp(-2.0, 2.0);
                let msh = (*mix_shear * w).clamp(-2.0, 2.0);

                next.position = cur.position
                    + (src.position + Vec3::from_array(*offset_pos) - cur.position) * mt;
                let off_q = Quat::from_euler(
                    EulerRot::XYZ,
                    offset_rot_deg[0].to_radians(),
                    offset_rot_deg[1].to_radians(),
                    offset_rot_deg[2].to_radians(),
                );
                let mut tgt_q = (src.rotation * off_q).normalize();
                if cur.rotation.dot(tgt_q) < 0.0 {
                    tgt_q = -tgt_q;
                }
                next.rotation = cur.rotation.slerp(tgt_q, mr);
                next.scale =
                    cur.scale + (src.scale + Vec3::from_array(*offset_scale) - cur.scale) * ms;
                next.shear_xy =
                    cur.shear_xy + (src.shear_xy + *offset_shear_xy - cur.shear_xy) * msh;
            }
            RigConstraintKind::Slider {
                value,
                source_bone,
                source_axis_x,
                min_input,
                max_input,
                offset_pos,
                offset_rot_deg,
                offset_scale,
            } => {
                let raw_t = if let Some(sb) = source_bone {
                    let src = poses
                        .get(sb)
                        .copied()
                        .ok_or_else(|| format!("[PERIKSA] source bone {:?} missing", sb))?;
                    let coord = if *source_axis_x {
                        src.position.x
                    } else {
                        src.position.y
                    };
                    ((coord - *min_input) / (*max_input - *min_input).max(1e-5)).clamp(0.0, 1.0)
                } else {
                    value.clamp(0.0, 1.0)
                };
                let t = raw_t * w;
                next.position = cur.position + Vec3::from_array(*offset_pos) * t;
                let delta_q = Quat::from_euler(
                    EulerRot::XYZ,
                    (offset_rot_deg[0] * t).to_radians(),
                    (offset_rot_deg[1] * t).to_radians(),
                    (offset_rot_deg[2] * t).to_radians(),
                );
                next.rotation = (cur.rotation * delta_q).normalize();
                next.scale = cur.scale + Vec3::from_array(*offset_scale) * t;
            }
        }

        poses.insert(c.target_bone, next);
    }

    Ok(())
}

/// Blends two reusable `SkeletonPose` snapshots smoothly via a normalized `slider_t in [0, 1]`.
pub fn evaluate_slider_pose_mix(
    base: &crate::skeleton::SkeletonPose,
    target: &crate::skeleton::SkeletonPose,
    slider_t: f32,
) -> crate::skeleton::SkeletonPose {
    base.blend_full(target, slider_t.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_poses() -> BTreeMap<BoneId, RigBonePose> {
        let mut m = BTreeMap::new();
        m.insert(
            BoneId::Root,
            RigBonePose {
                position: Vec3::new(0.0, 1.0, 0.0),
                rotation: Quat::IDENTITY,
                ..Default::default()
            },
        );
        m.insert(
            BoneId::Head,
            RigBonePose {
                position: Vec3::new(0.0, 1.6, 0.0),
                rotation: Quat::IDENTITY,
                ..Default::default()
            },
        );
        m.insert(
            BoneId::HandL,
            RigBonePose {
                position: Vec3::new(0.3, 1.2, 0.0),
                rotation: Quat::IDENTITY,
                ..Default::default()
            },
        );
        m.insert(
            BoneId::FootL,
            RigBonePose {
                position: Vec3::new(0.1, -0.2, 0.0),
                rotation: Quat::IDENTITY,
                ..Default::default()
            },
        );
        m
    }

    #[test]
    fn copy_location_rotation_limits_and_floor_enforce_bounds() {
        let mut poses = base_poses();
        let stack = vec![
            RigConstraintSpec {
                id: "copy_loc".into(),
                target_bone: BoneId::HandL,
                influence: 1.0,
                kind: RigConstraintKind::CopyLocation {
                    source_bone: Some(BoneId::Head),
                    source_pos: None,
                    axes: [true, true, false],
                    offset: [0.5, 0.0, 0.0],
                },
            },
            RigConstraintSpec {
                id: "limit_loc".into(),
                target_bone: BoneId::HandL,
                influence: 1.0,
                kind: RigConstraintKind::LimitLocation {
                    min: [Some(-0.2), None, None],
                    max: [Some(0.25), None, None],
                },
            },
            RigConstraintSpec {
                id: "floor_foot".into(),
                target_bone: BoneId::FootL,
                influence: 1.0,
                kind: RigConstraintKind::Floor {
                    floor_y: 0.0,
                    offset: 0.05,
                },
            },
        ];

        apply_rig_constraints(&mut poses, &stack, None).expect("constraints");
        assert!((poses[&BoneId::HandL].position.x - 0.25).abs() < 1e-5);
        assert!((poses[&BoneId::HandL].position.y - 1.6).abs() < 1e-5);
        assert!((poses[&BoneId::FootL].position.y - 0.05).abs() < 1e-5);
    }

    #[test]
    fn track_to_and_follow_path_compute_exact_orientation_and_position() {
        let mut poses = base_poses();
        let stack = vec![
            RigConstraintSpec {
                id: "look_right".into(),
                target_bone: BoneId::Head,
                influence: 1.0,
                kind: RigConstraintKind::TrackTo {
                    target_bone: None,
                    target_pos: Some([2.0, 1.6, 0.0]),
                    track_axis: TrackAxis::PosZ,
                    up_axis: TrackAxis::PosY,
                },
            },
            RigConstraintSpec {
                id: "walk_path".into(),
                target_bone: BoneId::Root,
                influence: 1.0,
                kind: RigConstraintKind::FollowPath {
                    points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
                    progress: 0.5,
                    follow_curve_tangent: true,
                },
            },
        ];

        apply_rig_constraints(&mut poses, &stack, None).expect("track_to & follow_path");
        let head_fwd = poses[&BoneId::Head].rotation * Vec3::Z;
        assert!(
            head_fwd.x > 0.99,
            "head +Z should face +X, got {:?}",
            head_fwd
        );
        assert!((poses[&BoneId::Root].position.x - 2.0).abs() < 1e-3);
        let root_fwd = poses[&BoneId::Root].rotation * Vec3::Z;
        assert!(
            root_fwd.x > 0.99,
            "root should align along path tangent +X, got {:?}",
            root_fwd
        );
    }

    #[test]
    fn cyclic_dependency_rejected_with_periksa() {
        let stack = vec![
            RigConstraintSpec {
                id: "a_follows_b".into(),
                target_bone: BoneId::HandL,
                influence: 1.0,
                kind: RigConstraintKind::CopyLocation {
                    source_bone: Some(BoneId::Head),
                    source_pos: None,
                    axes: [true, true, true],
                    offset: [0.0, 0.0, 0.0],
                },
            },
            RigConstraintSpec {
                id: "b_follows_a".into(),
                target_bone: BoneId::Head,
                influence: 1.0,
                kind: RigConstraintKind::CopyLocation {
                    source_bone: Some(BoneId::HandL),
                    source_pos: None,
                    axes: [true, true, true],
                    offset: [0.0, 0.0, 0.0],
                },
            },
        ];

        let err = validate_rig_constraint_stack(&stack).expect_err("cycle must fail");
        assert!(err.contains("[PERIKSA]"), "err={err}");
    }

    #[test]
    fn transform_and_slider_constraints_mix_scale_shear_and_poses_accurately() {
        let mut poses = base_poses();
        poses.get_mut(&BoneId::Root).unwrap().scale = Vec3::new(1.5, 2.0, 1.0);
        poses.get_mut(&BoneId::Root).unwrap().shear_xy = 0.4;
        let stack = vec![
            RigConstraintSpec {
                id: "xf_hand".into(),
                target_bone: BoneId::HandL,
                influence: 1.0,
                kind: RigConstraintKind::Transform {
                    source_bone: BoneId::Root,
                    mix_rotate: 1.0,
                    mix_translate: 0.5,
                    mix_scale: 0.5,
                    mix_shear: 0.5,
                    offset_pos: [0.0, 0.0, 0.0],
                    offset_rot_deg: [0.0, 0.0, 40.0],
                    offset_scale: [0.0, 0.0, 0.0],
                    offset_shear_xy: 0.2,
                },
            },
            RigConstraintSpec {
                id: "slider_foot".into(),
                target_bone: BoneId::FootL,
                influence: 1.0,
                kind: RigConstraintKind::Slider {
                    value: 0.5,
                    source_bone: None,
                    source_axis_x: true,
                    min_input: 0.0,
                    max_input: 1.0,
                    offset_pos: [0.4, 0.0, 0.0],
                    offset_rot_deg: [0.0, 0.0, 90.0],
                    offset_scale: [0.5, 0.0, 0.0],
                },
            },
        ];

        apply_rig_constraints(&mut poses, &stack, None).expect("transform & slider");
        let hand = poses[&BoneId::HandL];
        assert!((hand.position.x - 0.15).abs() < 1e-4);
        assert!((hand.scale.x - 1.25).abs() < 1e-4);
        assert!((hand.scale.y - 1.50).abs() < 1e-4);
        assert!((hand.shear_xy - 0.30).abs() < 1e-4);

        let foot = poses[&BoneId::FootL];
        assert!((foot.position.x - 0.30).abs() < 1e-4);
        assert!((foot.scale.x - 1.25).abs() < 1e-4);

        // Pose-to-pose slider helper
        let mut target = crate::skeleton::SkeletonPose::default();
        target.set_euler(BoneId::Head, 0.0, 1.0, 0.0);
        let mid = evaluate_slider_pose_mix(&crate::skeleton::SkeletonPose::default(), &target, 0.5);
        assert!(mid.local_rot[BoneId::Head.idx()].to_euler(EulerRot::YXZ).0 > 0.45);
    }

    #[test]
    fn path_chain_places_multiple_bones_by_arc_length_spacing_and_wraps_on_loop() {
        let mut poses = base_poses();
        // 1. Straight collinear path verifies exact arc-length wrapping (`0.75 -> 3.0`, `0.0 -> 0.0`, `0.25 -> 1.0`)
        let stack = vec![RigConstraintSpec {
            id: "ribbon_chain".into(),
            target_bone: BoneId::Root,
            influence: 1.0,
            kind: RigConstraintKind::PathChain {
                chain_bones: vec![BoneId::HandL, BoneId::FootL, BoneId::Head],
                points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
                progress: 0.25,
                spacing: 0.25,
                loop_path: true,
                follow_curve_tangent: true,
            },
        }];

        apply_rig_constraints(&mut poses, &stack, Some(0.75)).expect("path chain");
        assert!((poses[&BoneId::HandL].position.x - 3.0).abs() < 1e-3);
        assert!((poses[&BoneId::FootL].position.x - 0.0).abs() < 1e-3);
        assert!((poses[&BoneId::Head].position.x - 1.0).abs() < 1e-3);

        // 2. Curved Catmull-Rom L-path verifies smooth tangent alignment toward +Z near path end
        let curved = vec![RigConstraintSpec {
            id: "curved_chain".into(),
            target_bone: BoneId::Root,
            influence: 1.0,
            kind: RigConstraintKind::PathChain {
                chain_bones: vec![BoneId::HandL, BoneId::Head],
                points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0]],
                progress: 0.90,
                spacing: 0.05,
                loop_path: false,
                follow_curve_tangent: true,
            },
        }];
        apply_rig_constraints(&mut poses, &curved, None).expect("curved chain");
        let fwd = poses[&BoneId::HandL].rotation * Vec3::Z;
        assert!(poses[&BoneId::HandL].position.z > 0.8);
        assert!(
            fwd.z > 0.7,
            "curved tangent should bend toward +Z: {:?}",
            fwd
        );
    }
}
