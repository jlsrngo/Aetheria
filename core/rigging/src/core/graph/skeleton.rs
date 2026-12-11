//! Arbitrary Skeleton DAG, Bone Chains, Mirroring, Rest/Pose Matrices & Joint Limits (`skeleton.rs`).
//!
//! Supports ANY rig topology (humanoid, quadruped, dragon, spider, vehicle, mech, prop)
//! without hardcoded bone enums.

use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// How a bone inherits its parent's pose scale (Blender
/// `eBone_InheritScaleMode`, kernel parity K-RIG1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InheritScaleMode {
    /// Parent scale inherited fully (including shear).
    #[default]
    Full,
    /// Parent scale inherited with shear removed (orthogonalized axes).
    FixShear,
    /// Uniform average of the parent's axis scales.
    Average,
    /// No scale inheritance from the parent.
    None,
    /// Only the parent scale along the bone (Y) axis is inherited.
    Aligned,
    /// Legacy no-inherit behavior (compositionally identical to `None` here).
    NoneLegacy,
}

fn default_one_vec3() -> Vec3 {
    Vec3::ONE
}

fn default_true() -> bool {
    true
}

/// A named bone collection (Blender `BoneCollection`): organizational
/// grouping with its own visibility and solo toggle. Bones may belong to
/// several collections at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneCollection {
    pub name: String,
    pub bones: BTreeSet<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub solo: bool,
}

/// Rotation matrix taking +Y to `vec` with twist `roll` about `vec`
/// (Blender `vec_roll_to_mat3`, armature.cc at the pinned revision,
/// translated to this crate's column-vector Mat3 convention:
/// `M = B * R_axis(vec, roll)` with B the shortest-arc Y→vec basis).
pub fn vec_roll_to_mat3(vec: Vec3, roll: f32) -> Mat3 {
    let len = vec.length();
    if !(len > 1e-12) || !len.is_finite() {
        return Mat3::IDENTITY;
    }
    let nor = vec / len;
    let (x, y, z) = (nor.x, nor.y, nor.z);
    const SAFE_THRESHOLD: f32 = 6.1e-3;
    const CRITICAL_THRESHOLD_SQ: f32 = 2.5e-4 * 2.5e-4;
    let mut theta = 1.0 + y;
    let theta_alt = x * x + z * z;
    // B in column-vector convention (transpose of Blender's row listing).
    let b: Mat3 = if theta > SAFE_THRESHOLD || theta_alt > CRITICAL_THRESHOLD_SQ {
        if theta <= SAFE_THRESHOLD {
            theta = theta_alt * 0.5 + theta_alt * theta_alt * 0.125;
        }
        let b00 = 1.0 - x * x / theta;
        let b22 = 1.0 - z * z / theta;
        let b02 = -x * z / theta;
        Mat3::from_cols(
            Vec3::new(b00, -x, b02),
            Vec3::new(x, y, z),
            Vec3::new(b02, -z, b22),
        )
    } else {
        Mat3::from_cols(
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        )
    };
    let roll_mat = Mat3::from_axis_angle(nor, roll);
    // Roll first aligns Y to `nor` (b), then twists about `nor` itself, so
    // the bone axis is roll-invariant: M * Y == nor for every roll.
    roll_mat * b
}

fn mat3_to_quat(m: Mat3) -> Quat {
    let (m00, m01, m02) = (m.x_axis.x, m.y_axis.x, m.z_axis.x);
    let (m10, m11, m12) = (m.x_axis.y, m.y_axis.y, m.z_axis.y);
    let (m20, m21, m22) = (m.x_axis.z, m.y_axis.z, m.z_axis.z);
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        Quat::from_xyzw(
            (m21 - m12) / s,
            (m02 - m20) / s,
            (m10 - m01) / s,
            0.25 * s,
        )
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        Quat::from_xyzw(
            0.25 * s,
            (m01 + m10) / s,
            (m02 + m20) / s,
            (m21 - m12) / s,
        )
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        Quat::from_xyzw(
            (m01 + m10) / s,
            0.25 * s,
            (m12 + m21) / s,
            (m02 - m20) / s,
        )
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        Quat::from_xyzw(
            (m02 + m20) / s,
            (m12 + m21) / s,
            0.25 * s,
            (m10 - m01) / s,
        )
    };
    q.normalize()
}

