use crate::core::cloth::{ClothGarment3D, GroomCurves3D};
use crate::core::gamedev::{EquippedProp3D, Socket3D};
use crate::core::math::{Mat3, Quat, Transform, Vec3};
use crate::core::mesh::TriMesh;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JointId(pub usize);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassProperties {
    pub mass: f64,
    pub volume: f64,
    pub density: f64,
    pub com_local: Vec3,
    pub inertia_com: Mat3,
    pub diag_inertia: Vec3,
    pub principal_quat: Quat,
    pub max_radius_from_com: f64,
    pub watertight: bool,
    pub winding_inverted: bool,
}

impl Default for MassProperties {
    fn default() -> Self {
        Self {
            mass: 1.0,
            volume: 1e-3,
            density: 1000.0,
            com_local: Vec3::ZERO,
            inertia_com: Mat3::from_diagonal(Vec3::splat(1e-3)),
            diag_inertia: Vec3::splat(1e-3),
            principal_quat: Quat::IDENTITY,
            max_radius_from_com: 0.1,
            watertight: true,
            winding_inverted: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeformMode {
    Lbs,
    Dqs,
    Cor,
}

impl Default for DeformMode {
    fn default() -> Self {
        Self::Cor
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinnedMesh {
    pub name: String,
    #[serde(skip)]
    pub mesh: Arc<TriMesh>,
    pub rest_world: Transform,
    pub joint_links: Vec<LinkId>,
    pub inverse_bind_transforms: Vec<Transform>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub cor_centers: Option<Vec<Vec3>>,
    pub deform_mode: DeformMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SkinBinding {
    Rigid {
        link_id: LinkId,
    },
    Skinned {
        joints: Vec<[u16; 4]>,
        weights: Vec<[f32; 4]>,
        cor_centers: Option<Vec<Vec3>>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    pub id: LinkId,
    pub name: String,
    #[serde(skip)]
    pub mesh: Option<Arc<TriMesh>>,
    #[serde(skip)]
    pub collision_hulls: Vec<Arc<TriMesh>>,
    #[serde(skip)]
    pub lod_meshes: Vec<(u8, Arc<TriMesh>)>,
    pub rest_world: Transform,
    pub bone_tail_local: Option<Vec3>,
    pub inertial: MassProperties,
    pub is_static: bool,
    pub tags: Vec<String>,
    pub skin: SkinBinding,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum JointKind {
    Fixed,
    Hinge {
        axis: Vec3,
        range: Option<(f64, f64)>,
    },
    Slider {
        axis: Vec3,
        range: Option<(f64, f64)>,
    },
    Ball {
        swing_limit: Option<f64>,
        twist_limit: Option<(f64, f64)>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Joint {
    pub id: JointId,
    pub name: String,
    pub parent: LinkId,
    pub child: LinkId,
    pub kind: JointKind,
    pub anchor_parent: Vec3,
    pub anchor_child: Vec3,
    pub axis_parent: Vec3,
    pub axis_child: Vec3,
    pub ref_parent: Vec3,
    pub ref_child: Vec3,
    pub rest_rel_rot: Quat,
    pub damping: f64,
    pub armature: f64,
    pub max_torque: Option<f64>,
    pub is_loop_closure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EqualityConstraint {
    Connect {
        name: String,
        link_a: LinkId,
        anchor_a: Vec3,
        link_b: LinkId,
        anchor_b: Vec3,
        compliance: f64,
    },
    Weld {
        name: String,
        link_a: LinkId,
        anchor_a: Vec3,
        link_b: LinkId,
        anchor_b: Vec3,
        rel_rot: Quat,
        compliance: f64,
    },
    GearCouple {
        name: String,
        master_joint: JointId,
        slave_joint: JointId,
        ratio: f64,
        phase_offset: f64,
        compliance: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PistonSpec {
    pub name: String,
    pub base_link: LinkId,
    pub base_anchor: Vec3,
    pub target_link: LinkId,
    pub target_anchor: Vec3,
    pub cylinder_link: LinkId,
    pub rod_link: LinkId,
    pub stroke_range: (f64, f64),
    pub compliance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TendonSpec {
    pub name: String,
    pub via_sites: Vec<(LinkId, Vec3)>,
    pub stiffness: f64,
    pub damping: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActuatorSpec {
    pub name: String,
    pub joint: JointId,
    pub gear: f64,
    pub ctrl_range: Option<(f64, f64)>,
    pub kp: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigGraph {
    pub name: String,
    pub root: LinkId,
    pub links: Vec<Link>,
    pub joints: Vec<Joint>,
    pub equalities: Vec<EqualityConstraint>,
    pub pistons: Vec<PistonSpec>,
    pub tendons: Vec<TendonSpec>,
    pub actuators: Vec<ActuatorSpec>,
    pub contact_excludes: Vec<(LinkId, LinkId)>,
    pub skinned_meshes: Vec<SkinnedMesh>,
    #[serde(default)]
    pub cloths: Vec<ClothGarment3D>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grooms: Vec<GroomCurves3D>,
    #[serde(default)]
    pub sockets: Vec<Socket3D>,
    #[serde(default)]
    pub equipped_props: Vec<EquippedProp3D>,
}

impl RigGraph {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            root: LinkId(0),
            links: Vec::new(),
            joints: Vec::new(),
            equalities: Vec::new(),
            pistons: Vec::new(),
            tendons: Vec::new(),
            actuators: Vec::new(),
            contact_excludes: Vec::new(),
            skinned_meshes: Vec::new(),
            cloths: Vec::new(),
            grooms: Vec::new(),
            sockets: Vec::new(),
            equipped_props: Vec::new(),
        }
    }

    pub fn add_bone_world(
        &mut self,
        name: impl Into<String>,
        parent: Option<LinkId>,
        head_world: Vec3,
        tail_world: Vec3,
        tag: Option<String>,
    ) -> LinkId {
        let dir = tail_world - head_world;
        let len = dir.length().max(1e-4);
        let rot = if dir.length_sq() > 1e-12 {
            Quat::from_rotation_arc(Vec3::Z, dir / len)
        } else {
            Quat::IDENTITY
        };
        let id = LinkId(self.links.len());
        let is_root = parent.is_none() && self.links.is_empty();
        let mut tags = Vec::new();
        if let Some(t) = tag {
            tags.push(t);
        }
        self.links.push(Link {
            id,
            name: name.into(),
            mesh: None,
            collision_hulls: Vec::new(),
            lod_meshes: Vec::new(),
            rest_world: Transform::from_pos_rot(head_world, rot),
            bone_tail_local: Some(Vec3::new(0.0, 0.0, len)),
            inertial: MassProperties {
                mass: 1.0,
                com_local: Vec3::new(0.0, 0.0, 0.5 * len),
                max_radius_from_com: 0.5 * len,
                ..MassProperties::default()
            },
            is_static: is_root,
            tags,
            skin: SkinBinding::Rigid { link_id: id },
        });
        if is_root {
            self.root = id;
        }
        if let Some(pid) = parent {
            let jname = format!("j_{}", self.links[id.0].name);
            self.add_joint_world(
                jname,
                pid,
                id,
                JointKind::Ball { swing_limit: None, twist_limit: None },
                head_world,
                Vec3::Y,
                0.1,
            );
        }
        id
    }

    pub fn bone_segment_world(&self, link_id: LinkId) -> (Vec3, Vec3) {
        let link = &self.links[link_id.0];
        let head = link.rest_world.pos;
        if let Some(tail_loc) = link.bone_tail_local {
            return (head, link.rest_world.transform_point(tail_loc));
        }
        let mut sum = Vec3::ZERO;
        let mut cnt = 0usize;
        for j in &self.joints {
            if j.parent == link_id && !j.is_loop_closure {
                sum += link.rest_world.transform_point(j.anchor_parent);
                cnt += 1;
            }
        }
        if cnt > 0 {
            let avg = sum / (cnt as f64);
            if (avg - head).length() > 1e-4 {
                return (head, avg);
            }
        }
        (head, head + link.rest_world.transform_dir(Vec3::Z) * 0.1)
    }

    pub fn links_with_tag(&self, tag: &str) -> Vec<LinkId> {
        self.links
            .iter()
            .filter(|l| l.tags.iter().any(|t| t == tag))
            .map(|l| l.id)
            .collect()
    }

    pub fn link_by_name(&self, name: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.name == name)
    }

    pub fn link_id(&self, name: &str) -> Option<LinkId> {
        self.link_by_name(name).map(|l| l.id)
    }

    pub fn joint_by_name(&self, name: &str) -> Option<&Joint> {
        self.joints.iter().find(|j| j.name == name)
    }

    pub fn joint_id(&self, name: &str) -> Option<JointId> {
        self.joint_by_name(name).map(|j| j.id)
    }

    #[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
    pub fn add_joint_world(
        &mut self,
        name: impl Into<String>,
        parent: LinkId,
        child: LinkId,
        kind: JointKind,
        anchor_world: Vec3,
        axis_world: Vec3,
        damping: f64,
    ) -> JointId {
        let p_tf = self.links[parent.0].rest_world;
        let c_tf = self.links[child.0].rest_world;
        let p_inv = p_tf.inverse_rigid();
        let c_inv = c_tf.inverse_rigid();

        let anchor_parent = p_inv.transform_point(anchor_world);
        let anchor_child = c_inv.transform_point(anchor_world);
        let axis_w = axis_world.normalize_or_zero();
        let axis_w = if axis_w.length_sq() < 0.5 { Vec3::Z } else { axis_w };
        let ref_w = axis_w.any_orthogonal();

        let axis_parent = p_inv.transform_dir(axis_w).normalize_or_zero();
        let axis_child = c_inv.transform_dir(axis_w).normalize_or_zero();
        let ref_parent = p_inv.transform_dir(ref_w).normalize_or_zero();
        let ref_child = c_inv.transform_dir(ref_w).normalize_or_zero();
        let rest_rel_rot = p_tf.rot.conjugate().mul(c_tf.rot).normalize();

        let kind_local = match kind {
            JointKind::Fixed => JointKind::Fixed,
            JointKind::Hinge { range, .. } => JointKind::Hinge { axis: axis_parent, range },
            JointKind::Slider { range, .. } => JointKind::Slider { axis: axis_parent, range },
            JointKind::Ball { swing_limit, twist_limit } => {
                JointKind::Ball { swing_limit, twist_limit }
            }
        };

        let is_loop_closure = self.joints.iter().any(|j| j.child == child) || child == self.root;

        let id = JointId(self.joints.len());
        self.joints.push(Joint {
            id,
            name: name.into(),
            parent,
            child,
            kind: kind_local,
            anchor_parent,
            anchor_child,
            axis_parent,
            axis_child,
            ref_parent,
            ref_child,
            rest_rel_rot,
            damping,
            armature: 0.0,
            max_torque: None,
            is_loop_closure,
        });
        self.add_contact_exclude(parent, child);
        id
    }

    pub fn add_contact_exclude(&mut self, a: LinkId, b: LinkId) {
        let pair = if a.0 <= b.0 { (a, b) } else { (b, a) };
        if !self.contact_excludes.contains(&pair) {
            self.contact_excludes.push(pair);
        }
    }

    pub fn is_contact_excluded(&self, a: LinkId, b: LinkId) -> bool {
        if a == b {
            return true;
        }
        let pair = if a.0 <= b.0 { (a, b) } else { (b, a) };
        self.contact_excludes.contains(&pair)
    }

    pub fn total_mass(&self) -> f64 {
        self.links.iter().map(|l| l.inertial.mass).sum()
    }

    pub fn partition_spanning_tree(&self) -> (Vec<JointId>, Vec<JointId>) {
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        let mut tree_joints = Vec::new();
        let mut loop_joints = Vec::new();
        let mut used_joint = vec![false; self.joints.len()];

        if !self.links.is_empty() {
            visited.insert(self.root);
            queue.push_back(self.root);
        }

        while let Some(u) = queue.pop_front() {
            for j in &self.joints {
                if used_joint[j.id.0] {
                    continue;
                }
                if j.parent == u && !visited.contains(&j.child) {
                    visited.insert(j.child);
                    queue.push_back(j.child);
                    used_joint[j.id.0] = true;
                    tree_joints.push(j.id);
                }
            }
        }

        for j in &self.joints {
            if !used_joint[j.id.0] {
                loop_joints.push(j.id);
            }
        }
        (tree_joints, loop_joints)
    }
}
