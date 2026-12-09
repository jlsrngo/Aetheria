//! Data-driven character style table (`character_style.json`) for lookdev material shading.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacePlacementSpec {
    pub y_min_frac: f32,
    pub y_max_frac: f32,
    pub x_half_frac: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRatiosSpec {
    pub head_jaw_max: f32,
    pub hand_head_min: f32,
    pub hand_head_max: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialShadeSpec {
    pub shade_l: f32,
    pub shade_chroma: f32,
    pub shade_hue_deg: f32,
    pub shift: f32,
    pub toony: f32,
    pub rim_strength: f32,
    pub rim_power: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterStyleEntry {
    pub light_dir: [f32; 3],
    pub bg: [f32; 4],
    pub face_placement: FacePlacementSpec,
    pub target_ratios: TargetRatiosSpec,
    pub materials: BTreeMap<String, MaterialShadeSpec>,
}

#[derive(Debug, Clone, Deserialize)]
struct CharacterStyleTable {
    styles: BTreeMap<String, CharacterStyleEntry>,
}

fn load_table() -> &'static CharacterStyleTable {
    static TABLE: OnceLock<CharacterStyleTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("character_style.json"))
            .expect("embedded character_style.json must be valid")
    })
}

pub fn resolve_style_entry(style: Option<&str>) -> Result<&'static CharacterStyleEntry, String> {
    let t = load_table();
    let Some(raw) = style.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return t
            .styles
            .get("chibi")
            .ok_or_else(|| "[CHECK] embedded character_style.json missing default entry".to_string());
    };
    let key = raw.to_ascii_lowercase();
    t.styles.get(&key).ok_or_else(|| {
        let valid: Vec<&str> = t.styles.keys().map(|k| k.as_str()).collect();
        format!("[CHECK] Unknown character style '{raw}' (valid: {valid:?})")
    })
}
