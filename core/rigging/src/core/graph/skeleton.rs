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

/// Per-bone rotation channel mode (Blender `bPoseChannel.rotmode` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RotationMode {
    #[default]
    Quaternion,
    Euler(EulerOrder),
    AxisAngle,
}

/// Euler rotation order (Blender `eEulerRotationMode` subset).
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

/// Bone display type (Blender `eBone_DisplayType` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BoneDrawType {
    #[default]
    Octahedral,
    Stick,
    BBone,
    Envelope,
    Wire,
}

/// Typed per-bone custom property with UI/edit ranges (Blender bone custom
/// properties: value + min/max/soft defaults; kernel parity K-RIG1).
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

/// Custom bone display color (Blender `BoneColor`: theme preset index plus
/// custom normal/select/active colors; kernel parity K-RIG1). Preset
/// palette values are UI-theme data and are not reproduced here — custom
/// colors are stored verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoneColor {
    pub preset: u8,
    pub normal: [f32; 3],
    pub select: [f32; 3],
    pub active: [f32; 3],
}

/// A named bone selection set (Blender selection sets on the armature).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneSelectionSet {
    pub name: String,
    pub bones: BTreeSet<String>,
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
    /// Blender rest frame; see [`vec_roll_to_mat3`]). Folded into
    /// `evaluate_world_poses` by conjugating local pose rotation and scale
    /// around `rest_dir()` by `roll` (kernel parity K-RIG1 / RIG-01).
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
    /// Pose location is expressed in the bone's own frame rather than the
    /// parent frame during composition (Blender `BONE_LOCAL_LOCATION`).
    #[serde(default)]
    pub local_location: bool,
    /// Relative parenting edit flag (Blender `BONE_RELATIVE_PARENTING`).
    /// Stored data only: under this crate's identity-rest-frame pose
    /// convention it has no compositional effect (documented deviation).
    #[serde(default)]
    pub relative_parenting: bool,
    /// Rotation channel representation (Blender `rotmode`).
    #[serde(default)]
    pub rotation_mode: RotationMode,
    /// Euler channel (radians), synced from `local_rot` by
    /// [`RigBone::set_local_rotation`]; authoritative when
    /// `rotation_mode` is Euler.
    #[serde(default)]
    pub euler_rot: Vec3,
    /// Axis-angle channel axis (authoritative in AxisAngle mode).
    #[serde(default = "default_z_axis")]
    pub axis_angle_axis: Vec3,
    /// Axis-angle channel angle in radians.
    #[serde(default)]
    pub axis_angle_angle: f32,
    /// Per-bone typed custom properties.
    #[serde(default)]
    pub custom_props: BTreeMap<String, BoneCustomProp>,
    /// Transform channel locks (Blender pose channel locks).
    #[serde(default)]
    pub lock_loc: [bool; 3],
    #[serde(default)]
    pub lock_rot: [bool; 3],
    #[serde(default)]
    pub lock_scale: [bool; 3],
    /// Locks the quaternion W (rotation angle) channel.
    #[serde(default)]
    pub lock_rot_w: bool,
    /// Custom display color, when assigned.
    #[serde(default)]
    pub bone_color: Option<BoneColor>,
    /// Viewport display type.
    #[serde(default)]
    pub draw_type: BoneDrawType,
    /// Draw bone in front of the mesh (X-Ray).
    #[serde(default)]
    pub use_in_front: bool,
    /// Envelope radii/dist for envelope weighting (kernel K-RIG9/11 use).
    #[serde(default)]
    pub head_radius: f32,
    #[serde(default)]
    pub tail_radius: f32,
    #[serde(default)]
    pub envelope_dist: f32,
    /// Custom shape widget name (geometry kernel K-RIG20 builds these).
    #[serde(default)]
    pub custom_shape: Option<String>,
    /// Per-axis widget scale in bone space (kernel parity K-RIG20).
    #[serde(default = "default_one_vec3")]
    pub widget_scale: Vec3,
    /// Widget offset in bone space (kernel parity K-RIG20).
    #[serde(default)]
    pub widget_offset: Vec3,
    /// Bendy Bone settings; `None` or `segments <= 1` means a straight bone
    /// (kernel parity K-RIG2, see `super::bbone`).
    #[serde(default)]
    pub bbone: Option<super::bbone::BBoneSettings>,
    /// IK stretch factor 0..1: how much this bone elongates when the chain
    /// target is out of reach (Blender `ikstretch`, kernel parity K-RIG5).
    #[serde(default)]
    pub ik_stretch: f32,
    /// Per-axis IK rotation follow factors 0..1 (1 = fully follows the
    /// solver, 0 = holds the original rotation; Blender `ik_stiffness`
    /// semantics normalized to follow factors — see K-RIG5 solver notes).
    #[serde(default = "default_ik_stiffness")]
    pub ik_stiffness: [f32; 3],
    /// Per-axis IK rotation locks (solved Euler components revert to the
    /// pre-solve pose on locked axes).
    #[serde(default)]
    pub ik_lock: [bool; 3],
    /// IK-only angular limits in radians (separate from pose `limits`).
    #[serde(default)]
    pub ik_limit_min: Option<Vec3>,
    #[serde(default)]
    pub ik_limit_max: Option<Vec3>,
    /// Envelope weight multiplier for envelope-based skinning
    /// (Blender `Bone.weight`, kernel parity K-RIG9).
    #[serde(default = "default_one_f32")]
    pub envelope_weight: f32,
    /// Multiply vertex-group weights by envelope falloff for this bone
    /// (Blender `BONE_MULT_VG_ENV`).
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

    /// Resolved local pose rotation from the authoritative channel for
    /// `rotation_mode` (kernel parity K-RIG1).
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

    /// Sets the pose rotation from a quaternion, syncing the Euler and
    /// axis-angle channels (Euler synced in the bone's Euler order, XYZ
    /// when in Quaternion mode).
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