/// Inverse of [`vec_roll_to_mat3`]: recovers `(bone_direction, roll)` from a
/// bone orientation matrix (Blender `mat3_to_vec_roll`).
pub fn mat3_to_vec_roll(mat: Mat3) -> (Vec3, f32) {
    let vec = mat.y_axis;
    let len = vec.length();
    if !(len > 1e-12) {
        return (Vec3::Y, 0.0);
    }
    let nor = vec / len;
    let b = vec_roll_to_mat3(nor, 0.0);
    let roll_mat = mat * b.inverse();
    let q = mat3_to_quat(roll_mat);
    let (qx, qy, qz, qw) = (q.x, q.y, q.z, q.w);
    let (qx, qy, qz, qw) = if qw < 0.0 {
        (-qx, -qy, -qz, -qw)
    } else {
        (qx, qy, qz, qw)
    };
    let twist_sin = qx * nor.x + qy * nor.y + qz * nor.z;
    let roll = 2.0 * twist_sin.atan2(qw);
    (nor, roll)
}

/// Angular joint limits in radians around local XYZ axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JointLimits {
    pub min_rad: Vec3,
    pub max_rad: Vec3,
}

impl JointLimits {
    pub fn from_deg(min_deg: Vec3, max_deg: Vec3) -> Self {
        Self {
            min_rad: Vec3::new(
                min_deg.x.to_radians(),
                min_deg.y.to_radians(),
                min_deg.z.to_radians(),
            ),
            max_rad: Vec3::new(
                max_deg.x.to_radians(),
                max_deg.y.to_radians(),
                max_deg.z.to_radians(),
            ),
        }
    }

    pub fn clamp_quat(&self, q: Quat) -> Quat {
        let (rx, ry, rz) = q.to_euler(glam::EulerRot::XYZ);
        let cx = rx.clamp(self.min_rad.x, self.max_rad.x);
        let cy = ry.clamp(self.min_rad.y, self.max_rad.y);
        let cz = rz.clamp(self.min_rad.z, self.max_rad.z);
        Quat::from_euler(glam::EulerRot::XYZ, cx, cy, cz)
    }
}

/// A single bone in an arbitrary articulated rig hierarchy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigBone {
    pub id: String,
    pub parent: Option<String>,
    /// World-space rest head (pivot) position.
    pub head: Vec3,
    /// World-space rest tail (tip) position.
    pub tail: Vec3,
    /// Local pose translation offset from rest head.
    pub local_pos: Vec3,
    /// Local pose rotation delta relative to rest orientation.
    pub local_rot: Quat,
    /// Optional local XYZ angular limits.
    pub limits: Option<JointLimits>,
    /// Bone roll angle in radians (twist about the head→tail axis in the
    /// Blender rest frame; see [`vec_roll_to_mat3`]). Pose composition keeps
    /// this crate's identity-rest-frame convention, so roll is authored
    /// data consumed via [`RigBone::rest_orientation`], not yet folded into
    /// `evaluate_world_poses` (documented deviation, kernel parity K-RIG1).
    #[serde(default)]
    pub roll: f32,
    /// Hinge flag: when true the bone does not inherit its parent's pose
    /// rotation (Blender `BONE_HINGE`).
    #[serde(default)]
    pub hinge: bool,
    /// Parent-scale inheritance mode for pose composition.
    #[serde(default)]
    pub inherit_scale: InheritScaleMode,
    /// Local pose scale (Blender pose bone scale channel).
    #[serde(default = "default_one_vec3")]
    pub scale: Vec3,
    /// Whether the bone deforms geometry (`BONE_NO_DEFORM` inverted).
    #[serde(default = "default_true")]
    pub deform: bool,
    /// Edit-time connected flag (head locked to parent tail in rest pose).
    #[serde(default)]
    pub connected: bool,
}

