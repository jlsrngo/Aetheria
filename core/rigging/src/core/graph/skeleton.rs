
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InheritScaleMode {
    #[default]
    Full,
    FixShear,
    Average,
    None,
    Aligned,
    NoneLegacy,
}

fn default_one_vec3() -> Vec3 {
    Vec3::ONE
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RotationMode {
    #[default]
    Quaternion,
    Euler(EulerOrder),
    AxisAngle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EulerOrder {
    #[default]
    XYZ,
    XZY,
    YXZ,
    YZX,
    ZXY,
    ZYX,
}

impl EulerOrder {
    pub fn to_glam(self) -> glam::EulerRot {
        match self {
            EulerOrder::XYZ => glam::EulerRot::XYZ,
            EulerOrder::XZY => glam::EulerRot::XZY,
            EulerOrder::YXZ => glam::EulerRot::YXZ,
            EulerOrder::YZX => glam::EulerRot::YZX,
            EulerOrder::ZXY => glam::EulerRot::ZXY,
            EulerOrder::ZYX => glam::EulerRot::ZYX,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BoneDrawType {
    #[default]
    Octahedral,
    Stick,
    BBone,
    Envelope,
    Wire,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BoneCustomProp {
    Float {
        value: f32,
        #[serde(default)]
        min: f32,
        #[serde(default = "default_one_f32")]
        max: f32,
        #[serde(default)]
        soft_min: f32,
        #[serde(default = "default_one_f32")]
        soft_max: f32,
        #[serde(default)]
        default: f32,
    },
    Int {
        value: i64,
        #[serde(default)]
        min: i64,
        #[serde(default = "default_one_i64")]
        max: i64,
        #[serde(default)]
        soft_min: i64,
        #[serde(default = "default_one_i64")]
        soft_max: i64,
        #[serde(default)]
        default: i64,
    },
    Bool {
        value: bool,
        #[serde(default)]
        default: bool,
    },
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_one_i64() -> i64 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoneColor {
    pub preset: u8,
    pub normal: [f32; 3],
    pub select: [f32; 3],
    pub active: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneSelectionSet {
    pub name: String,
    pub bones: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneCollection {
    pub name: String,
    pub bones: BTreeSet<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub solo: bool,
}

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
    roll_mat * b
}

pub(crate) fn mat3_to_quat(m: Mat3) -> Quat {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigBone {
    pub id: String,
    pub parent: Option<String>,
    pub head: Vec3,
    pub tail: Vec3,
    pub local_pos: Vec3,
    pub local_rot: Quat,
    pub limits: Option<JointLimits>,
    #[serde(default)]
    pub roll: f32,
    #[serde(default)]
    pub hinge: bool,
    #[serde(default)]
    pub inherit_scale: InheritScaleMode,
    #[serde(default = "default_one_vec3")]
    pub scale: Vec3,
    #[serde(default = "default_true")]
    pub deform: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub local_location: bool,
    #[serde(default)]
    pub relative_parenting: bool,
    #[serde(default)]
    pub rotation_mode: RotationMode,
    #[serde(default)]
    pub euler_rot: Vec3,
    #[serde(default = "default_z_axis")]
    pub axis_angle_axis: Vec3,
    #[serde(default)]
    pub axis_angle_angle: f32,
    #[serde(default)]
    pub custom_props: BTreeMap<String, BoneCustomProp>,
    #[serde(default)]
    pub lock_loc: [bool; 3],
    #[serde(default)]
    pub lock_rot: [bool; 3],
    #[serde(default)]
    pub lock_scale: [bool; 3],
    #[serde(default)]
    pub lock_rot_w: bool,
    #[serde(default)]
    pub bone_color: Option<BoneColor>,
    #[serde(default)]
    pub draw_type: BoneDrawType,
    #[serde(default)]
    pub use_in_front: bool,
    #[serde(default)]
    pub head_radius: f32,
    #[serde(default)]
    pub tail_radius: f32,
    #[serde(default)]
    pub envelope_dist: f32,
    #[serde(default)]
    pub custom_shape: Option<String>,
    #[serde(default = "default_one_vec3")]
    pub widget_scale: Vec3,
    #[serde(default)]
    pub widget_offset: Vec3,
    #[serde(default)]
    pub bbone: Option<super::bbone::BBoneSettings>,
    #[serde(default)]
    pub ik_stretch: f32,
    #[serde(default = "default_ik_stiffness")]
    pub ik_stiffness: [f32; 3],
    #[serde(default)]
    pub ik_lock: [bool; 3],
    #[serde(default)]
    pub ik_limit_min: Option<Vec3>,
    #[serde(default)]
    pub ik_limit_max: Option<Vec3>,
    #[serde(default = "default_one_f32")]
    pub envelope_weight: f32,
    #[serde(default)]
    pub mult_vg_env: bool,
}

fn default_ik_stiffness() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_z_axis() -> Vec3 {
    Vec3::Z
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
            local_location: false,
            relative_parenting: false,
            rotation_mode: RotationMode::Quaternion,
            euler_rot: Vec3::ZERO,
            axis_angle_axis: Vec3::Z,
            axis_angle_angle: 0.0,
            custom_props: BTreeMap::new(),
            lock_loc: [false; 3],
            lock_rot: [false; 3],
            lock_scale: [false; 3],
            lock_rot_w: false,
            bone_color: None,
            draw_type: BoneDrawType::Octahedral,
            use_in_front: false,
            head_radius: 0.0,
            tail_radius: 0.0,
            envelope_dist: 0.0,
            custom_shape: None,
            widget_scale: Vec3::ONE,
            widget_offset: Vec3::ZERO,
            bbone: None,
            ik_stretch: 0.0,
            ik_stiffness: [1.0, 1.0, 1.0],
            ik_lock: [false; 3],
            ik_limit_min: None,
            ik_limit_max: None,
            envelope_weight: 1.0,
            mult_vg_env: false,
        }
    }

    pub fn local_rotation(&self) -> Quat {
        match self.rotation_mode {
            RotationMode::Quaternion => self.local_rot,
            RotationMode::Euler(order) => {
                Quat::from_euler(order.to_glam(), self.euler_rot.x, self.euler_rot.y, self.euler_rot.z)
            }
            RotationMode::AxisAngle => {
                let axis = self.axis_angle_axis;
                let axis = if axis.length_squared() > 1e-12 {
                    axis.normalize()
                } else {
                    Vec3::Z
                };
                Quat::from_axis_angle(axis, self.axis_angle_angle)
            }
        }
    }

    pub fn set_local_rotation(&mut self, q: Quat) {
        let q = q.normalize();
        self.local_rot = q;
        let order = match self.rotation_mode {
            RotationMode::Euler(order) => order,
            _ => EulerOrder::XYZ,
        };
        let (x, y, z) = q.to_euler(order.to_glam());
        self.euler_rot = Vec3::new(x, y, z);
        let (axis, angle) = q.to_axis_angle();
        self.axis_angle_axis = axis;
        self.axis_angle_angle = angle;
    }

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

pub(crate) fn polar_parts(l: Mat3) -> (Mat3, Vec3) {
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

fn diag3(s: Vec3) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(s.x, 0.0, 0.0),
        Vec3::new(0.0, s.y, 0.0),
        Vec3::new(0.0, 0.0, s.z),
    )
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoneSide {
    Left,
    Right,
}

fn is_name_sep(c: char) -> bool {
    matches!(c, '.' | ' ' | '-' | '_')
}

pub fn side_of(name: &str) -> Option<BoneSide> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    let mut end = chars.len();
    if chars[end - 1].is_ascii_digit() {
        if let Some(dot) = chars.iter().rposition(|&c| c == '.') {
            if chars[dot + 1..].iter().all(|c| c.is_ascii_digit()) {
                end = dot;
            }
        }
    }
    if end >= 2 && is_name_sep(chars[end - 2]) {
        match chars[end - 1] {
            'l' | 'L' => return Some(BoneSide::Left),
            'r' | 'R' => return Some(BoneSide::Right),
            _ => {}
        }
    }
    if is_name_sep(chars[1]) {
        match chars[0] {
            'l' | 'L' => return Some(BoneSide::Left),
            'r' | 'R' => return Some(BoneSide::Right),
            _ => {}
        }
    }
    if end > 5 {
        let body: String = chars[..end].iter().copied().collect::<String>().to_lowercase();
        if body.starts_with("right") || body.ends_with("right") {
            return Some(BoneSide::Right);
        }
        if body.starts_with("left") || body.ends_with("left") {
            return Some(BoneSide::Left);
        }
    }
    None
}

pub fn flip_side_name(name: &str, strip_number: bool) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    let mut core_end = chars.len();
    let mut number = String::new();
    if chars[core_end - 1].is_ascii_digit() {
        if let Some(dot) = chars.iter().rposition(|&c| c == '.') {
            if chars[dot + 1..].iter().all(|c| c.is_ascii_digit()) {
                if !strip_number {
                    number = chars[dot..].iter().collect();
                }
                core_end = dot;
            }
        }
    }
    let core: String = chars[..core_end].iter().collect();
    let core_chars: Vec<char> = core.chars().collect();
    if core_end >= 2 && is_name_sep(core_chars[core_end - 2]) {
        let flipped = match core_chars[core_end - 1] {
            'l' => Some('r'),
            'r' => Some('l'),
            'L' => Some('R'),
            'R' => Some('L'),
            _ => None,
        };
        if let Some(f) = flipped {
            let mut out: String = core_chars[..core_end - 1].iter().collect();
            out.push(f);
            out.push_str(&number);
            return Some(out);
        }
    }
    if core_chars.len() > 1 && is_name_sep(core_chars[1]) {
        let flipped = match core_chars[0] {
            'l' => Some('r'),
            'r' => Some('l'),
            'L' => Some('R'),
            'R' => Some('L'),
            _ => None,
        };
        if let Some(f) = flipped {
            let mut out = String::new();
            out.push(f);
            out.push_str(&core_chars[1..].iter().collect::<String>());
            out.push_str(&number);
            return Some(out);
        }
    }
    if core_end > 5 {
        let lower = core.to_lowercase();
        let case_replacement = |word: &str, matched: &str| -> String {
            if matched.chars().next().is_some_and(|c| c.is_lowercase()) {
                word.to_string()
            } else if matched.chars().nth(1).is_some_and(|c| c.is_uppercase()) {
                word.to_uppercase()
            } else {
                let mut w = word.to_string();
                if let Some(first) = w.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                w
            }
        };
        if let Some(idx) = lower.find("right") {
            if idx == 0 || idx == lower.len() - 5 {
                let matched = &core[idx..idx + 5];
                let mut out = String::new();
                out.push_str(&core[..idx]);
                out.push_str(&case_replacement("left", matched));
                out.push_str(&core[idx + 5..]);
                out.push_str(&number);
                return Some(out);
            }
        }
        if let Some(idx) = lower.find("left") {
            if idx == 0 || idx == lower.len() - 4 {
                let matched = &core[idx..idx + 4];
                let mut out = String::new();
                out.push_str(&core[..idx]);
                out.push_str(&case_replacement("right", matched));
                out.push_str(&core[idx + 4..]);
                out.push_str(&number);
                return Some(out);
            }
        }
    }
    None
}

pub fn strip_side_token(name: &str) -> String {
    let Some(side) = side_of(name) else {
        return name.to_string();
    };
    let flipped = flip_side_name(name, true).unwrap_or_else(|| name.to_string());
    let _ = side;
    let chars: Vec<char> = flipped.chars().collect();
    if chars.len() >= 2 && is_name_sep(chars[chars.len() - 2]) {
        return chars[..chars.len() - 1].iter().collect();
    }
    if chars.len() > 1 && is_name_sep(chars[1]) {
        return chars[1..].iter().collect();
    }
    let lower: String = chars.iter().collect::<String>().to_lowercase();
    if let Some(idx) = lower.find("left").filter(|&i| i == 0 || i == lower.len() - 4) {
        let mut out: String = chars[..idx].iter().collect();
        out.extend(chars[idx + 4..].iter());
        return out;
    }
    if let Some(idx) = lower.find("right").filter(|&i| i == 0 || i == lower.len() - 5) {
        let mut out: String = chars[..idx].iter().collect();
        out.extend(chars[idx + 5..].iter());
        return out;
    }
    flipped
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecalcRollMode {
    Tangent,
    ZPos,
    ZNeg,
    XPos,
    XNeg,
    View(Vec3),
    Cursor(Vec3),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSkeleton {
    pub bones: BTreeMap<String, RigBone>,
    #[serde(default)]
    pub collections: Vec<BoneCollection>,
    #[serde(default)]
    pub selection_sets: Vec<BoneSelectionSet>,
    #[serde(default)]
    pub rest_position: bool,
    #[serde(default)]
    pub blender_rest_frame: bool,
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

    pub fn add_selection_set(&mut self, name: impl Into<String>) -> Result<usize, String> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err("selection set name cannot be empty".into());
        }
        if self.selection_sets.iter().any(|s| s.name == name) {
            return Err(format!("selection set '{name}' already exists"));
        }
        self.selection_sets.push(BoneSelectionSet {
            name,
            bones: BTreeSet::new(),
        });
        Ok(self.selection_sets.len() - 1)
    }

    pub fn assign_bone_to_selection_set(
        &mut self,
        bone_id: &str,
        set: usize,
    ) -> Result<(), String> {
        if !self.bones.contains_key(bone_id) {
            return Err(format!("bone '{bone_id}' does not exist"));
        }
        let Some(s) = self.selection_sets.get_mut(set) else {
            return Err(format!("selection set index {set} out of range"));
        };
        s.bones.insert(bone_id.to_string());
        Ok(())
    }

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
            nb.bbone = b.bbone.clone();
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

    fn rename_bone_internal(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        let Some(mut bone) = self.bones.remove(old) else {
            return;
        };
        bone.id = new.to_string();
        if let Some(p) = bone.parent.as_deref() {
            if p == old {
                bone.parent = Some(new.to_string());
            }
        }
        self.bones.insert(new.to_string(), bone);
        for b in self.bones.values_mut() {
            if b.parent.as_deref() == Some(old) {
                b.parent = Some(new.to_string());
            }
            if let Some(bb) = &mut b.bbone {
                if bb.prev_bone.as_deref() == Some(old) {
                    bb.prev_bone = Some(new.to_string());
                }
                if bb.next_bone.as_deref() == Some(old) {
                    bb.next_bone = Some(new.to_string());
                }
            }
        }
        for c in &mut self.collections {
            if c.bones.remove(old) {
                c.bones.insert(new.to_string());
            }
        }
        for s in &mut self.selection_sets {
            if s.bones.remove(old) {
                s.bones.insert(new.to_string());
            }
        }
    }

    pub fn auto_name_by_axis(&mut self, axis: char) -> Result<usize, String> {
        let axis = axis.to_ascii_lowercase();
        if !matches!(axis, 'x' | 'y' | 'z') {
            return Err(format!("[CHECK] auto_name_by_axis: axis must be x/y/z (got '{axis}')"));
        }
        let ids: Vec<String> = self.bones.keys().cloned().collect();
        let mut renamed = 0usize;
        for id in ids {
            let Some(bone) = self.bones.get(&id) else {
                continue;
            };
            let mid = (bone.head + bone.tail) * 0.5;
            let coord = match axis {
                'x' => mid.x,
                'y' => mid.y,
                _ => mid.z,
            };
            if coord.abs() <= 1e-6 {
                continue;
            }
            let suffix = match axis {
                'x' => {
                    if coord < 0.0 {
                        ".L"
                    } else {
                        ".R"
                    }
                }
                'y' => {
                    if coord < 0.0 {
                        ".F"
                    } else {
                        ".B"
                    }
                }
                _ => {
                    if coord > 0.0 {
                        ".T"
                    } else {
                        ".B"
                    }
                }
            };
            let stripped = strip_side_token(&id);
            let mut candidate = format!("{stripped}{suffix}");
            let mut n = 1u32;
            while self.bones.contains_key(&candidate) && candidate != id {
                candidate = format!("{stripped}{suffix}.{n:03}");
                n += 1;
            }
            if candidate != id {
                self.rename_bone_internal(&id, &candidate);
                renamed += 1;
            }
        }
        Ok(renamed)
    }

    pub fn symmetrize_skeleton(&mut self, axis: char) -> Result<usize, String> {
        let axis = axis.to_ascii_lowercase();
        if !matches!(axis, 'x' | 'y' | 'z') {
            return Err(format!("[CHECK] symmetrize_skeleton: axis must be x/y/z (got '{axis}')"));
        }
        let mirror_v = |v: Vec3| -> Vec3 {
            match axis {
                'x' => Vec3::new(-v.x, v.y, v.z),
                'y' => Vec3::new(v.x, -v.y, v.z),
                _ => Vec3::new(v.x, v.y, -v.z),
            }
        };
        let sources: Vec<RigBone> = self
            .bones
            .values()
            .filter(|b| side_of(&b.id) == Some(BoneSide::Left))
            .cloned()
            .collect();
        let name_map: BTreeMap<String, String> = sources
            .iter()
            .filter_map(|b| flip_side_name(&b.id, true).map(|n| (b.id.clone(), n)))
            .collect();
        let mut created = 0usize;
        for b in sources {
            let Some(new_id) = name_map.get(&b.id).cloned() else {
                continue;
            };
            if self.bones.contains_key(&new_id) {
                continue;
            }
            let new_parent = b.parent.as_ref().map(|p| {
                name_map
                    .get(p)
                    .cloned()
                    .unwrap_or_else(|| p.clone())
            });
            let mut nb = RigBone::new(new_id.clone(), new_parent, mirror_v(b.head), mirror_v(b.tail));
            nb.local_pos = mirror_v(b.local_pos);
            nb.roll = if matches!(axis, 'x' | 'z') { -b.roll } else { b.roll };
            nb.hinge = b.hinge;
            nb.inherit_scale = b.inherit_scale;
            nb.scale = b.scale;
            nb.deform = b.deform;
            nb.connected = b.connected;
            nb.local_location = b.local_location;
            nb.relative_parenting = b.relative_parenting;
            nb.rotation_mode = b.rotation_mode;
            nb.euler_rot = mirror_v(b.euler_rot);
            nb.axis_angle_axis = mirror_v(b.axis_angle_axis);
            nb.axis_angle_angle = b.axis_angle_angle;
            nb.custom_props = b.custom_props.clone();
            nb.lock_loc = b.lock_loc;
            nb.lock_rot = b.lock_rot;
            nb.lock_scale = b.lock_scale;
            nb.lock_rot_w = b.lock_rot_w;
            nb.ik_stretch = b.ik_stretch;
            nb.ik_stiffness = b.ik_stiffness;
            nb.ik_lock = b.ik_lock;
            nb.ik_limit_min = b.ik_limit_min;
            nb.ik_limit_max = b.ik_limit_max;
            nb.envelope_weight = b.envelope_weight;
            nb.mult_vg_env = b.mult_vg_env;
            nb.widget_scale = b.widget_scale;
            nb.widget_offset = b.widget_offset;
            nb.bone_color = b.bone_color;
            nb.ik_stretch = b.ik_stretch;
            nb.ik_stiffness = b.ik_stiffness;
            nb.ik_lock = b.ik_lock;
            nb.ik_limit_min = b.ik_limit_min;
            nb.ik_limit_max = b.ik_limit_max;
            nb.envelope_weight = b.envelope_weight;
            nb.mult_vg_env = b.mult_vg_env;
            nb.widget_scale = b.widget_scale;
            nb.widget_offset = b.widget_offset;
            nb.draw_type = b.draw_type;
            nb.use_in_front = b.use_in_front;
            nb.head_radius = b.head_radius;
            nb.tail_radius = b.tail_radius;
            nb.envelope_dist = b.envelope_dist;
            nb.custom_shape = b.custom_shape.clone();
            if let Some(bb) = &b.bbone {
                let mut mbb = bb.clone();
                match axis {
                    'x' => {
                        mbb.curve_in_x = -bb.curve_in_x;
                        mbb.curve_out_x = -bb.curve_out_x;
                    }
                    'z' => {
                        mbb.curve_in_z = -bb.curve_in_z;
                        mbb.curve_out_z = -bb.curve_out_z;
                    }
                    _ => {}
                }
                nb.bbone = Some(mbb);
            }
            nb.limits = b.limits.map(|lim| match axis {
                'x' => JointLimits {
                    min_rad: Vec3::new(lim.min_rad.x, -lim.max_rad.y, -lim.max_rad.z),
                    max_rad: Vec3::new(lim.max_rad.x, -lim.min_rad.y, -lim.min_rad.z),
                },
                'y' => JointLimits {
                    min_rad: Vec3::new(-lim.max_rad.x, lim.min_rad.y, -lim.max_rad.z),
                    max_rad: Vec3::new(-lim.max_rad.x, lim.max_rad.y, -lim.min_rad.z),
                },
                _ => JointLimits {
                    min_rad: Vec3::new(-lim.max_rad.x, -lim.max_rad.y, lim.min_rad.z),
                    max_rad: Vec3::new(-lim.max_rad.x, -lim.max_rad.y, lim.max_rad.z),
                },
            });
            self.add_bone(nb)?;
            let coll_hits: Vec<usize> = self
                .collections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.bones.contains(&b.id))
                .map(|(ci, _)| ci)
                .collect();
            for ci in coll_hits {
                let _ = self.assign_bone_to_collection(&new_id, ci);
            }
            let set_hits: Vec<usize> = self
                .selection_sets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.bones.contains(&b.id))
                .map(|(si, _)| si)
                .collect();
            for si in set_hits {
                let _ = self.assign_bone_to_selection_set(&new_id, si);
            }
            created += 1;
        }
        Ok(created)
    }

    pub fn recalculate_roll(&mut self, mode: RecalcRollMode) -> usize {
        let order = match self.topo_order() {
            Ok(o) => o,
            Err(_) => return 0,
        };
        let mut count = 0usize;
        for id in &order {
            let Some(bone) = self.bones.get(id) else {
                continue;
            };
            let dir = bone.rest_dir();
            let desired: Option<Vec3> = match &mode {
                RecalcRollMode::Tangent => bone
                    .parent
                    .as_ref()
                    .and_then(|p| self.bones.get(p))
                    .map(|pb| pb.rest_dir()),
                RecalcRollMode::ZPos => Some(Vec3::Z),
                RecalcRollMode::ZNeg => Some(-Vec3::Z),
                RecalcRollMode::XPos => Some(Vec3::X),
                RecalcRollMode::XNeg => Some(-Vec3::X),
                RecalcRollMode::View(v) => Some(*v),
                RecalcRollMode::Cursor(p) => Some(*p - bone.head),
            };
            let Some(axis) = desired else { continue };
            let proj = axis - dir * axis.dot(dir);
            if proj.length_squared() <= 1e-12 {
                if let Some(b) = self.bones.get_mut(id) {
                    b.roll = 0.0;
                    count += 1;
                }
                continue;
            }
            let frame = match &mode {
                RecalcRollMode::XPos | RecalcRollMode::XNeg => {
                    let x_axis = proj.normalize();
                    let z_axis = x_axis.cross(dir);
                    Mat3::from_cols(x_axis, dir, z_axis)
                }
                _ => {
                    let z_axis = proj.normalize();
                    let x_axis = dir.cross(z_axis);
                    Mat3::from_cols(x_axis, dir, z_axis)
                }
            };
            let (_, roll) = mat3_to_vec_roll(frame);
            if let Some(b) = self.bones.get_mut(id) {
                b.roll = roll;
                count += 1;
            }
        }
        count
    }

    pub fn flip_quaternions(&mut self) -> usize {
        let mut count = 0usize;
        for bone in self.bones.values_mut() {
            if bone.local_rot.w < 0.0 {
                let q = -bone.local_rot;
                bone.set_local_rotation(q);
                count += 1;
            }
        }
        count
    }

    pub fn apply_pose_as_rest_pose(
        &mut self,
        selected: Option<&[String]>,
    ) -> Result<usize, String> {
        let poses = self.evaluate_world_poses()?;
        let targets: Vec<String> = match selected {
            Some(sel) => {
                for id in sel {
                    if !self.bones.contains_key(id) {
                        return Err(format!("[CHECK] apply_pose_as_rest_pose: bone '{id}' does not exist"));
                    }
                }
                sel.to_vec()
            }
            None => self.bones.keys().cloned().collect(),
        };
        for id in &targets {
            if let (Some(bone), Some(pose)) = (self.bones.get_mut(id), poses.get(id)) {
                bone.head = pose.world_head;
                bone.tail = pose.world_tail;
                bone.local_pos = Vec3::ZERO;
                bone.scale = Vec3::ONE;
                bone.set_local_rotation(Quat::IDENTITY);
            }
        }
        Ok(targets.len())
    }

    pub fn subdivide_bone(&mut self, bone_id: &str, cuts: usize) -> Result<Vec<String>, String> {
        if cuts < 2 {
            return Err("[CHECK] subdivide_bone: cuts must be >= 2".into());
        }
        let orig = self
            .bones
            .remove(bone_id)
            .ok_or_else(|| format!("[CHECK] subdivide_bone: bone '{bone_id}' does not exist"))?;
        let mut ids = Vec::with_capacity(cuts);
        let mut parent = orig.parent.clone();
        for i in 0..cuts {
            let f0 = i as f32 / cuts as f32;
            let f1 = (i + 1) as f32 / cuts as f32;
            let head = orig.head.lerp(orig.tail, f0);
            let tail = orig.head.lerp(orig.tail, f1);
            let id = if i == 0 {
                bone_id.to_string()
            } else {
                format!("{bone_id}_{i}")
            };
            let mut nb = if i == 0 {
                orig.clone()
            } else {
                RigBone::new(id.clone(), parent.clone(), head, tail)
            };
            nb.id = id.clone();
            nb.parent = parent.clone();
            nb.head = head;
            nb.tail = tail;
            self.bones.insert(id.clone(), nb);
            parent = Some(id.clone());
            ids.push(id);
        }
        if let Some(last) = ids.last() {
            for b in self.bones.values_mut() {
                if b.parent.as_deref() == Some(bone_id) && !ids.contains(&b.id) {
                    b.parent = Some(last.clone());
                }
            }
        }
        Ok(ids)
    }

    pub fn extrude_bone(&mut self, bone_id: &str, new_id: &str) -> Result<String, String> {
        let (head, tail) = {
            let b = self
                .bones
                .get(bone_id)
                .ok_or_else(|| format!("[CHECK] extrude_bone: bone '{bone_id}' does not exist"))?;
            (b.tail, b.tail + (b.tail - b.head))
        };
        let mut nb = RigBone::new(new_id, Some(bone_id.into()), head, tail);
        nb.connected = true;
        self.add_bone(nb)?;
        Ok(new_id.to_string())
    }

    pub fn switch_direction(&mut self, bone_id: &str) -> Result<(), String> {
        let b = self
            .bones
            .get_mut(bone_id)
            .ok_or_else(|| format!("[CHECK] switch_direction: bone '{bone_id}' does not exist"))?;
        std::mem::swap(&mut b.head, &mut b.tail);
        Ok(())
    }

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

    pub fn build_super_face(
        &mut self,
        center: Vec3,
        forward: Vec3,
        up: Vec3,
        scale: f32,
    ) -> Result<Vec<String>, String> {
        if self.bones.contains_key("super_face") {
            return Err("[CHECK] build_super_face: 'super_face' already exists".into());
        }
        let f = forward.normalize_or_zero();
        let u0 = up.normalize_or_zero();
        if f.length_squared() <= 1e-9 || u0.length_squared() <= 1e-9 {
            return Err("[CHECK] build_super_face: forward/up must be non-zero".into());
        }
        let r_raw = f.cross(u0);
        if r_raw.length_squared() <= 1e-9 {
            return Err("[CHECK] build_super_face: forward and up must not be parallel".into());
        }
        let r = r_raw.normalize();
        let u = r.cross(f);
        let s = scale.max(1e-6);
        let pos = |x: f32, y: f32, z: f32| -> Vec3 {
            center + r * (x * s) + u * (y * s) + f * (z * s)
        };
        let defs: Vec<(&str, Option<&str>, (f32, f32, f32), (f32, f32, f32), bool)> = vec![
            ("super_face", None, (0.0, 0.55, -0.10), (0.0, 0.78, -0.10), false),
            ("jaw_master", Some("super_face"), (0.0, -0.40, -0.05), (0.0, -0.62, 0.0), false),
            ("chin", Some("jaw_master"), (0.0, -0.52, 0.32), (0.0, -0.72, 0.28), true),
            ("jaw.L", Some("jaw_master"), (-0.42, -0.22, -0.08), (-0.48, -0.38, 0.12), true),
            ("jaw.R", Some("jaw_master"), (0.42, -0.22, -0.08), (0.48, -0.38, 0.12), true),
            ("nose", Some("super_face"), (0.0, -0.02, 0.48), (0.0, -0.18, 0.54), true),
            ("brow_inner.L", Some("super_face"), (-0.12, 0.30, 0.42), (-0.22, 0.28, 0.45), true),
            ("brow_inner.R", Some("super_face"), (0.12, 0.30, 0.42), (0.22, 0.28, 0.45), true),
            ("brow_outer.L", Some("super_face"), (-0.30, 0.28, 0.40), (-0.42, 0.25, 0.36), true),
            ("brow_outer.R", Some("super_face"), (0.30, 0.28, 0.40), (0.42, 0.25, 0.36), true),
            ("eye.L", Some("super_face"), (-0.27, 0.10, 0.44), (-0.27, 0.19, 0.48), true),
            ("eye.R", Some("super_face"), (0.27, 0.10, 0.44), (0.27, 0.19, 0.48), true),
            ("cheek.L", Some("super_face"), (-0.40, -0.04, 0.30), (-0.48, -0.12, 0.34), true),
            ("cheek.R", Some("super_face"), (0.40, -0.04, 0.30), (0.48, -0.12, 0.34), true),
            ("mouth_corner.L", Some("super_face"), (-0.28, -0.30, 0.46), (-0.36, -0.28, 0.48), true),
            ("mouth_corner.R", Some("super_face"), (0.28, -0.30, 0.46), (0.36, -0.28, 0.48), true),
            ("lip_upper", Some("super_face"), (0.0, -0.22, 0.50), (0.0, -0.16, 0.54), true),
            ("lip_lower", Some("jaw_master"), (0.0, -0.40, 0.46), (0.0, -0.34, 0.50), true),
            ("tongue", Some("jaw_master"), (0.0, -0.36, 0.22), (0.0, -0.28, 0.48), true),
        ];
        let mut ids = Vec::with_capacity(defs.len());
        for (name, parent, (hx, hy, hz), (tx, ty, tz), deform) in defs {
            let mut b = RigBone::new(
                name,
                parent.map(|p| p.to_string()),
                pos(hx, hy, hz),
                pos(tx, ty, tz),
            );
            b.deform = deform;
            self.add_bone(b)?;
            ids.push(name.to_string());
        }
        Ok(ids)
    }

    pub fn evaluate_world_poses(&self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        let order = self.topo_order()?;
        let mut out: BTreeMap<String, BoneWorldPose> = BTreeMap::new();
        let mut lin_map: BTreeMap<String, Mat3> = BTreeMap::new();
        for id in &order {
            let b = &self.bones[id];
            let (mut eff_pos, mut eff_scale) = if self.rest_position {
                (Vec3::ZERO, Vec3::ONE)
            } else {
                (b.local_pos, b.scale)
            };
            if !self.rest_position {
                for i in 0..3 {
                    if b.lock_loc[i] {
                        eff_pos = match i {
                            0 => Vec3::new(0.0, eff_pos.y, eff_pos.z),
                            1 => Vec3::new(eff_pos.x, 0.0, eff_pos.z),
                            _ => Vec3::new(eff_pos.x, eff_pos.y, 0.0),
                        };
                    }
                    if b.lock_scale[i] {
                        eff_scale = match i {
                            0 => Vec3::new(1.0, eff_scale.y, eff_scale.z),
                            1 => Vec3::new(eff_scale.x, 1.0, eff_scale.z),
                            _ => Vec3::new(eff_scale.x, eff_scale.y, 1.0),
                        };
                    }
                }
            }
            let mut local_r = if self.rest_position {
                Quat::IDENTITY
            } else {
                b.local_rotation()
            };
            if !self.rest_position {
                if b.lock_rot_w {
                    local_r = Quat::IDENTITY;
                } else if b.lock_rot != [false; 3] {
                    let (mut ex, mut ey, mut ez) = local_r.to_euler(glam::EulerRot::XYZ);
                    if b.lock_rot[0] {
                        ex = 0.0;
                    }
                    if b.lock_rot[1] {
                        ey = 0.0;
                    }
                    if b.lock_rot[2] {
                        ez = 0.0;
                    }
                    local_r = Quat::from_euler(glam::EulerRot::XYZ, ex, ey, ez);
                }
            }
            let local_r = match b.limits {
                Some(lim) => lim.clamp_quat(local_r.normalize()),
                None => local_r.normalize(),
            };
            let (local_r, local_scale_mat) = if self.blender_rest_frame {
                let rest_q = b.rest_orientation();
                let rest_m = Mat3::from_quat(rest_q);
                (
                    (rest_q * local_r * rest_q.inverse()).normalize(),
                    rest_m * diag3(eff_scale) * rest_m.transpose(),
                )
            } else if b.roll.abs() > 1e-6 {
                let roll_q = Quat::from_axis_angle(b.rest_dir(), b.roll);
                let roll_m = Mat3::from_quat(roll_q);
                (
                    (roll_q * local_r * roll_q.inverse()).normalize(),
                    roll_m * diag3(eff_scale) * roll_m.transpose(),
                )
            } else {
                (local_r, diag3(eff_scale))
            };
            if self.blender_rest_frame {
                eff_pos = b.rest_orientation() * eff_pos;
            }
            let (world_head, world_rot, lin) =
                match b.parent.as_ref().and_then(|p| out.get(p).map(|pw| (p, pw))) {
                    Some((parent_id, pw)) => {
                        let parent_b = &self.bones[parent_id];
                        let parent_lin = lin_map[parent_id.as_str()];
                        let inherited = inherit_linear_part(parent_lin, b.inherit_scale);
                        let rest_offset = b.head - parent_b.head;
                        let offset_lin = if b.hinge
                            || (self.blender_rest_frame
                                && matches!(b.inherit_scale, InheritScaleMode::None))
                        {
                            parent_lin
                        } else {
                            inherited
                        };
                        let wh = if b.local_location && !self.rest_position {
                            pw.world_head + offset_lin * rest_offset + eff_pos
                        } else {
                            pw.world_head + offset_lin * (rest_offset + eff_pos)
                        };
                        let (wr, child_lin) = if b.hinge {
                            (
                                local_r,
                                Mat3::from_quat(local_r) * local_scale_mat,
                            )
                        } else {
                            (
                                (pw.world_rot * local_r).normalize(),
                                inherited
                                    * Mat3::from_quat(local_r)
                                    * local_scale_mat,
                            )
                        };
                        (wh, wr, child_lin)
                    }
                    None => {
                        let lin = Mat3::from_quat(local_r) * local_scale_mat;
                        (b.head + eff_pos, local_r, lin)
                    }
                };
            lin_map.insert(id.clone(), lin);
            let world_tail = world_head + lin * (b.tail - b.head);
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BoneWorldPose {
    pub world_head: Vec3,
    pub world_tail: Vec3,
    pub world_rot: Quat,
    pub skin_mat: Mat4,
}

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

pub fn bone_head_trajectory(
    frames: &[RigSkeleton],
    bone_id: &str,
) -> Result<Vec<Vec3>, String> {
    let mut out = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        let poses = frame.evaluate_world_poses()?;
        let pose = poses
            .get(bone_id)
            .ok_or_else(|| format!("[CHECK] motion path: frame {i} has no bone '{bone_id}'"))?;
        out.push(pose.world_head);
    }
    Ok(out)
}

pub fn motion_path_tangents(points: &[Vec3]) -> Vec<Vec3> {
    if points.len() < 2 {
        return vec![Vec3::ZERO; points.len()];
    }
    (0..points.len())
        .map(|i| {
            let a = points[i.saturating_sub(1)];
            let b = points[(i + 1).min(points.len() - 1)];
            (b - a).normalize_or_zero()
        })
        .collect()
}

pub fn resample_path_uniform(points: &[Vec3], spacing: f32) -> Vec<Vec3> {
    if points.len() < 2 || spacing <= 0.0 {
        return points.to_vec();
    }
    let mut total = 0.0f32;
    let mut cum = vec![0.0f32; points.len()];
    for i in 1..points.len() {
        total += (points[i] - points[i - 1]).length();
        cum[i] = total;
    }
    if total <= 1e-9 {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    let mut seg = 1usize;
    let mut d = spacing;
    while d < total {
        while seg < points.len() - 1 && cum[seg] < d {
            seg += 1;
        }
        let seg_len = (cum[seg] - cum[seg - 1]).max(1e-12);
        let u = ((d - cum[seg - 1]) / seg_len).clamp(0.0, 1.0);
        out.push(points[seg - 1].lerp(points[seg], u));
        d += spacing;
    }
    if let Some(&last) = points.last() {
        out.push(last);
    }
    out
}

pub fn parbone_world_transform(pose: &BoneWorldPose, follower_rest: Mat4) -> Mat4 {
    pose.skin_mat * follower_rest
}


#[cfg(test)]
#[path = "skeleton_tests.rs"]
mod tests;
