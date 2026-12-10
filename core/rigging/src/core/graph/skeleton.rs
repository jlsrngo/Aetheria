//! Arbitrary Skeleton DAG, Bone Chains, Mirroring, Rest/Pose Matrices & Joint Limits (`skeleton.rs`).
//!
//! Supports ANY rig topology (humanoid, quadruped, dragon, spider, vehicle, mech, prop)
//! without hardcoded bone enums.

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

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
        }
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

/// Arbitrary DAG skeleton supporting any creature, character, vehicle, or mechanism.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSkeleton {
    pub bones: BTreeMap<String, RigBone>,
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
        for id in &order {
            let b = &self.bones[id];
            let local_r = match b.limits {
                Some(lim) => lim.clamp_quat(b.local_rot.normalize()),
                None => b.local_rot.normalize(),
            };
            let (world_head, world_rot) =
                match b.parent.as_ref().and_then(|p| out.get(p).map(|pw| (p, pw))) {
                    Some((parent_id, pw)) => {
                        let parent_b = &self.bones[parent_id];
                        let rest_offset = b.head - parent_b.head;
                        let wh = pw.world_head + pw.world_rot * (rest_offset + b.local_pos);
                        let wr = (pw.world_rot * local_r).normalize();
                        (wh, wr)
                    }
                    None => (b.head + b.local_pos, local_r),
                };
            let world_tail = world_head + world_rot * (b.tail - b.head);
            // Skinning matrix maps rest point p -> world_head + world_rot * (p - b.head)
            let skin_mat = Mat4::from_translation(world_head)
                * Mat4::from_quat(world_rot)
                * Mat4::from_translation(-b.head);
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
