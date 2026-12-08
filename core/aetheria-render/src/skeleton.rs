//! 22-bone right-handed 3D character skeleton (`+Y` up, `+Z` forward, `Y = 0` ground)
//! with FK world transforms and integrated 2-Bone IK + Ground Lock for legs and arms.

use crate::ik::{apply_ground_lock, rotation_from_limb_axis, solve_two_bone_ik};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const BONE_COUNT: usize = 22;

#[repr(usize)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum BoneId {
    Root = 0,
    Pelvis = 1,
    SpineLower = 2,
    SpineUpper = 3,
    Neck = 4,
    Head = 5,
    ClavicleL = 6,
    UpperArmL = 7,
    ForeArmL = 8,
    HandL = 9,
    ClavicleR = 10,
    UpperArmR = 11,
    ForeArmR = 12,
    HandR = 13,
    ThighL = 14,
    ShinL = 15,
    FootL = 16,
    ToeL = 17,
    ThighR = 18,
    ShinR = 19,
    FootR = 20,
    ToeR = 21,
}

impl BoneId {
    pub const ALL: [BoneId; BONE_COUNT] = [
        BoneId::Root,
        BoneId::Pelvis,
        BoneId::SpineLower,
        BoneId::SpineUpper,
        BoneId::Neck,
        BoneId::Head,
        BoneId::ClavicleL,
        BoneId::UpperArmL,
        BoneId::ForeArmL,
        BoneId::HandL,
        BoneId::ClavicleR,
        BoneId::UpperArmR,
        BoneId::ForeArmR,
        BoneId::HandR,
        BoneId::ThighL,
        BoneId::ShinL,
        BoneId::FootL,
        BoneId::ToeL,
        BoneId::ThighR,
        BoneId::ShinR,
        BoneId::FootR,
        BoneId::ToeR,
    ];

    pub fn idx(self) -> usize {
        self as usize
    }

    pub fn parent(self) -> Option<BoneId> {
        match self {
            BoneId::Root => None,
            BoneId::Pelvis => Some(BoneId::Root),
            BoneId::SpineLower => Some(BoneId::Pelvis),
            BoneId::SpineUpper => Some(BoneId::SpineLower),
            BoneId::Neck => Some(BoneId::SpineUpper),
            BoneId::Head => Some(BoneId::Neck),
            BoneId::ClavicleL => Some(BoneId::SpineUpper),
            BoneId::UpperArmL => Some(BoneId::ClavicleL),
            BoneId::ForeArmL => Some(BoneId::UpperArmL),
            BoneId::HandL => Some(BoneId::ForeArmL),
            BoneId::ClavicleR => Some(BoneId::SpineUpper),
            BoneId::UpperArmR => Some(BoneId::ClavicleR),
            BoneId::ForeArmR => Some(BoneId::UpperArmR),
            BoneId::HandR => Some(BoneId::ForeArmR),
            BoneId::ThighL => Some(BoneId::Pelvis),
            BoneId::ShinL => Some(BoneId::ThighL),
            BoneId::FootL => Some(BoneId::ShinL),
            BoneId::ToeL => Some(BoneId::FootL),
            BoneId::ThighR => Some(BoneId::Pelvis),
            BoneId::ShinR => Some(BoneId::ThighR),
            BoneId::FootR => Some(BoneId::ShinR),
            BoneId::ToeR => Some(BoneId::FootR),
        }
    }

    /// True if bone belongs to the upper-body override mask (SpineUpper, arms, neck, head).
    pub fn is_upper_body(self) -> bool {
        matches!(
            self,
            BoneId::SpineUpper
                | BoneId::Neck
                | BoneId::Head
                | BoneId::ClavicleL
                | BoneId::UpperArmL
                | BoneId::ForeArmL
                | BoneId::HandL
                | BoneId::ClavicleR
                | BoneId::UpperArmR
                | BoneId::ForeArmR
                | BoneId::HandR
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            BoneId::Root => "Root",
            BoneId::Pelvis => "Pelvis",
            BoneId::SpineLower => "SpineLower",
            BoneId::SpineUpper => "SpineUpper",
            BoneId::Neck => "Neck",
            BoneId::Head => "Head",
            BoneId::ClavicleL => "ClavicleL",
            BoneId::UpperArmL => "UpperArmL",
            BoneId::ForeArmL => "ForeArmL",
            BoneId::HandL => "HandL",
            BoneId::ClavicleR => "ClavicleR",
            BoneId::UpperArmR => "UpperArmR",
            BoneId::ForeArmR => "ForeArmR",
            BoneId::HandR => "HandR",
            BoneId::ThighL => "ThighL",
            BoneId::ShinL => "ShinL",
            BoneId::FootL => "FootL",
            BoneId::ToeL => "ToeL",
            BoneId::ThighR => "ThighR",
            BoneId::ShinR => "ShinR",
            BoneId::FootR => "FootR",
            BoneId::ToeR => "ToeR",
        }
    }