impl RigBone {
    pub fn new(id: impl Into<String>, parent: Option<String>, head: Vec3, tail: Vec3) -> Self {
        Self {
            id: id.into(),
            parent,
            head,
            tail,
            local_pos: Vec3::ZERO,
            local_rot: Quat::IDENTITY,
            limits: None,
            roll: 0.0,
            hinge: false,
            inherit_scale: InheritScaleMode::Full,
            scale: Vec3::ONE,
            deform: true,
            connected: false,
        }
    }

    /// Blender rest orientation of this bone (Y along head→tail, twisted by
    /// `roll`) as a quaternion.
    pub fn rest_orientation(&self) -> Quat {
        mat3_to_quat(vec_roll_to_mat3(self.tail - self.head, self.roll))
    }

    pub fn length(&self) -> f32 {
        (self.tail - self.head).length().max(1e-5)
    }

    pub fn rest_dir(&self) -> Vec3 {
        let d = self.tail - self.head;
        if d.length_squared() > 1e-10 {
            d.normalize()
        } else {
            Vec3::Z
        }
    }
}

/// Gram-Schmidt polar split of a linear part into (rotation, axis scales);
/// shear between columns is discarded (the FixShear basis).
fn polar_parts(l: Mat3) -> (Mat3, Vec3) {
    let (c0, c1, c2) = (l.col(0), l.col(1), l.col(2));
    let s0 = c0.length();
    let u0 = if s0 > 1e-9 { c0 / s0 } else { Vec3::X };
    let c1p = c1 - u0 * c1.dot(u0);
    let s1 = c1p.length();
    let u1 = if s1 > 1e-9 {
        c1p / s1
    } else {
        let t = if u0.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        (t - u0 * t.dot(u0)).normalize()
    };
    let u2 = u0.cross(u1);
    let s2 = c2.length();
    (Mat3::from_cols(u0, u1, u2), Vec3::new(s0, s1, s2))
}

/// Diagonal scale matrix (this glam version's `Mat3::from_scale` is not
/// Vec3-based, so build it from columns directly).
fn diag3(s: Vec3) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(s.x, 0.0, 0.0),
        Vec3::new(0.0, s.y, 0.0),
        Vec3::new(0.0, 0.0, s.z),
    )
}

/// Parent linear part as inherited by a child under `mode` (kernel parity
/// K-RIG1; Blender's matrix-level modes approximated at the polar level —
/// see the deviation note in `evaluate_world_poses` docs).
fn inherit_linear_part(parent_lin: Mat3, mode: InheritScaleMode) -> Mat3 {
    match mode {
        InheritScaleMode::Full => parent_lin,
        InheritScaleMode::None | InheritScaleMode::NoneLegacy => Mat3::IDENTITY,
        InheritScaleMode::FixShear => {
            let (r, s) = polar_parts(parent_lin);
            r * diag3(s)
        }
        InheritScaleMode::Average => {
            let (r, s) = polar_parts(parent_lin);
            r * diag3(Vec3::splat((s.x + s.y + s.z) / 3.0))
        }
        InheritScaleMode::Aligned => {
            let (r, s) = polar_parts(parent_lin);
            r * diag3(Vec3::new(1.0, s.y, 1.0))
        }
    }
}

/// Arbitrary DAG skeleton supporting any creature, character, vehicle, or mechanism.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSkeleton {
    pub bones: BTreeMap<String, RigBone>,
    /// Organizational bone collections (kernel parity K-RIG1 subset).
    #[serde(default)]
    pub collections: Vec<BoneCollection>,
}

