//! Data-driven engine metadata catalog (`assets/catalog_meta.json`) replacing hardcoded
//! stage, action, fcurve, bone, and control-rig range arrays in `rig_studio` and `rig_bridge`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const EMBEDDED_META_JSON: &str = include_str!("../assets/catalog_meta.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageMetaEntry {
    pub id: String,
    pub label: String,
    #[serde(default = "default_clear_color")]
    pub clear_color: [f32; 4],
    #[serde(default = "default_light_dir")]
    pub light_dir: [f32; 3],
    #[serde(default = "default_ground_color")]
    pub ground_color: [f32; 4],
    #[serde(default)]
    pub has_walkway: bool,
    #[serde(default = "default_true")]
    pub has_backdrop: bool,
    #[serde(default)]
    pub is_sunset: bool,
}

fn default_clear_color() -> [f32; 4] {
    [0.82, 0.91, 0.96, 1.0]
}
fn default_light_dir() -> [f32; 3] {
    [0.58, 0.84, 0.60]
}
fn default_ground_color() -> [f32; 4] {
    [0.72, 0.80, 0.61, 1.0]
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogMeta {
    pub version: u32,
    pub stages: Vec<StageMetaEntry>,
    pub actions_base: Vec<String>,
    pub actions_upper: Vec<String>,
    pub fcurve_presets: Vec<String>,
    pub bones: Vec<String>,
    pub control_rig_ranges: HashMap<String, [f32; 2]>,
}

impl CatalogMeta {
    pub fn load_embedded() -> &'static Self {
        static CACHE: OnceLock<CatalogMeta> = OnceLock::new();
        CACHE.get_or_init(|| {
            serde_json::from_str(EMBEDDED_META_JSON)
                .expect("embedded assets/catalog_meta.json must be valid JSON")
        })
    }

    pub fn stage_ids(&self) -> Vec<String> {
        self.stages.iter().map(|s| s.id.clone()).collect()
    }

    pub fn find_stage(&self, id: &str) -> Result<&StageMetaEntry, String> {
        let key = id.trim().to_ascii_lowercase();
        self.stages
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(&key))
            .ok_or_else(|| {
                format!(
                    "[PERIKSA] stage.preset '{}' tidak dikenal (nilai valid: [{}])",
                    id,
                    self.stage_ids().join(", ")
                )
            })
    }
}