    pub fn from_name(raw: &str) -> Option<BoneId> {
        let norm = raw
            .trim()
            .to_ascii_lowercase()
            .replace(['_', '-', '.', ' '], "");
        match norm.as_str() {
            "root" => Some(BoneId::Root),
            "pelvis" | "hips" => Some(BoneId::Pelvis),
            "spinelower" | "spine" => Some(BoneId::SpineLower),
            "spineupper" | "chest" | "torso" => Some(BoneId::SpineUpper),
            "neck" => Some(BoneId::Neck),
            "head" => Some(BoneId::Head),
            "claviclel" | "shoulderl" => Some(BoneId::ClavicleL),
            "upperarml" | "arml" => Some(BoneId::UpperArmL),
            "forearml" | "elbowl" => Some(BoneId::ForeArmL),
            "handl" | "wristl" => Some(BoneId::HandL),
            "clavicler" | "shoulderr" => Some(BoneId::ClavicleR),
            "upperarmr" | "armr" => Some(BoneId::UpperArmR),
            "forearmr" | "elbowr" => Some(BoneId::ForeArmR),
            "handr" | "wristr" => Some(BoneId::HandR),
            "thighl" | "hipl" => Some(BoneId::ThighL),
            "shinl" | "kneel" => Some(BoneId::ShinL),
            "footl" | "anklel" => Some(BoneId::FootL),
            "toel" => Some(BoneId::ToeL),
            "thighr" | "hipr" => Some(BoneId::ThighR),
            "shinr" | "kneer" => Some(BoneId::ShinR),
            "footr" | "ankler" => Some(BoneId::FootR),
            "toer" => Some(BoneId::ToeR),
            _ => None,
        }
    }
}

/// Proportions of a 3D-stickman / Ghibli Chibi character in meters.
#[derive(Debug, Clone, Copy)]
pub struct RigProportions {
    pub pelvis_height: f32,
    pub hip_half_width: f32,
    pub thigh_len: f32,
    pub shin_len: f32,
    pub ankle_height: f32,
    pub foot_len: f32,
    pub spine_lower_len: f32,
    pub spine_upper_len: f32,
    pub neck_len: f32,
    pub head_radius: f32,
    pub shoulder_half_width: f32,
    pub upper_arm_len: f32,
    pub fore_arm_len: f32,
}

impl Default for RigProportions {
    fn default() -> Self {
        Self {
            pelvis_height: 0.568,
            hip_half_width: 0.095,
            thigh_len: 0.265,
            shin_len: 0.265,
            ankle_height: 0.055,
            foot_len: 0.145,
            spine_lower_len: 0.16,
            spine_upper_len: 0.21,
            neck_len: 0.06,
            head_radius: 0.235,
            shoulder_half_width: 0.154,
            upper_arm_len: 0.215,
            fore_arm_len: 0.205,
        }
    }
}