impl RigSkeleton {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_bone(&mut self, bone: RigBone) -> Result<(), String> {
        if bone.id.trim().is_empty() {
            return Err("bone id cannot be empty".into());
        }
        if !bone.head.is_finite() || !bone.tail.is_finite() {
            return Err(format!("bone '{}' has non-finite head/tail", bone.id));
        }
        self.bones.insert(bone.id.clone(), bone);
        Ok(())
    }

    /// Adds a bone collection; returns its index. Names must be unique.
    pub fn add_collection(&mut self, name: impl Into<String>) -> Result<usize, String> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err("bone collection name cannot be empty".into());
        }
        if self.collections.iter().any(|c| c.name == name) {
            return Err(format!("bone collection '{name}' already exists"));
        }
        self.collections.push(BoneCollection {
            name,
            bones: BTreeSet::new(),
            visible: true,
            solo: false,
        });
        Ok(self.collections.len() - 1)
    }

    pub fn assign_bone_to_collection(
        &mut self,
        bone_id: &str,
        collection: usize,
    ) -> Result<(), String> {
        if !self.bones.contains_key(bone_id) {
            return Err(format!("bone '{bone_id}' does not exist"));
        }
        let Some(coll) = self.collections.get_mut(collection) else {
            return Err(format!("bone collection index {collection} out of range"));
        };
        coll.bones.insert(bone_id.to_string());
        Ok(())
    }

    pub fn set_collection_visible(&mut self, collection: usize, visible: bool) -> Result<(), String> {
        let Some(coll) = self.collections.get_mut(collection) else {
            return Err(format!("bone collection index {collection} out of range"));
        };
        coll.visible = visible;
        Ok(())
    }

    pub fn set_collection_solo(&mut self, collection: usize, solo: bool) -> Result<(), String> {
        let Some(coll) = self.collections.get_mut(collection) else {
            return Err(format!("bone collection index {collection} out of range"));
        };
        coll.solo = solo;
        Ok(())
    }

    /// Effective UI visibility of a bone: when any collection is soloed,
    /// only bones in a soloed collection show; otherwise a bone shows when
    /// it belongs to at least one visible collection, or to none at all
    /// (unassigned bones are always visible outside solo mode).
    pub fn is_bone_visible(&self, bone_id: &str) -> bool {
        let any_solo = self.collections.iter().any(|c| c.solo);
        if any_solo {
            return self
                .collections
                .iter()
                .any(|c| c.solo && c.bones.contains(bone_id));
        }
        let mut assigned = false;
        let mut visible = false;
        for c in &self.collections {
            if c.bones.contains(bone_id) {
                assigned = true;
                visible |= c.visible;
            }
        }
        !assigned || visible
    }

    /// Creates a connected N-segment bone chain (`{prefix}_0`, `{prefix}_1`, ...) along `pts`.
    pub fn add_chain(
        &mut self,
        prefix: &str,
        parent: Option<String>,
        pts: &[Vec3],
    ) -> Result<Vec<String>, String> {
        if pts.len() < 2 {
            return Err(format!("chain '{prefix}' requires at least 2 points"));
        }
        let mut ids = Vec::with_capacity(pts.len() - 1);
        let mut cur_parent = parent;
        for i in 0..(pts.len() - 1) {
            let id = format!("{prefix}_{i}");
            self.add_bone(RigBone::new(id.clone(), cur_parent, pts[i], pts[i + 1]))?;
            cur_parent = Some(id.clone());
            ids.push(id);
        }
        Ok(ids)
    }

    /// Mirrors all bones whose id starts with `from_prefix` (or contains `_l`) to `to_prefix` across `axis` ('x'|'y'|'z').
    pub fn mirror_bones(
        &mut self,
        from_prefix: &str,
        to_prefix: &str,
        axis: char,
    ) -> Result<usize, String> {
        let mirror_v = |v: Vec3| -> Vec3 {
            match axis.to_ascii_lowercase() {
                'x' => Vec3::new(-v.x, v.y, v.z),
                'y' => Vec3::new(v.x, -v.y, v.z),
                _ => Vec3::new(v.x, v.y, -v.z),
            }
        };
        let to_clone: Vec<RigBone> = self
            .bones
            .values()
            .filter(|b| b.id.starts_with(from_prefix))
            .cloned()
            .collect();
        if to_clone.is_empty() {
            return Err(format!(
                "mirror: no bones found with prefix '{from_prefix}'"
            ));
        }
        let mut created = 0usize;
        for b in to_clone {
            let new_id = b.id.replacen(from_prefix, to_prefix, 1);
            let new_parent = b.parent.as_ref().map(|p| {
                if p.starts_with(from_prefix) {
                    p.replacen(from_prefix, to_prefix, 1)
                } else {
                    p.clone()
                }
            });
            let mut nb = RigBone::new(new_id, new_parent, mirror_v(b.head), mirror_v(b.tail));
            // Mirror flips handedness across x/z: roll sign flips there.
            nb.roll = if matches!(axis.to_ascii_lowercase(), 'x' | 'z') {
                -b.roll
            } else {
                b.roll
            };
            nb.hinge = b.hinge;
            nb.inherit_scale = b.inherit_scale;
            nb.scale = b.scale;
            nb.deform = b.deform;
            nb.connected = b.connected;
            nb.limits = b.limits.map(|lim| match axis.to_ascii_lowercase() {
                'x' => JointLimits {
                    min_rad: Vec3::new(lim.min_rad.x, -lim.max_rad.y, -lim.max_rad.z),
                    max_rad: Vec3::new(lim.max_rad.x, -lim.min_rad.y, -lim.min_rad.z),
                },
                'y' => JointLimits {
                    min_rad: Vec3::new(-lim.max_rad.x, lim.min_rad.y, -lim.max_rad.z),
                    max_rad: Vec3::new(-lim.min_rad.x, lim.max_rad.y, -lim.min_rad.z),
                },
                _ => JointLimits {
                    min_rad: Vec3::new(-lim.max_rad.x, -lim.max_rad.y, lim.min_rad.z),
                    max_rad: Vec3::new(-lim.min_rad.x, -lim.min_rad.y, lim.max_rad.z),
                },
            });
            self.add_bone(nb)?;
            created += 1;
        }
        Ok(created)
    }

    /// Topological sort of bones (parents strictly before children). Rejects cycles and missing parents.
    pub fn topo_order(&self) -> Result<Vec<String>, String> {
        let mut in_deg: BTreeMap<String, usize> = BTreeMap::new();
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for id in self.bones.keys() {
            in_deg.insert(id.clone(), 0);
        }
        for (id, b) in &self.bones {
            if let Some(ref p) = b.parent {
                if !self.bones.contains_key(p) {
                    return Err(format!(
                        "rig error: bone '{id}' references missing parent '{p}'"
                    ));
                }
                *in_deg.entry(id.clone()).or_insert(0) += 1;
                children.entry(p.clone()).or_default().push(id.clone());
            }
        }
        let mut q: VecDeque<String> = in_deg
            .iter()
            .filter_map(|(id, &d)| (d == 0).then(|| id.clone()))
            .collect();
        let mut order = Vec::with_capacity(self.bones.len());
        let mut seen = BTreeSet::new();
        while let Some(u) = q.pop_front() {
            if !seen.insert(u.clone()) {
                continue;
            }
            order.push(u.clone());
            if let Some(ch) = children.get(&u) {
                for c in ch {
                    if let Some(d) = in_deg.get_mut(c) {
                        *d = d.saturating_sub(1);
                        if *d == 0 {
                            q.push_back(c.clone());
                        }
                    }
                }
            }
        }
        if order.len() != self.bones.len() {
            return Err("rig error: cyclic bone parent hierarchy detected".into());
        }
        Ok(order)
    }

    /// Evaluates world-space pose transforms `(world_head, world_rot, world_tail)` and
    /// skinning delta transforms `(delta_rot, delta_mat)` for every bone in topological order.
    pub fn evaluate_world_poses(&self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        let order = self.topo_order()?;
        let mut out: BTreeMap<String, BoneWorldPose> = BTreeMap::new();
        let mut lin_map: BTreeMap<String, Mat3> = BTreeMap::new();
        for id in &order {
            let b = &self.bones[id];
            let local_r = match b.limits {
                Some(lim) => lim.clamp_quat(b.local_rot.normalize()),
                None => b.local_rot.normalize(),
            };
            // Pose scale + inherit-scale modes + hinge (kernel parity
            // K-RIG1). With unit scales, `Full` inheritance and no hinge
            // this reduces exactly to the historical rotation-only chain.
            let (world_head, world_rot, lin) =
                match b.parent.as_ref().and_then(|p| out.get(p).map(|pw| (p, pw))) {
                    Some((parent_id, pw)) => {
                        let parent_b = &self.bones[parent_id];
                        let parent_lin = lin_map[parent_id.as_str()];
                        let inherited = inherit_linear_part(parent_lin, b.inherit_scale);
                        let rest_offset = b.head - parent_b.head;
                        // Hinge bones still attach at the parent's moved head
                        // (full parent linear part moves the offset), but
                        // their rotation/scale chain starts fresh.
                        let offset_lin = if b.hinge { parent_lin } else { inherited };
                        let wh = pw.world_head + offset_lin * (rest_offset + b.local_pos);
                        let (wr, child_lin) = if b.hinge {
                            (
                                local_r,
                                Mat3::from_quat(local_r) * diag3(b.scale),
                            )
                        } else {
                            (
                                (pw.world_rot * local_r).normalize(),
                                inherited
                                    * Mat3::from_quat(local_r)
                                    * diag3(b.scale),
                            )
                        };
                        (wh, wr, child_lin)
                    }
                    None => {
                        let lin = Mat3::from_quat(local_r) * diag3(b.scale);
                        (b.head + b.local_pos, local_r, lin)
                    }
                };
            lin_map.insert(id.clone(), lin);
            let world_tail = world_head + lin * (b.tail - b.head);
            // Skinning matrix maps rest point p -> world_head + lin * (p - b.head)
            let skin_mat = Mat4::from_cols(
                lin.col(0).extend(0.0),
                lin.col(1).extend(0.0),
                lin.col(2).extend(0.0),
                world_head.extend(1.0),
            ) * Mat4::from_translation(-b.head);
            out.insert(
                id.clone(),
                BoneWorldPose {
                    world_head,
                    world_tail,
                    world_rot,
                    skin_mat,
                },
            );
        }
        Ok(out)
    }
}