/// Bone name side (Blender `BLI_string_flip_side_name` tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoneSide {
    Left,
    Right,
}

fn is_name_sep(c: char) -> bool {
    matches!(c, '.' | ' ' | '-' | '_')
}

/// Detects the side token of a bone name (port of the token search in
/// Blender `BLI_string_flip_side_name`, `string_utils.cc` at the pin):
/// trailing separator+L/R, leading L/R+separator, or a `left`/`right`
/// word at either end (case-insensitive). Names shorter than 3 chars
/// never match.
pub fn side_of(name: &str) -> Option<BoneSide> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    // Trailing ".###" number extension is ignored for detection.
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

/// Flips the side token of a bone name (port of
/// `BLI_string_flip_side_name`): separator+L/R suffix or prefix, or a
/// `left`/`right` word at either end preserving case pattern
/// (lowercase → lowercase, ALLCAPS → ALLCAPS, else Capitalized).
/// `strip_number` drops a trailing `.###` extension. Returns `None`
/// when the name carries no side token.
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
    // Suffix separator + L/R.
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
    // Prefix L/R + separator.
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
    // left/right word at either end.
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

/// Removes any side token from a bone name (for auto-name suffixing):
/// strips a trailing/leading L/R token or left/right word, keeping
/// separators and any `.###` number handling like [`flip_side_name`]
/// with `strip_number = true`.
pub fn strip_side_token(name: &str) -> String {
    let Some(side) = side_of(name) else {
        return name.to_string();
    };
    let flipped = flip_side_name(name, true).unwrap_or_else(|| name.to_string());
    let _ = side;
    // Recompute by removing the token flip_side_name just identified:
    // easiest faithful route — remove the same token span again on the
    // flipped name via side detection on the flipped token.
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

/// Roll recalculation modes (Blender armature roll ops subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecalcRollMode {
    /// Align bone Z with the parent bone's direction.
    Tangent,
    ZPos,
    ZNeg,
    XPos,
    XNeg,
    /// Align Z with the given view direction.
    View(Vec3),
    /// Align Z toward the given cursor point.
    Cursor(Vec3),
}