/// Continuous, data-driven proportional overrides for [`RigProportions`].
/// Allows driving any skeleton scale, head-to-body ratio, or individual bone length
/// directly from specification data without fixed preset profiles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigProportionsOverride {
    #[serde(default, alias = "height_m")]
    pub height_m: Option<f32>,
    #[serde(default, alias = "head_to_body")]
    pub head_to_body: Option<f32>,
    #[serde(default, alias = "pelvis_height")]
    pub pelvis_height: Option<f32>,
    #[serde(default, alias = "hip_half_width")]
    pub hip_half_width: Option<f32>,
    #[serde(default, alias = "thigh_len")]
    pub thigh_len: Option<f32>,
    #[serde(default, alias = "shin_len")]
    pub shin_len: Option<f32>,
    #[serde(default, alias = "ankle_height")]
    pub ankle_height: Option<f32>,
    #[serde(default, alias = "foot_len")]
    pub foot_len: Option<f32>,
    #[serde(default, alias = "spine_lower_len")]
    pub spine_lower_len: Option<f32>,
    #[serde(default, alias = "spine_upper_len")]
    pub spine_upper_len: Option<f32>,
    #[serde(default, alias = "neck_len")]
    pub neck_len: Option<f32>,
    #[serde(default, alias = "head_radius")]
    pub head_radius: Option<f32>,
    #[serde(default, alias = "shoulder_half_width")]
    pub shoulder_half_width: Option<f32>,
    #[serde(default, alias = "upper_arm_len")]
    pub upper_arm_len: Option<f32>,
    #[serde(default, alias = "fore_arm_len")]
    pub fore_arm_len: Option<f32>,
}

impl RigProportions {
    /// Derives continuous skeleton proportions purely from height and head-to-body ratio.
    pub fn from_continuous(height_m: f32, head_to_body: f32) -> Self {
        let h = height_m.clamp(0.45, 2.8);
        let ratio = head_to_body.clamp(2.2, 8.5);
        let head_h = h / ratio;
        let head_radius = (head_h * 0.50).clamp(0.06, 0.35);
        let body_h = (h - head_h).max(0.25);
        let is_compact = ratio < 3.4;
        let leg_frac = if is_compact { 0.45 } else { 0.51 };
        let pelvis_height = body_h * leg_frac;
        let ankle_height = (pelvis_height * 0.085).clamp(0.03, 0.11);
        let leg_span = (pelvis_height - ankle_height).max(0.12);
        let thigh_len = leg_span * 0.505;
        let shin_len = leg_span * 0.495;
        let torso_span = (body_h - pelvis_height).max(0.14);
        let spine_lower_len = torso_span * 0.38;
        let spine_upper_len = torso_span * 0.48;
        let neck_len = (torso_span * 0.14).clamp(0.03, 0.12);
        let shoulder_half_width = (body_h * 0.145).clamp(0.09, 0.30);
        let hip_half_width = (shoulder_half_width * 0.62).clamp(0.06, 0.22);
        let arm_span = torso_span * 1.08;
        Self {
            pelvis_height,
            hip_half_width,
            thigh_len,
            shin_len,
            ankle_height,
            foot_len: (head_radius * 1.15).clamp(0.09, 0.26),
            spine_lower_len,
            spine_upper_len,
            neck_len,
            head_radius,
            shoulder_half_width,
            upper_arm_len: arm_span * 0.52,
            fore_arm_len: arm_span * 0.48,
        }
    }

    /// Applies continuous data-driven [`RigProportionsOverride`] fields on top of `self`.
    pub fn with_override(self, ov: &RigProportionsOverride) -> Self {
        let mut out = if ov.height_m.is_some() || ov.head_to_body.is_some() {
            let cur_h = self.pelvis_height
                + self.spine_lower_len
                + self.spine_upper_len
                + self.neck_len
                + self.head_radius * 2.0;
            let cur_ratio = (cur_h / (self.head_radius * 2.0).max(0.05)).clamp(2.2, 8.5);
            Self::from_continuous(
                ov.height_m.unwrap_or(cur_h),
                ov.head_to_body.unwrap_or(cur_ratio),
            )
        } else {
            self
        };
        if let Some(v) = ov.pelvis_height.filter(|v| v.is_finite() && *v > 0.05) {
            out.pelvis_height = v;
        }
        if let Some(v) = ov.hip_half_width.filter(|v| v.is_finite() && *v > 0.02) {
            out.hip_half_width = v;
        }
        if let Some(v) = ov.thigh_len.filter(|v| v.is_finite() && *v > 0.04) {
            out.thigh_len = v;
        }
        if let Some(v) = ov.shin_len.filter(|v| v.is_finite() && *v > 0.04) {
            out.shin_len = v;
        }
        if let Some(v) = ov.ankle_height.filter(|v| v.is_finite() && *v > 0.01) {
            out.ankle_height = v;
        }
        if let Some(v) = ov.foot_len.filter(|v| v.is_finite() && *v > 0.03) {
            out.foot_len = v;
        }
        if let Some(v) = ov.spine_lower_len.filter(|v| v.is_finite() && *v > 0.03) {
            out.spine_lower_len = v;
        }
        if let Some(v) = ov.spine_upper_len.filter(|v| v.is_finite() && *v > 0.03) {
            out.spine_upper_len = v;
        }
        if let Some(v) = ov.neck_len.filter(|v| v.is_finite() && *v > 0.01) {
            out.neck_len = v;
        }
        if let Some(v) = ov.head_radius.filter(|v| v.is_finite() && *v > 0.03) {
            out.head_radius = v;
        }
        if let Some(v) = ov.shoulder_half_width.filter(|v| v.is_finite() && *v > 0.04) {
            out.shoulder_half_width = v;
        }
        if let Some(v) = ov.upper_arm_len.filter(|v| v.is_finite() && *v > 0.04) {
            out.upper_arm_len = v;
        }
        if let Some(v) = ov.fore_arm_len.filter(|v| v.is_finite() && *v > 0.04) {
            out.fore_arm_len = v;
        }
        out
    }