/// Evaluated world-space pose and rest-to-pose skinning transform for a bone.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BoneWorldPose {
    pub world_head: Vec3,
    pub world_tail: Vec3,
    pub world_rot: Quat,
    pub skin_mat: Mat4,
}

/// Authoritative indexed Forward Kinematics evaluator owned by `rig-core` (Target Architecture Rule 4/11).
/// Evaluates world positions and orientations for any parent-before-child bone array (`parents[i] < i`),
/// eliminating duplicate FK loops inside `aetheria-render`.
pub fn evaluate_indexed_fk(
    parents: &[Option<usize>],
    local_offsets: &[Vec3],
    local_rots: &[Quat],
    root_pos: Vec3,
    root_rot: Quat,
) -> (Vec<Vec3>, Vec<Quat>) {
    let n = parents.len().min(local_offsets.len()).min(local_rots.len());
    let mut world_pos = vec![Vec3::ZERO; n];
    let mut world_rot = vec![Quat::IDENTITY; n];
    for i in 0..n {
        match parents[i] {
            None => {
                world_pos[i] = root_pos + local_offsets[i];
                world_rot[i] = (root_rot * local_rots[i]).normalize();
            }
            Some(pi) if pi < i => {
                world_pos[i] = world_pos[pi] + world_rot[pi] * local_offsets[i];
                world_rot[i] = (world_rot[pi] * local_rots[i]).normalize();
            }
            _ => {
                world_pos[i] = root_pos + local_offsets[i];
                world_rot[i] = (root_rot * local_rots[i]).normalize();
            }
        }
    }
    (world_pos, world_rot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quat_angle(q: Quat) -> f32 {
        2.0 * q.w.clamp(-1.0, 1.0).acos()
    }

    fn mat4_linear(m: Mat4) -> Mat3 {
        Mat3::from_cols(
            Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
            Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
            Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
        )
    }

    fn angle_diff(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(std::f32::consts::TAU);
        if d > std::f32::consts::PI {
            std::f32::consts::TAU - d
        } else {
            d
        }
    }

    #[test]
    fn vec_roll_round_trip_and_axis() {
        for (vec, roll) in [
            (Vec3::new(1.0, 0.0, 0.0), 0.0f32),
            (Vec3::new(0.0, 1.0, 0.0), 0.7),
            (Vec3::new(0.0, 0.0, 1.0), -1.2),
            (Vec3::new(1.0, 2.0, 3.0), 2.9),
            (Vec3::new(-2.0, 1.0, 0.5), -0.4),
            (Vec3::new(0.0, -1.0, 0.0), 1.1),
            (Vec3::new(0.01, -1.0, 0.02), 0.3),
        ] {
            let m = vec_roll_to_mat3(vec, roll);
            let axis = vec.normalize();
            // Bone axis invariant: M * Y == direction.
            assert!(
                (m.y_axis - axis).length() < 1e-5,
                "vec {vec:?} roll {roll}: Y image {:?} != {axis:?}",
                m.y_axis
            );
            // Orthonormal with det +1.
            let cols = [m.x_axis, m.y_axis, m.z_axis];
            for c in cols {
                assert!((c.length() - 1.0).abs() < 1e-5);
            }
            assert!(m.determinant() > 0.999, "det={}", m.determinant());
            let (v2, roll2) = mat3_to_vec_roll(m);
            assert!((v2 - axis).length() < 1e-5, "round-trip vec {v2:?} != {axis:?}");
            assert!(
                angle_diff(roll2, roll) < 1e-4,
                "round-trip roll {roll2} != {roll} (vec {vec:?})"
            );
        }
        // Rest orientation of a +Y bone with roll 0 is identity.
        let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
        assert!(quat_angle(bone.rest_orientation()) < 1e-3);
        bone.roll = 0.5;
        let q = bone.rest_orientation();
        assert!((q * Vec3::Y - Vec3::Y).length() < 1e-6, "roll keeps +Y axis");
        assert!(quat_angle(q) > 0.4 && quat_angle(q) < 0.6, "roll angle {}", quat_angle(q));
    }

    fn chain_with_child_scale(mode: InheritScaleMode, hinge: bool) -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        let mut parent = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
        parent.scale = Vec3::new(2.0, 3.0, 4.0);
        let mut child =
            RigBone::new("c", Some("p".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 4.0, 0.0));
        child.local_pos = Vec3::new(1.0, 0.0, 0.0);
        child.inherit_scale = mode;
        child.hinge = hinge;
        skel.add_bone(parent).unwrap();
        skel.add_bone(child).unwrap();
        skel
    }

    #[test]
    fn inherit_scale_modes_compose_offsets() {
        let cases: [(InheritScaleMode, Vec3); 5] = [
            // parent scale diag(2,3,4), rest offset (1,2,0) incl local_pos x=1
            (InheritScaleMode::Full, Vec3::new(2.0, 6.0, 0.0)),
            (InheritScaleMode::Average, Vec3::new(3.0, 6.0, 0.0)),
            (InheritScaleMode::None, Vec3::new(1.0, 2.0, 0.0)),
            (InheritScaleMode::NoneLegacy, Vec3::new(1.0, 2.0, 0.0)),
            (InheritScaleMode::Aligned, Vec3::new(1.0, 6.0, 0.0)),
        ];
        for (mode, want_head) in cases {
            let skel = chain_with_child_scale(mode, false);
            let poses = skel.evaluate_world_poses().unwrap();
            let c = poses["c"];
            assert!(
                (c.world_head - want_head).length() < 1e-5,
                "{mode:?}: head {:?} != {want_head:?}",
                c.world_head
            );
            // Skinning matrix maps the child's rest head onto its world head.
            let mapped = c.skin_mat.transform_point3(Vec3::new(0.0, 2.0, 0.0));
            assert!((mapped - c.world_head).length() < 1e-5, "{mode:?} skin head {mapped:?}");
        }
        // FixShear: shear-free linear part (orthogonal columns) in a sheared chain.
        let mut skel = RigSkeleton::new();
        let mut root = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        root.scale = Vec3::new(2.0, 1.0, 1.0);
        let mut mid =
            RigBone::new("m", Some("r".into()), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
        mid.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4);
        let mut leaf =
            RigBone::new("l", Some("m".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.0, 0.0));
        leaf.inherit_scale = InheritScaleMode::FixShear;
        skel.add_bone(root).unwrap();
        skel.add_bone(mid).unwrap();
        skel.add_bone(leaf).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let lin = mat4_linear(poses["l"].skin_mat);
        assert!(
            lin.col(0).dot(lin.col(1)).abs() < 1e-5,
            "FixShear columns must be orthogonal, dot={}",
            lin.col(0).dot(lin.col(1))
        );
    }

    #[test]
    fn hinge_drops_parent_rotation_inheritance() {
        let mut skel = RigSkeleton::new();
        let mut parent = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
        parent.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let mut child =
            RigBone::new("c", Some("p".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 4.0, 0.0));
        child.hinge = true;
        skel.add_bone(parent).unwrap();
        skel.add_bone(child).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        // Head still follows the rotated parent offset...
        assert!(
            (poses["c"].world_head - Vec3::new(-2.0, 0.0, 0.0)).length() < 1e-5,
            "hinge head {:?}",
            poses["c"].world_head
        );
        // ...but rotation is the child's own identity, not the parent's 90°.
        assert!(
            quat_angle(poses["c"].world_rot) < 1e-6,
            "hinge world_rot angle {}",
            quat_angle(poses["c"].world_rot)
        );
    }

    #[test]
    fn bone_collections_visibility_and_solo() {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b",
            Some("a".into()),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ))
        .unwrap();
        let face = skel.add_collection("Face").unwrap();
        let rig = skel.add_collection("Rig").unwrap();
        skel.assign_bone_to_collection("b", face).unwrap();
        assert!(skel.is_bone_visible("b"));
        assert!(skel.is_bone_visible("a"), "unassigned bones show by default");
        skel.set_collection_visible(face, false).unwrap();
        assert!(!skel.is_bone_visible("b"));
        assert!(skel.is_bone_visible("a"));
        skel.set_collection_visible(face, true).unwrap();
        // Solo on the other collection hides everything except its bones.
        skel.assign_bone_to_collection("a", rig).unwrap();
        skel.set_collection_solo(rig, true).unwrap();
        assert!(skel.is_bone_visible("a"));
        assert!(!skel.is_bone_visible("b"), "solo hides non-solo collections");
        // Errors.
        assert!(skel.add_collection("Face").is_err());
        assert!(skel.assign_bone_to_collection("nope", face).is_err());
        assert!(skel.assign_bone_to_collection("a", 99).is_err());
    }
}
