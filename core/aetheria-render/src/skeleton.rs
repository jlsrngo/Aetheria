//! Standard VRM humanoid bone tag enum (`BoneId`) for glTF/VRM metadata inspection
//! and optional proportion override metadata (`RigProportionsOverride`) for `StylePackSpec`.
//!
//! All actual skeleton evaluation, FK/IK, skinning, and deformation belong exclusively to
//! BoneDry / `rig-core` (never duplicated here).

use serde::{Deserialize, Serialize};

pub const BONE_COUNT: usize = 22;

#[repr(usize)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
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
    pub fn idx(self) -> usize {
        self as usize
    }
}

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