/// Arbitrary DAG skeleton supporting any creature, character, vehicle, or mechanism.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSkeleton {
    pub bones: BTreeMap<String, RigBone>,
    /// Organizational bone collections (kernel parity K-RIG1 subset).
    #[serde(default)]
    pub collections: Vec<BoneCollection>,
    /// Named bone selection sets (kernel parity K-RIG1).
    #[serde(default)]
    pub selection_sets: Vec<BoneSelectionSet>,
    /// Rest-position display mode: pose evaluation uses rest channels
    /// (Blender armature `rest_position`).
    #[serde(default)]
    pub rest_position: bool,
    /// When true, `local_rot` and `scale` are evaluated in the Blender bone
    /// rest frame (`Y` = head→tail, `X/Z` = bend axes twisted by `roll`).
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

    /// Adds a bone selection set; returns its index. Names must be unique.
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

    /// Renames a bone and rewrites every reference (parents, collections,
    /// selection sets, B-Bone prev/next). Internal helper for naming ops.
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

    /// Auto-name bones by position along an axis (Blender
    /// `ARMATURE_OT_autoside_names`): strips any existing side token, then
    /// suffixes by the sign of the bone midpoint on `axis`
    /// (x: `.L`/`.R`, y: `.F`/`.B`, z: `.T`/`.B`). Bones centered on the
    /// axis plane are left unchanged. Returns the rename count.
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

    /// Full symmetrize (kernel parity K-RIG3): for every bone with a Left
    /// side token, creates the mirrored Right counterpart (name via
    /// [`flip_side_name`], head/tail mirrored across the axis plane through
    /// the origin, roll/B-Bone curve offsets sign-flipped per axis, limits
    /// mirrored, custom props/color/collections/selection sets carried
    /// over). Existing counterparts are skipped. Returns created count.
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
        // Name mapping first (two-pass): children created before their
        // mirrored parent still resolve to the mirrored parent's name.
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

    /// Recalculates bone rolls (kernel parity K-RIG3): aligns the bone
    /// frame's Z (or X for XPos/XNeg) with the mode direction, then stores
    /// the extracted roll. Tangent aligns Z with the parent bone direction.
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

    /// Flips local quaternions into the +W hemisphere (same rotation,
    /// shortest-path friendly). Returns the number flipped.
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

    /// Applies the current pose as the rest pose (kernel parity K-RIG3):
    /// selected bones (all when `selected` is `None`) get posed
    /// head/tail as their new rest geometry and zeroed pose channels.
    /// Returns the number of bones baked.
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

    /// Subdivides a bone into `cuts` segments along its rest axis
    /// (Blender Subdivide). The first segment keeps the original id's
    /// settings; children of the original bone reparent to the last segment.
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
        let last = ids.last().cloned().unwrap();
        for b in self.bones.values_mut() {
            if b.parent.as_deref() == Some(bone_id) && !ids.contains(&b.id) {
                b.parent = Some(last.clone());
            }
        }
        Ok(ids)
    }

    /// Extrudes a child bone from `bone_id`'s tail along its rest direction
    /// (Blender Extrude). Returns the new bone id.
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

    /// Swaps head/tail of a bone (Blender Switch Direction).
    pub fn switch_direction(&mut self, bone_id: &str) -> Result<(), String> {
        let b = self
            .bones
            .get_mut(bone_id)
            .ok_or_else(|| format!("[CHECK] switch_direction: bone '{bone_id}' does not exist"))?;
        std::mem::swap(&mut b.head, &mut b.tail);
        Ok(())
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

    /// Builds a canonical super_face facial bone hierarchy (kernel parity
    /// K-RIG17; Rigify-inspired subset — not a bone-for-bone Rigify clone):
    /// `super_face`/`jaw_master` controls (non-deform) with brow/eye/cheek/
    /// nose/mouth/lip/jaw/tongue deform bones placed anatomically around
    /// `center` using the `forward`/`up` basis scaled by `scale`.
    /// Returns created bone ids in creation order.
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
        // (name, parent, head(x,y,z), tail(x,y,z), deform) in basis coords:
        // x = right, y = up, z = forward.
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

    /// Evaluates world-space pose transforms `(world_head, world_rot, world_tail)` and
    /// skinning delta transforms `(delta_rot, delta_mat)` for every bone in topological order.
    pub fn evaluate_world_poses(&self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        let order = self.topo_order()?;
        let mut out: BTreeMap<String, BoneWorldPose> = BTreeMap::new();
        let mut lin_map: BTreeMap<String, Mat3> = BTreeMap::new();
        for id in &order {
            let b = &self.bones[id];
            // Rest-position display evaluates rest channels (kernel K-RIG1).
            let (mut eff_pos, mut eff_scale) = if self.rest_position {
                (Vec3::ZERO, Vec3::ONE)
            } else {
                (b.local_pos, b.scale)
            };
            if !self.rest_position {
                // Transform locks mask channels (Blender pose locks).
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
                    // W channel locked: rotation angle pinned to zero
                    // (documented simplification of Blender's W lock).
                    local_r = Quat::IDENTITY;
                } else if b.lock_rot != [false; 3] {
                    // Axis locks mask the XYZ Euler components (documented
                    // approximation for non-Euler rotation modes).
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
            // RIG-01: fold bone roll (or full Blender Y-bone-axis rest frame when
            // `blender_rest_frame` is enabled) into pose rotation & scale while
            // preserving identity rest-pose `skin_mat` when `local_r == IDENTITY`.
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
            // Pose scale + inherit-scale modes + hinge (kernel parity
            // K-RIG1). With unit scales, `Full` inheritance and no hinge
            // this reduces exactly to the historical rotation-only chain.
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
                        // Hinge bones still attach at the parent's moved head
                        // (full parent linear part moves the offset), but
                        // their rotation/scale chain starts fresh.
                        // In Blender rest-frame mode, `InheritScaleMode::None`
                        // also keeps the child head attached to the parent's
                        // scaled tail offset while discarding parent scale on
                        // the child's own basis.
                        let offset_lin = if b.hinge
                            || (self.blender_rest_frame
                                && matches!(b.inherit_scale, InheritScaleMode::None))
                        {
                            parent_lin
                        } else {
                            inherited
                        };
                        // Local-location bones add their pose translation in
                        // their own frame instead of the parent-rotated frame.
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

/// Bone-head trajectory across a sequence of frame skeletons
/// (kernel parity K-RIG22 motion paths).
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

/// Per-point tangents of a trajectory (central differences, ends clamped).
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

/// Uniform arc-length resampling of a path (keeps both endpoints).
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
    out.push(*points.last().unwrap());
    out
}

/// Object-to-bone (PARBONE) follower transform (kernel parity K-RIG1):
/// a rigid prop whose rest world matrix is `follower_rest` follows its bone
/// through the bone's rest→pose skinning delta (`Keep Transform` binding).
pub fn parbone_world_transform(pose: &BoneWorldPose, follower_rest: Mat4) -> Mat4 {
    pose.skin_mat * follower_rest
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

    #[test]
    fn rotation_modes_and_sync() {
        let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        // Euler mode authoritative.
        bone.rotation_mode = RotationMode::Euler(EulerOrder::XYZ);
        bone.euler_rot = Vec3::new(0.0, 0.0, std::f32::consts::FRAC_PI_2);
        let q = bone.local_rotation();
        assert!((q * Vec3::X - Vec3::Y).length() < 1e-6, "euler Z90 maps X to Y: {:?}", q * Vec3::X);
        // AxisAngle mode authoritative.
        bone.rotation_mode = RotationMode::AxisAngle;
        bone.axis_angle_axis = Vec3::X;
        bone.axis_angle_angle = std::f32::consts::FRAC_PI_2;
        let q = bone.local_rotation();
        assert!((q * Vec3::Y - Vec3::Z).length() < 1e-6, "axis-angle X90 maps Y to Z");
        // Setter syncs all channels.
        bone.rotation_mode = RotationMode::Quaternion;
        let src = Quat::from_axis_angle(Vec3::Z, 0.5);
        bone.set_local_rotation(src);
        assert!((bone.local_rot - src).length() < 1e-6);
        assert!((bone.euler_rot.z - 0.5).abs() < 1e-5);
        assert!((bone.axis_angle_axis - Vec3::Z).length() < 1e-5);
        assert!((bone.axis_angle_angle - 0.5).abs() < 1e-5);
    }

    #[test]
    fn locks_and_local_location_and_rest_position() {
        // lock_loc masks translation components.
        let mut skel = RigSkeleton::new();
        let mut root = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        root.local_pos = Vec3::new(1.0, 2.0, 3.0);
        root.lock_loc = [true, false, true];
        skel.add_bone(root).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        assert_eq!(poses["r"].world_head, Vec3::new(0.0, 2.0, 0.0));

        // lock_rot z zeroes Z euler component; lock_rot_w zeroes rotation.
        let mut skel = RigSkeleton::new();
        let mut b = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        b.local_rot = Quat::from_axis_angle(Vec3::Z, 0.8);
        b.lock_rot = [false, false, true];
        skel.add_bone(b.clone()).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(quat_angle(poses["r"].world_rot) < 1e-5, "lock_rot z must zero the spin");
        b.lock_rot = [false; 3];
        b.lock_rot_w = true;
        let mut skel2 = RigSkeleton::new();
        skel2.add_bone(b).unwrap();
        let poses2 = skel2.evaluate_world_poses().unwrap();
        assert!(quat_angle(poses2["r"].world_rot) < 1e-5, "lock_rot_w must zero rotation");

        // local_location: pose translation added in own frame.
        let build = |local_location: bool| {
            let mut skel = RigSkeleton::new();
            let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
            p.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
            let mut c =
                RigBone::new("c", Some("p".into()), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
            c.local_pos = Vec3::new(1.0, 0.0, 0.0);
            c.local_location = local_location;
            skel.add_bone(p).unwrap();
            skel.add_bone(c).unwrap();
            skel.evaluate_world_poses().unwrap()["c"].world_head
        };
        assert!((build(false) - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-5);
        assert!((build(true) - Vec3::new(0.0, 0.0, 0.0)).length() < 1e-5);

        // rest_position evaluates rest channels.
        let mut skel = RigSkeleton::new();
        let mut b = RigBone::new("r", None, Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 3.0, 3.0));
        b.local_pos = Vec3::new(5.0, 0.0, 0.0);
        b.local_rot = Quat::from_axis_angle(Vec3::X, 1.0);
        b.scale = Vec3::new(3.0, 3.0, 3.0);
        skel.add_bone(b).unwrap();
        skel.rest_position = true;
        let poses = skel.evaluate_world_poses().unwrap();
        assert_eq!(poses["r"].world_head, Vec3::new(1.0, 2.0, 3.0));
        assert!(quat_angle(poses["r"].world_rot) < 1e-6);
        assert_eq!(poses["r"].world_tail, Vec3::new(1.0, 3.0, 3.0));
    }

    #[test]
    fn custom_props_color_and_selection_sets() {
        let mut bone = RigBone::new("b", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        bone.custom_props.insert(
            "jaw_open".into(),
            BoneCustomProp::Float {
                value: 0.25,
                min: 0.0,
                max: 1.0,
                soft_min: 0.0,
                soft_max: 1.0,
                default: 0.0,
            },
        );
        bone.custom_props.insert(
            "mirror".into(),
            BoneCustomProp::Bool { value: true, default: false },
        );
        bone.bone_color = Some(BoneColor {
            preset: 0,
            normal: [0.5, 0.5, 0.5],
            select: [1.0, 0.6, 0.0],
            active: [1.0, 1.0, 0.2],
        });
        let json = serde_json::to_string(&bone).unwrap();
        let back: RigBone = serde_json::from_str(&json).unwrap();
        assert_eq!(back.custom_props.len(), 2);
        assert_eq!(back.bone_color.unwrap().select, [1.0, 0.6, 0.0]);
        assert_eq!(back.rotation_mode, RotationMode::Quaternion);
        assert_eq!(back.scale, Vec3::ONE);

        // Old JSON without the new fields still loads with defaults.
        let old_json = r#"{"id":"old","parent":null,"head":[0.0,0.0,0.0],"tail":[0.0,1.0,0.0],"local_pos":[0.0,0.0,0.0],"local_rot":[0.0,0.0,0.0,1.0],"limits":null}"#;
        let legacy: RigBone = serde_json::from_str(old_json).unwrap();
        assert!(legacy.deform && !legacy.hinge && !legacy.connected);
        assert_eq!(legacy.inherit_scale, InheritScaleMode::Full);
        assert_eq!(legacy.scale, Vec3::ONE);
        assert!(legacy.custom_props.is_empty());

        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        let set = skel.add_selection_set("Face").unwrap();
        skel.assign_bone_to_selection_set("a", set).unwrap();
        assert!(skel.selection_sets[set].bones.contains("a"));
        assert!(skel.add_selection_set("Face").is_err());
        assert!(skel.assign_bone_to_selection_set("a", 99).is_err());
    }

    #[test]
    fn side_name_flip_and_autoside() {
        assert_eq!(side_of("hand.L"), Some(BoneSide::Left));
        assert_eq!(side_of("hand_R"), Some(BoneSide::Right));
        assert_eq!(side_of("hand"), None);
        assert_eq!(side_of("handl"), None);
        assert_eq!(flip_side_name("hand.L", true).as_deref(), Some("hand.R"));
        assert_eq!(flip_side_name("hand_r", true).as_deref(), Some("hand_l"));
        assert_eq!(flip_side_name("L_hand", true).as_deref(), Some("R_hand"));
        assert_eq!(flip_side_name("handLeft", true).as_deref(), Some("handRight"));
        assert_eq!(flip_side_name("RightHand", true).as_deref(), Some("LeftHand"));
        assert_eq!(flip_side_name("handRIGHT", true).as_deref(), Some("handLEFT"));
        assert_eq!(flip_side_name("hand", true), None);
        assert_eq!(flip_side_name("hand.L.001", true).as_deref(), Some("hand.R"));
        assert_eq!(flip_side_name("hand.L.001", false).as_deref(), Some("hand.R.001"));

        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("arm", None, Vec3::new(-2.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new("leg", None, Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new("spine", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        let renamed = skel.auto_name_by_axis('x').unwrap();
        assert_eq!(renamed, 2);
        assert!(skel.bones.contains_key("arm.L"));
        assert!(skel.bones.contains_key("leg.R"));
        assert!(skel.bones.contains_key("spine"), "center bones unchanged");
        assert!(skel.auto_name_by_axis('q').is_err());
    }

    #[test]
    fn symmetrize_and_rest_pose_and_roll_recalc() {
        let mut skel = RigSkeleton::new();
        let mut upper = RigBone::new(
            "upper.L",
            None,
            Vec3::new(-0.5, 0.0, 0.0),
            Vec3::new(-1.5, 0.0, 0.0),
        );
        upper.roll = 0.3;
        upper.limits = Some(JointLimits {
            min_rad: Vec3::new(-1.0, -0.5, -0.2),
            max_rad: Vec3::new(1.0, 0.5, 0.2),
        });
        let mut fore = RigBone::new(
            "fore.L",
            Some("upper.L".into()),
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::new(-2.5, 0.0, 0.0),
        );
        fore.bbone = Some(super::super::bbone::BBoneSettings {
            segments: 4,
            curve_in_x: 0.4,
            ..Default::default()
        });
        skel.add_bone(upper).unwrap();
        skel.add_bone(fore).unwrap();
        let coll = skel.add_collection("Arms").unwrap();
        skel.assign_bone_to_collection("fore.L", coll).unwrap();

        let created = skel.symmetrize_skeleton('x').unwrap();
        assert_eq!(created, 2);
        let upper_r = &skel.bones["upper.R"];
        assert_eq!(upper_r.head, Vec3::new(0.5, 0.0, 0.0));
        assert!((upper_r.roll + 0.3).abs() < 1e-6, "x-mirror flips roll sign: {}", upper_r.roll);
        let lim = upper_r.limits.unwrap();
        assert_eq!(lim.min_rad.y, -0.5);
        assert_eq!(lim.max_rad.y, 0.5);
        let fore_r = &skel.bones["fore.R"];
        assert_eq!(fore_r.parent.as_deref(), Some("upper.R"));
        assert_eq!(fore_r.bbone.as_ref().unwrap().curve_in_x, -0.4);
        assert!(skel.collections[coll].bones.contains("fore.R"));
        // Idempotent: second symmetrize creates nothing.
        assert_eq!(skel.symmetrize_skeleton('x').unwrap(), 0);

        // Recalculate roll: bone along +Y with ZPos keeps roll 0 (Z already +Z);
        // bone along +X with ZPos gains a roll whose frame Z is world +Z.
        let mut skel2 = RigSkeleton::new();
        skel2.add_bone(RigBone::new("b", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        let n = skel2.recalculate_roll(RecalcRollMode::ZPos);
        assert_eq!(n, 1);
        let b = &skel2.bones["b"];
        let frame = vec_roll_to_mat3(Vec3::X, b.roll);
        assert!((frame.z_axis - Vec3::Z).length() < 1e-5, "ZPos frame Z: {:?}", frame.z_axis);

        // flip_quaternions: w<0 becomes w>0 with identical rotation.
        let mut skel3 = RigSkeleton::new();
        let mut fb = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        fb.local_rot = Quat::from_axis_angle(Vec3::Z, 4.0);
        assert!(fb.local_rot.w < 0.0);
        skel3.add_bone(fb).unwrap();
        assert_eq!(skel3.flip_quaternions(), 1);
        let q = skel3.bones["r"].local_rot;
        assert!(q.w > 0.0);
        assert!((q * Vec3::X - Quat::from_axis_angle(Vec3::Z, 4.0) * Vec3::X).length() < 1e-6);

        // Apply pose as rest: posed heads/tails become rest, channels zeroed,
        // re-evaluation reproduces the same world heads.
        let mut skel4 = RigSkeleton::new();
        let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        p.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        skel4.add_bone(p).unwrap();
        let before = skel4.evaluate_world_poses().unwrap()["p"].world_tail;
        assert_eq!(skel4.apply_pose_as_rest_pose(None).unwrap(), 1);
        let bone = &skel4.bones["p"];
        assert_eq!(bone.tail, before);
        assert_eq!(bone.local_pos, Vec3::ZERO);
        let after = skel4.evaluate_world_poses().unwrap()["p"].world_tail;
        assert!((after - before).length() < 1e-6);

        // Subdivide / extrude / switch_direction basics.
        let mut skel5 = RigSkeleton::new();
        skel5.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)))
            .unwrap();
        let ids = skel5.subdivide_bone("a", 2).unwrap();
        assert_eq!(ids, vec!["a".to_string(), "a_1".to_string()]);
        assert_eq!(skel5.bones["a"].tail, Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(skel5.bones["a_1"].parent.as_deref(), Some("a"));
        skel5.extrude_bone("a_1", "tip").unwrap();
        assert_eq!(skel5.bones["tip"].head, Vec3::new(0.0, 2.0, 0.0));
        skel5.switch_direction("tip").unwrap();
        assert_eq!(skel5.bones["tip"].head, Vec3::new(0.0, 3.0, 0.0));
        assert!(skel5.subdivide_bone("a", 1).is_err());
    }

    #[test]
    fn parbone_follower_follows_skin_delta() {
        let mut skel = RigSkeleton::new();
        let mut b = RigBone::new("r", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        b.local_rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        skel.add_bone(b).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let follower_rest = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0));
        let world = parbone_world_transform(&poses["r"], follower_rest);
        let moved = world.transform_point3(Vec3::ZERO);
        assert!((moved - Vec3::new(0.0, 5.0, 0.0)).length() < 1e-5, "prop at {moved:?}");
    }

    #[test]
    fn rig01_roll_folds_into_fk_matching_blender() {
        // Blender 5.3.1 probe: parent (0,0,0)->(0,0,1) roll=90deg, child (0,0,1)->(0,0,2) roll=45deg,
        // local_rot_x = 90deg on parent -> child tail reaches (2.0, 0.0, 0.0).
        let mut skel = RigSkeleton::new();
        let mut p = RigBone::new("p", None, Vec3::ZERO, Vec3::Z);
        p.roll = std::f32::consts::FRAC_PI_2;
        p.local_rot = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let mut c = RigBone::new("c", Some("p".into()), Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
        c.roll = std::f32::consts::FRAC_PI_4;
        skel.add_bone(p).unwrap();
        skel.add_bone(c).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let tail = poses["c"].world_tail;
        assert!(
            (tail - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-5,
            "RIG-01 roll=90deg + local_rot_x=90deg must bend to +X (2,0,0) like Blender 5.3.1: {tail:?}"
        );

        // Exact Blender 5.3.1 chained probe with blender_rest_frame = true:
        // parent (0,0,0)->(0,0,1) roll=45deg, rot_x=60deg; child (0,0,1)->(0,0,2) roll=-30deg, rot_z=30deg
        // -> child tail = [0.8804, -1.0635, 1.3513].
        let mut skel_b = RigSkeleton::new();
        skel_b.blender_rest_frame = true;
        let mut pb = RigBone::new("p", None, Vec3::ZERO, Vec3::Z);
        pb.roll = 45f32.to_radians();
        pb.local_rot = Quat::from_rotation_x(60f32.to_radians());
        let mut cb = RigBone::new("c", Some("p".into()), Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
        cb.roll = (-30f32).to_radians();
        cb.local_rot = Quat::from_rotation_z(30f32.to_radians());
        skel_b.add_bone(pb).unwrap();
        skel_b.add_bone(cb).unwrap();
        let tail_b = skel_b.evaluate_world_poses().unwrap()["c"].world_tail;
        assert!(
            (tail_b - Vec3::new(0.8804, -1.0635, 1.3513)).length() < 1e-3,
            "blender_rest_frame chain must match Blender 5.3.1 [0.8804, -1.0635, 1.3513]: {tail_b:?}"
        );
    }
}
