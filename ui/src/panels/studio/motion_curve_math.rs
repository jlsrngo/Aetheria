use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FcurveModifierKind {
    Noise,
    Cycles,
    Limits,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FcurveModifierSpec {
    pub kind: FcurveModifierKind,
    pub strength: f32,
    pub enabled: bool,
}
