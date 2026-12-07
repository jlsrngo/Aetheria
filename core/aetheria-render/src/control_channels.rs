//! Data-driven semantic channel registry (`control_channels.json`) for `ControlRigPose`
//! and stateless `ChannelMotion` authoring (Prompt 22 M1, Gerbang K4).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const EMBEDDED_CHANNELS_JSON: &str = include_str!("../control_channels.json");

const VALID_UNITS: &[&str] = &["deg", "norm", "m", "scale"];
const VALID_GROUPS: &[&str] = &[
    "root", "torso", "head", "armL", "armR", "legL", "legR", "clavicle", "squash",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelAnchor {
    pub v: f32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDef {
    pub id: String,
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    #[serde(default)]
    pub wrap: bool,
    pub group: String,
    #[serde(default)]
    pub doc: String,
    pub anchors: Vec<ChannelAnchor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlChannels {
    pub version: u32,
    pub channels: Vec<ChannelDef>,
    #[serde(default)]
    pub discrete_channels: Vec<String>,
    #[serde(skip)]
    id_to_index: HashMap<String, usize>,
}

impl ControlChannels {
    pub fn load_embedded() -> &'static Self {
        static CACHE: OnceLock<ControlChannels> = OnceLock::new();
        CACHE.get_or_init(|| {
            Self::from_json_str(EMBEDDED_CHANNELS_JSON)
                .expect("embedded control_channels.json must be valid")
        })
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let mut parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[PERIKSA] JSON control_channels tidak valid: {e}"))?;
        parsed.validate_and_index()?;
        Ok(parsed)
    }

    pub fn validate_and_index(&mut self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] controlChannels.version={} tidak didukung (nilai valid: [1])",
                self.version
            ));
        }
        if self.channels.is_empty() {
            return Err("[PERIKSA] controlChannels.channels tidak boleh kosong".to_string());
        }
        let mut seen = HashSet::new();
        let mut map = HashMap::with_capacity(self.channels.len());
        for (idx, ch) in self.channels.iter().enumerate() {
            let pfx = format!("channels[{idx}]");
            let id = ch.id.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                return Err(format!("[PERIKSA] {pfx}.id '{}' kosong atau ganda", ch.id));
            }
            if !VALID_UNITS.contains(&ch.unit.as_str()) {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{}') unit '{}' tidak valid (nilai valid: [{}])",
                    id,
                    ch.unit,
                    VALID_UNITS.join(", ")
                ));
            }
            if !VALID_GROUPS.contains(&ch.group.as_str()) {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{}') group '{}' tidak valid (nilai valid: [{}])",
                    id,
                    ch.group,
                    VALID_GROUPS.join(", ")
                ));
            }
            if !ch.min.is_finite() || !ch.max.is_finite() || !ch.default.is_finite() {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{id}') min/max/default harus finite"
                ));
            }
            if ch.min >= ch.max {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{id}') min ({}) harus < max ({})",
                    ch.min, ch.max
                ));
            }
            if ch.default < ch.min - 1e-6 || ch.default > ch.max + 1e-6 {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{id}') default ({}) di luar [{}, {}]",
                    ch.default, ch.min, ch.max
                ));
            }
            if ch.anchors.len() < 2 {
                return Err(format!(
                    "[PERIKSA] {pfx} ('{id}') butuh >= 2 jangkar nilai (dapat {})",
                    ch.anchors.len()
                ));
            }
            for (ai, anc) in ch.anchors.iter().enumerate() {
                if !anc.v.is_finite() || anc.v < ch.min - 1e-5 || anc.v > ch.max + 1e-5 {
                    return Err(format!(
                        "[PERIKSA] {pfx}.anchors[{ai}].v ({}) untuk '{id}' di luar [{}, {}]",
                        anc.v, ch.min, ch.max
                    ));
                }
                if anc.label.trim().is_empty() {
                    return Err(format!(
                        "[PERIKSA] {pfx}.anchors[{ai}].label untuk '{id}' kosong"
                    ));
                }
            }
            map.insert(id.to_string(), idx);
        }
        self.id_to_index = map;
        Ok(())
    }

    pub fn index_of(&self, id: &str) -> Result<usize, String> {
        let key = id.trim();
        if let Some(&idx) = self.id_to_index.get(key) {
            return Ok(idx);
        }
        let valid: Vec<&str> = self
            .channels
            .iter()
            .map(|c| c.id.as_str())
            .take(20)
            .collect();
        Err(format!(
            "[PERIKSA] Kanal '{}' tidak dikenal (20 dari {} nilai valid: [{}])",
            id,
            self.channels.len(),
            valid.join(", ")
        ))
    }

    pub fn get(&self, idx: usize) -> Option<&ChannelDef> {
        self.channels.get(idx)
    }

    pub fn ids(&self) -> Vec<&str> {
        self.channels.iter().map(|c| c.id.as_str()).collect()
    }

    pub fn is_discrete(&self, id: &str) -> bool {
        self.discrete_channels
            .iter()
            .any(|d| d.eq_ignore_ascii_case(id.trim()))
    }

    pub fn ranges_map(&self) -> HashMap<String, [f32; 2]> {
        self.channels
            .iter()
            .map(|c| (c.id.clone(), [c.min, c.max]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_rig::{ControlRigPose, CHANNEL_ACCESSOR_IDS};

    #[test]
    fn k4_a_and_d_registry_matches_solver_ids_and_anchors_in_range() {
        let reg = ControlChannels::load_embedded();
        assert_eq!(reg.channels.len(), CHANNEL_ACCESSOR_IDS.len());
        for (idx, &solver_id) in CHANNEL_ACCESSOR_IDS.iter().enumerate() {
            assert_eq!(
                reg.channels[idx].id, solver_id,
                "K4(a) mismatch at index {idx}: registry='{}' vs solver='{solver_id}'",
                reg.channels[idx].id
            );
            assert_eq!(reg.index_of(solver_id).unwrap(), idx);
            assert!(reg.channels[idx].anchors.len() >= 2);
            assert!(!reg.channels[idx].unit.is_empty());
        }
        // Unknown channel must fail loudly with [PERIKSA] + list
        let err = reg.index_of("wingFlapAngle").unwrap_err();
        assert!(err.contains("[PERIKSA]"));
        assert!(err.contains("turnYawDeg"));
    }

    #[test]
    fn k4_c_changing_max_in_json_changes_sanitized_without_editing_rust() {
        let mut alt_val: serde_json::Value = serde_json::from_str(EMBEDDED_CHANNELS_JSON).unwrap();
        let channels = alt_val["channels"].as_array_mut().unwrap();
        let head_yaw = channels
            .iter_mut()
            .find(|c| c["id"] == "headYaw")
            .expect("headYaw entry");
        head_yaw["max"] = serde_json::json!(25.0);
        head_yaw["anchors"] = serde_json::json!([
            { "v": -65.0, "label": "Left" },
            { "v": 0.0, "label": "Center" },
            { "v": 25.0, "label": "Right" }
        ]);
        let alt_reg = ControlChannels::from_json_str(&alt_val.to_string()).expect("valid alt reg");

        let mut pose = ControlRigPose::default();
        pose.head_yaw = 50.0;
        assert!((pose.sanitized().head_yaw - 50.0).abs() < 1e-6);
        assert!((pose.sanitize_with_registry(&alt_reg).head_yaw - 25.0).abs() < 1e-6);
    }

    #[test]
    fn k4_rejects_invalid_registry_inputs_loudly() {
        let bad = r#"{ "version": 1, "channels": [{ "id": "x", "unit": "bogus", "min": 0, "max": 1, "default": 0, "group": "root", "anchors": [{"v":0,"a":1,"label":"a"},{"v":1,"label":"b"}] }] }"#;
        assert!(ControlChannels::from_json_str(bad)
            .unwrap_err()
            .contains("[PERIKSA]"));
    }

    #[test]
    fn k4_catalog_meta_control_rig_ranges_match_registry() {
        let reg = ControlChannels::load_embedded();
        let meta = crate::catalog_meta::CatalogMeta::load_embedded();
        assert!(!meta.control_rig_ranges.is_empty());
        for (id, bounds) in &meta.control_rig_ranges {
            let ri = reg
                .index_of(id)
                .expect("catalog_meta range key exists in registry");
            let ch = reg.get(ri).expect("valid channel");
            assert!(
                (bounds[0] - ch.min).abs() < 1e-5 && (bounds[1] - ch.max).abs() < 1e-5,
                "catalog_meta range drift for '{id}': meta={bounds:?} vs registry=[{}, {}]",
                ch.min,
                ch.max
            );
        }
    }

    #[test]
    fn k4_control_channels_match_aetheria_motion_registry() {
        let rig_reg = ControlChannels::load_embedded();
        let universal = motion_core::ChannelRegistry::with_builtin_domains();
        for ch in &rig_reg.channels {
            let meta = universal.get(&ch.id).unwrap_or_else(|| {
                panic!(
                    "Channel '{}' missing in motion_core::ChannelRegistry",
                    ch.id
                )
            });
            assert!((meta.min - ch.min).abs() < 1e-5, "min drift on {}", ch.id);
            assert!((meta.max - ch.max).abs() < 1e-5, "max drift on {}", ch.id);
            assert!(
                (meta.default - ch.default).abs() < 1e-5,
                "default drift on {}",
                ch.id
            );
            assert_eq!(meta.wrap, ch.wrap, "wrap drift on {}", ch.id);
        }
    }
}
