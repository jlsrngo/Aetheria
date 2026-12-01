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
}
