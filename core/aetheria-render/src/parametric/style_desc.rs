//! Descriptive Style System (Part 11/19): maps semantic material slots
//! (`wall`, `roof`, `trim`, `metal`, `foliage`, `road`) to cel-shaded surface attributes.

use crate::schema::{derive_cel_shadow, parse_hex_rgba};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescriptiveStyleSpec {
    #[serde(default)]
    pub palette_slots: BTreeMap<String, String>,
    #[serde(default = "default_outline")]
    pub outline_width: f32,
    #[serde(default = "default_rim")]
    pub rim_strength: f32,
    #[serde(default)]
    pub wear_amount: f32,
    #[serde(default)]
    pub cel_shade_shift: f32,
}

fn default_outline() -> f32 {
    0.004
}

fn default_rim() -> f32 {
    0.16
}

impl Default for DescriptiveStyleSpec {
    fn default() -> Self {
        Self {
            palette_slots: BTreeMap::new(),
            outline_width: default_outline(),
            rim_strength: default_rim(),
            wear_amount: 0.0,
            cel_shade_shift: 0.0,
        }
    }
}

impl DescriptiveStyleSpec {
    pub fn resolve_slot_colors(&self, slot: &str, fallback: [f32; 4]) -> ([f32; 4], [f32; 4]) {
        let mut base = self
            .palette_slots
            .get(slot)
            .map(|hex| parse_hex_rgba(hex, fallback))
            .unwrap_or(fallback);
        let wear = self.wear_amount.clamp(0.0, 0.5);
        if wear > 0.0 {
            for c in &mut base[..3] {
                *c = (*c * (1.0 - wear * 0.25)).clamp(0.0, 1.0);
            }
        }
        (base, derive_cel_shadow(base))
    }
}