    /// 6.5-head stylized Anime Hero proportions (like Aria: athletic long legs, slim waist,
    /// refined head scale ~1.66 m tall) for action/fantasy/anime characters.
    pub fn anime_hero() -> Self {
        Self {
            pelvis_height: 0.845,
            hip_half_width: 0.105,
            thigh_len: 0.400,
            shin_len: 0.395,
            ankle_height: 0.068,
            foot_len: 0.185,
            spine_lower_len: 0.195,
            spine_upper_len: 0.245,
            neck_len: 0.075,
            head_radius: 0.145,
            shoulder_half_width: 0.185,
            upper_arm_len: 0.275,
            fore_arm_len: 0.255,
        }
    }

    /// Selects proportions from actor preset or explicit override (`"anime"` / `"hero"` vs `"chibi"`).
    pub fn for_preset(preset: &str, override_kind: Option<&str>) -> Self {
        let pick = override_kind
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        match pick.as_deref() {
            Some("anime" | "hero" | "tall" | "human") => return Self::anime_hero(),
            Some("chibi" | "stickman") => return Self::default(),
            _ => {}
        }
        match preset.trim().to_ascii_lowercase().as_str() {
            "aria" | "hero" | "anime_hero" => Self::anime_hero(),
            _ => Self::default(),
        }
    }

