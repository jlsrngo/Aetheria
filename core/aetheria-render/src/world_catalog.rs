//! Data-driven Style Pack (`aetheria.style/v1`) catalog & workspace-isolated resolver.

use crate::schema::NprV3Settings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const STYLE_SCHEMA_V1: &str = "aetheria.style/v1";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleFaceSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_width_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_height_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_ink_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lash_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brow_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_curve: Option<f32>,
}

impl StyleFaceSpec {
    pub fn to_face_look(&self) -> crate::face_atlas::FaceLook {
        let mut look = crate::face_atlas::FaceLook {
            eye_width_frac: self.eye_width_frac,
            eye_height_frac: self.eye_height_frac,
            iris_ratio: self.iris_ratio,
            iris_hex: self.iris_hex.clone().or_else(|| self.iris_color.clone()),
            highlight_count: self.highlight_count,
            highlight_size: self.highlight_size,
            lid_ink_hex: self.lid_ink_hex.clone(),
            lid_weight: self.lid_weight,
            lash_weight: self.lash_weight,
            blush_radius: self.blush_radius,
            blush_strength: self.blush_strength,
            blush_hex: self.blush_hex.clone(),
            brow_weight: self.brow_weight,
            mouth_width: self.mouth_width,
            mouth_curve: self.mouth_curve,
        };
        if let Some(ref style_name) = self.eye_style {
            let preset = crate::face_atlas::resolve_face_preset_look(style_name);
            look.merge_missing(&preset);
        }
        look
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(ref hex) = self.iris_color {
            crate::schema::parse_strict_hex_rgb(hex)?;
        }
        self.to_face_look().validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StylePackSpec {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub render_profile: Option<String>,
    #[serde(default)]
    pub painterly_strength: Option<f32>,
    #[serde(default)]
    pub npr_v3_settings: Option<NprV3Settings>,
    #[serde(default)]
    pub stage_preset: Option<String>,
    #[serde(default)]
    pub palette: BTreeMap<String, String>,
    #[serde(default)]
    pub face_style: Option<StyleFaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proportions_override: Option<crate::skeleton::RigProportionsOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_style: Option<String>,
}

impl StylePackSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema.trim() != STYLE_SCHEMA_V1 {
            return Err(format!(
                "[CHECK] style.schema must be '{STYLE_SCHEMA_V1}' (got '{}')",
                self.schema
            ));
        }
        if let Some(ps) = self.painterly_strength {
            if !ps.is_finite() || !(0.0..=1.0).contains(&ps) {
                return Err(format!(
                    "[CHECK] style.painterlyStrength={ps} must be in 0..=1"
                ));
            }
        }
        if let Some(ref s) = self.npr_v3_settings {
            s.validate()?;
        }
        if let Some(ref fs) = self.face_style {
            fs.validate()?;
        }
        if let Some(ref po) = self.proportions_override {
            if let Some(htb) = po.head_to_body {
                if !htb.is_finite() || !(1.5..=12.0).contains(&htb) {
                    return Err(format!(
                        "[CHECK] style.proportionsOverride.headToBody={htb} must be in 1.5..=12.0"
                    ));
                }
            }
            if let Some(hm) = po.height_m {
                if !hm.is_finite() || !(0.2..=4.0).contains(&hm) {
                    return Err(format!(
                        "[CHECK] style.proportionsOverride.heightM={hm} must be in 0.2..=4.0"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StylePackCatalog {
    pub version: u32,
    pub styles: Vec<StylePackSpec>,
}

impl StylePackCatalog {
    pub fn load_embedded() -> Self {
        Self::from_json_str(include_str!("../assets/style_packs.json"))
            .expect("embedded style_packs.json valid")
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] invalid style_packs.json: {e}"))?;
        if parsed.version != 1 {
            return Err("[CHECK] style_packs.json version must be 1".into());
        }
        for s in &parsed.styles {
            s.validate()?;
        }
        Ok(parsed)
    }

    pub fn find(&self, id: &str) -> Option<&StylePackSpec> {
        let low = id.trim();
        self.styles.iter().find(|s| s.id.eq_ignore_ascii_case(low))
    }
}

fn resolve_isolated_style_file(project_root: Option<&Path>, rel: &str) -> Result<PathBuf, String> {
    let root = project_root.ok_or_else(|| {
        format!("[CHECK] StylePack path '{rel}' requires an isolated workspace project_root")
    })?;
    let rel_path = Path::new(rel);
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(format!(
            "[CHECK] StylePack path traversal blocked: '{rel}'"
        ));
    }
    let canon_root = std::fs::canonicalize(root)
        .map_err(|e| format!("[CHECK] Invalid workspace root: {e}"))?;
    let joined = canon_root.join(rel_path);
    let canon = std::fs::canonicalize(&joined)
        .map_err(|e| format!("[CHECK] Failed to locate style '{rel}': {e}"))?;
    if !canon.starts_with(&canon_root) {
        return Err(format!(
            "[CHECK] StylePack path escapes workspace root: '{rel}'"
        ));
    }
    Ok(canon)
}

pub fn resolve_style_pack(
    id_or_path: &str,
    project_root: Option<&Path>,
) -> Result<StylePackSpec, String> {
    let trimmed = id_or_path.trim();
    if trimmed.ends_with(".style.json") || trimmed.ends_with(".json") {
        let path = resolve_isolated_style_file(project_root, trimmed)?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("[CHECK] Failed to read style '{trimmed}': {e}"))?;
        let pack: StylePackSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("[CHECK] Invalid style JSON '{trimmed}': {e}"))?;
        pack.validate()?;
        return Ok(pack);
    }
    let cat = StylePackCatalog::load_embedded();
    if let Some(found) = cat.find(trimmed) {
        return Ok(found.clone());
    }
    let valid: Vec<String> = cat.styles.iter().map(|s| s.id.clone()).collect();
    Err(format!(
        "[CHECK] Unknown style '{trimmed}' (valid: {:?})",
        valid
    ))
}