    pub fn local_bind_offset(&self, bone: BoneId) -> Vec3 {
        match bone {
            BoneId::Root => Vec3::ZERO,
            BoneId::Pelvis => Vec3::new(0.0, self.pelvis_height, 0.0),
            BoneId::SpineLower => Vec3::new(0.0, 0.04, 0.0),
            BoneId::SpineUpper => Vec3::new(0.0, self.spine_lower_len, 0.0),
            BoneId::Neck => Vec3::new(0.0, self.spine_upper_len, 0.0),
            BoneId::Head => Vec3::new(0.0, self.neck_len + self.head_radius * 0.85, 0.0),
            BoneId::ClavicleL => Vec3::new(
                -self.shoulder_half_width * 0.45,
                self.spine_upper_len * 0.84,
                0.0,
            ),
            BoneId::UpperArmL => Vec3::new(-self.shoulder_half_width * 0.55, 0.0, 0.0),
            BoneId::ForeArmL => Vec3::new(0.0, -self.upper_arm_len, 0.0),
            BoneId::HandL => Vec3::new(0.0, -self.fore_arm_len, 0.0),
            BoneId::ClavicleR => Vec3::new(
                self.shoulder_half_width * 0.45,
                self.spine_upper_len * 0.84,
                0.0,
            ),
            BoneId::UpperArmR => Vec3::new(self.shoulder_half_width * 0.55, 0.0, 0.0),
            BoneId::ForeArmR => Vec3::new(0.0, -self.upper_arm_len, 0.0),
            BoneId::HandR => Vec3::new(0.0, -self.fore_arm_len, 0.0),
            BoneId::ThighL => Vec3::new(-self.hip_half_width, 0.0, 0.0),
            BoneId::ShinL => Vec3::new(0.0, -self.thigh_len, 0.0),
            BoneId::FootL => Vec3::new(0.0, -self.shin_len, 0.0),
            BoneId::ToeL => Vec3::new(0.0, -0.02, self.foot_len * 0.65),
            BoneId::ThighR => Vec3::new(self.hip_half_width, 0.0, 0.0),
            BoneId::ShinR => Vec3::new(0.0, -self.thigh_len, 0.0),
            BoneId::FootR => Vec3::new(0.0, -self.shin_len, 0.0),
            BoneId::ToeR => Vec3::new(0.0, -0.02, self.foot_len * 0.65),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FootIkTarget {
    pub world_pos: Vec3,
    pub ground_locked: bool,
    pub foot_yaw_rad: f32,
    pub foot_pitch_rad: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct HandIkTarget {
    pub world_pos: Vec3,
    pub pole_dir: Vec3,
}

#[derive(Debug, Clone)]
pub struct SkeletonPose {
    pub root_pos: Vec3,
    pub root_yaw_rad: f32,
    pub pelvis_offset: Vec3,
    /// Volume-preserving cartoon/anime squash & stretch `(sx, sy, sz)` applied to torso & head.
    pub squash_stretch: Vec3,
    pub local_rot: [Quat; BONE_COUNT],
    pub foot_ik_l: Option<FootIkTarget>,
    pub foot_ik_r: Option<FootIkTarget>,
    pub hand_ik_l: Option<HandIkTarget>,
    pub hand_ik_r: Option<HandIkTarget>,
}

impl Default for SkeletonPose {
    fn default() -> Self {
        Self {
            root_pos: Vec3::ZERO,
            root_yaw_rad: 0.0,
            pelvis_offset: Vec3::ZERO,
            squash_stretch: Vec3::ONE,
            local_rot: [Quat::IDENTITY; BONE_COUNT],
            foot_ik_l: None,
            foot_ik_r: None,
            hand_ik_l: None,
            hand_ik_r: None,
        }
    }
}

impl SkeletonPose {
    pub fn set_rot(&mut self, bone: BoneId, rot: Quat) {
        self.local_rot[bone.idx()] = rot;
    }

    pub fn set_euler(&mut self, bone: BoneId, pitch_x: f32, yaw_y: f32, roll_z: f32) {
        self.local_rot[bone.idx()] = Quat::from_euler(glam::EulerRot::YXZ, yaw_y, pitch_x, roll_z);
    }

    /// Blends an upper-body override pose on top of `self` with weight `w` (`0..=1`).
    pub fn blend_upper(&mut self, upper: &SkeletonPose, w: f32) {
        let w = w.clamp(0.0, 1.0);
        if w <= 1e-4 {
            return;
        }
        for bone in BoneId::ALL {
            if bone.is_upper_body() {
                let i = bone.idx();
                self.local_rot[i] = self.local_rot[i].slerp(upper.local_rot[i], w);
            }
        }
        if w > 0.5 {
            if upper.hand_ik_l.is_some() {
                self.hand_ik_l = upper.hand_ik_l;
            }
            if upper.hand_ik_r.is_some() {
                self.hand_ik_r = upper.hand_ik_r;
            }
        }
    }

    /// Smoothly crossfades EVERY bone, pelvis offset, and active IK foot/hand target between `self`
    /// and `other` with weight `w` (`0..=1`), eliminating hard pose snaps across timeline beats.
    pub fn blend_full(&self, other: &SkeletonPose, w: f32) -> SkeletonPose {
        let w = w.clamp(0.0, 1.0);
        if w <= 1e-4 {
            return self.clone();
        }
        if w >= 1.0 - 1e-4 {
            return other.clone();
        }
        let mut local_rot = [Quat::IDENTITY; BONE_COUNT];
        for i in 0..BONE_COUNT {
            local_rot[i] = self.local_rot[i].slerp(other.local_rot[i], w);
        }
        let blend_foot = |a: Option<FootIkTarget>,
                          b: Option<FootIkTarget>|
         -> Option<FootIkTarget> {
            match (a, b) {
                (Some(fa), Some(fb)) => Some(FootIkTarget {
                    world_pos: fa.world_pos.lerp(fb.world_pos, w),
                    ground_locked: fa.ground_locked
                        && fb.ground_locked
                        && fa.world_pos.distance(fb.world_pos) < 0.006,
                    foot_yaw_rad: fa.foot_yaw_rad + (fb.foot_yaw_rad - fa.foot_yaw_rad) * w,
                    foot_pitch_rad: fa.foot_pitch_rad + (fb.foot_pitch_rad - fa.foot_pitch_rad) * w,
                }),
                (Some(fa), None) => {
                    if w < 0.5 {
                        Some(fa)
                    } else {
                        None
                    }
                }
                (None, Some(fb)) => {
                    if w >= 0.5 {
                        Some(fb)
                    } else {
                        None
                    }
                }
                (None, None) => None,
            }
        };
        let blend_hand =
            |a: Option<HandIkTarget>, b: Option<HandIkTarget>| -> Option<HandIkTarget> {
                match (a, b) {
                    (Some(ha), Some(hb)) => Some(HandIkTarget {
                        world_pos: ha.world_pos.lerp(hb.world_pos, w),
                        pole_dir: ha.pole_dir.lerp(hb.pole_dir, w).normalize_or_zero(),
                    }),
                    (Some(ha), None) => {
                        if w < 0.5 {
                            Some(ha)
                        } else {
                            None
                        }
                    }
                    (None, Some(hb)) => {
                        if w >= 0.5 {
                            Some(hb)
                        } else {
                            None
                        }
                    }
                    (None, None) => None,
                }
            };

        SkeletonPose {
            root_pos: other.root_pos,
            root_yaw_rad: other.root_yaw_rad,
            pelvis_offset: self.pelvis_offset.lerp(other.pelvis_offset, w),
            squash_stretch: self.squash_stretch.lerp(other.squash_stretch, w),
            local_rot,
            foot_ik_l: blend_foot(self.foot_ik_l, other.foot_ik_l),
            foot_ik_r: blend_foot(self.foot_ik_r, other.foot_ik_r),
            hand_ik_l: blend_hand(self.hand_ik_l, other.hand_ik_l),
            hand_ik_r: blend_hand(self.hand_ik_r, other.hand_ik_r),
        }
    }

    /// Layers `additive_pose`'s delta relative to `setup_pose` on top of `self` by `weight`,
    /// preserving base pose limbs untouched where the additive clip equals `setup_pose`.
    pub fn add_additive_delta(
        &self,
        setup_pose: &SkeletonPose,
        additive_pose: &SkeletonPose,
        weight: f32,
    ) -> SkeletonPose {
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-4 {
            return self.clone();
        }
        let mut out = self.clone();
        for i in 0..BONE_COUNT {
            let mut dq = setup_pose.local_rot[i].conjugate() * additive_pose.local_rot[i];
            if dq.w < 0.0 {
                dq = -dq;
            }
            let weighted_dq = Quat::IDENTITY.slerp(dq, w);
            out.local_rot[i] = (out.local_rot[i] * weighted_dq).normalize();
        }
        out.pelvis_offset += (additive_pose.pelvis_offset - setup_pose.pelvis_offset) * w;
        out.squash_stretch += (additive_pose.squash_stretch - setup_pose.squash_stretch) * w;
        out
    }
}

#[derive(Debug, Clone)]
pub struct WorldSkeleton {
    pub props: RigProportions,
    pub world_pos: [Vec3; BONE_COUNT],
    pub world_rot: [Quat; BONE_COUNT],
    pub squash_stretch: Vec3,
    pub scale: f32,
}

impl WorldSkeleton {
    pub fn solve(pose: &SkeletonPose, props: RigProportions, scale: f32) -> Self {
        let scale = scale.max(0.2);

        // 1. Authoritative Forward Kinematics pass delegated to `rig_core::evaluate_indexed_fk`
        //    (Target Architecture Rule 4/11: single authoritative rigging evaluator).
        let mut parents = [None; BONE_COUNT];
        let mut local_offsets = [Vec3::ZERO; BONE_COUNT];
        for bone in BoneId::ALL {
            let i = bone.idx();
            parents[i] = bone.parent().map(BoneId::idx);
            let mut off = props.local_bind_offset(bone) * scale;
            if bone == BoneId::Pelvis {
                off += pose.pelvis_offset * scale;
            }
            local_offsets[i] = off;
        }
        let (fk_pos, fk_rot) = rig_core::evaluate_indexed_fk(
            &parents,
            &local_offsets,
            &pose.local_rot,
            pose.root_pos,
            Quat::from_rotation_y(pose.root_yaw_rad),
        );
        let mut world_pos = [Vec3::ZERO; BONE_COUNT];
        let mut world_rot = [Quat::IDENTITY; BONE_COUNT];
        world_pos.copy_from_slice(&fk_pos);
        world_rot.copy_from_slice(&fk_rot);

        // Character forward direction in world space for knee/elbow pole vectors
        let char_fwd = (Quat::from_rotation_y(pose.root_yaw_rad) * Vec3::Z).normalize();
        let l1_leg = props.thigh_len * scale;
        let l2_leg = props.shin_len * scale;
        let ankle_h = props.ankle_height * scale;

        // 2. Analytic 2-Bone IK + Ground Lock for Left & Right Legs
        for (thigh, shin, foot, toe, target_opt, side_sign) in [
            (
                BoneId::ThighL,
                BoneId::ShinL,
                BoneId::FootL,
                BoneId::ToeL,
                pose.foot_ik_l,
                -1.0f32,
            ),
            (
                BoneId::ThighR,
                BoneId::ShinR,
                BoneId::FootR,
                BoneId::ToeR,
                pose.foot_ik_r,
                1.0f32,
            ),
        ] {
            if let Some(ik_t) = target_opt {
                let hip = world_pos[thigh.idx()];
                let locked_target =
                    apply_ground_lock(ik_t.world_pos, 0.0, ankle_h, ik_t.ground_locked);
                let side_out =
                    (Quat::from_rotation_y(pose.root_yaw_rad) * Vec3::X) * (0.08 * side_sign);
                let pole = (char_fwd + side_out).normalize();
                let res = solve_two_bone_ik(hip, locked_target, l1_leg, l2_leg, pole);

                world_rot[thigh.idx()] = res.upper_rot;
                world_pos[shin.idx()] = res.mid_pos;
                world_rot[shin.idx()] = res.lower_rot;
                world_pos[foot.idx()] = res.end_pos;
                let foot_rot = Quat::from_rotation_y(ik_t.foot_yaw_rad)
                    * Quat::from_rotation_x(ik_t.foot_pitch_rad);
                world_rot[foot.idx()] = foot_rot;
                world_pos[toe.idx()] =
                    res.end_pos + foot_rot * (props.local_bind_offset(toe) * scale);
                world_rot[toe.idx()] = foot_rot;
            }
        }

        // 3. Optional 2-Bone IK for Left & Right Arms
        let l1_arm = props.upper_arm_len * scale;
        let l2_arm = props.fore_arm_len * scale;
        for (uarm, farm, hand, target_opt) in [
            (
                BoneId::UpperArmL,
                BoneId::ForeArmL,
                BoneId::HandL,
                pose.hand_ik_l,
            ),
            (
                BoneId::UpperArmR,
                BoneId::ForeArmR,
                BoneId::HandR,
                pose.hand_ik_r,
            ),
        ] {
            if let Some(hik) = target_opt {
                let sh = world_pos[uarm.idx()];
                let res = solve_two_bone_ik(sh, hik.world_pos, l1_arm, l2_arm, hik.pole_dir);
                world_rot[uarm.idx()] = res.upper_rot;
                world_pos[farm.idx()] = res.mid_pos;
                world_rot[farm.idx()] = res.lower_rot;
                world_pos[hand.idx()] = res.end_pos;
                world_rot[hand.idx()] = res.lower_rot;
            }
        }

        Self {
            props,
            world_pos,
            world_rot,
            squash_stretch: pose.squash_stretch,
            scale,
        }
    }

    pub fn bone_pos(&self, bone: BoneId) -> Vec3 {
        self.world_pos[bone.idx()]
    }

    pub fn bone_rot(&self, bone: BoneId) -> Quat {
        self.world_rot[bone.idx()]
    }

    /// Builds a model matrix aligning a `+Y` unit segment from `p0` to `p1`.
    pub fn segment_matrix(p0: Vec3, p1: Vec3, hint_z: Vec3, radius_scale: f32) -> Mat4 {
        let diff = p1 - p0;
        let len = diff.length().max(0.001);
        let rot = rotation_from_limb_axis(diff / len, hint_z, false);
        Mat4::from_scale_rotation_translation(Vec3::new(radius_scale, len, radius_scale), rot, p0)
    }
}
