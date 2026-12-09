//! Data-driven Lookdev Style Packs (`aetheria.style/v1`) and Facial Lookdev (`FaceLook`).
//!
//! Owned by `aetheria-engine/src/engine/` (not `aetheria-render`), feeding Material Core baking
//! and `UnifiedScene` visual style settings.

use aetheria_render::render_settings::{parse_strict_hex_rgb, NprV3Settings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub const STYLE_SCHEMA_V1: &str = "aetheria.style/v1";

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

/// Continuous, data-driven facial styling parameters wired into Material Core baking.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FaceLook {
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

fn parse_hex_u8(hex: &str) -> Result<[u8; 3], String> {
    let rgb = parse_strict_hex_rgb(hex)?;
    Ok([
        (rgb[0] * 255.0).round() as u8,
        (rgb[1] * 255.0).round() as u8,
        (rgb[2] * 255.0).round() as u8,
    ])
}

impl FaceLook {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        let check_range = |name: &str, v: Option<f32>, lo: f32, hi: f32| -> Result<(), String> {
            if let Some(val) = v {
                if !val.is_finite() || !(lo..=hi).contains(&val) {
                    return Err(format!(
                        "[CHECK] face_look.{name}={val} must be in {lo}..={hi}"
                    ));
                }
            }
            Ok(())
        };
        check_range("eyeWidthFrac", self.eye_width_frac, 0.015, 0.25)?;
        check_range("eyeHeightFrac", self.eye_height_frac, 0.010, 0.25)?;
        check_range("irisRatio", self.iris_ratio, 0.20, 0.98)?;
        check_range("highlightSize", self.highlight_size, 0.20, 2.50)?;
        check_range("lidWeight", self.lid_weight, 0.10, 4.0)?;
        check_range("lashWeight", self.lash_weight, 0.0, 4.0)?;
        check_range("blushRadius", self.blush_radius, 0.01, 0.25)?;
        check_range("blushStrength", self.blush_strength, 0.0, 1.0)?;
        check_range("browWeight", self.brow_weight, 0.10, 4.0)?;
        check_range("mouthWidth", self.mouth_width, 0.20, 2.50)?;
        check_range("mouthCurve", self.mouth_curve, -1.5, 1.5)?;
        if let Some(hc) = self.highlight_count {
            if hc > 3 {
                return Err(format!(
                    "[CHECK] face_look.highlightCount={hc} must be in 0..=3"
                ));
            }
        }
        if let Some(ref h) = self.iris_hex {
            parse_hex_u8(h)?;
        }
        if let Some(ref h) = self.lid_ink_hex {
            parse_hex_u8(h)?;
        }
        if let Some(ref h) = self.blush_hex {
            parse_hex_u8(h)?;
        }
        Ok(())
    }

    pub fn merge_missing(&mut self, fallback: &FaceLook) {
        if self.eye_width_frac.is_none() {
            self.eye_width_frac = fallback.eye_width_frac;
        }
        if self.eye_height_frac.is_none() {
            self.eye_height_frac = fallback.eye_height_frac;
        }
        if self.iris_ratio.is_none() {
            self.iris_ratio = fallback.iris_ratio;
        }
        if self.iris_hex.is_none() {
            self.iris_hex = fallback.iris_hex.clone();
        }
        if self.highlight_count.is_none() {
            self.highlight_count = fallback.highlight_count;
        }
        if self.highlight_size.is_none() {
            self.highlight_size = fallback.highlight_size;
        }
        if self.lid_ink_hex.is_none() {
            self.lid_ink_hex = fallback.lid_ink_hex.clone();
        }
        if self.lid_weight.is_none() {
            self.lid_weight = fallback.lid_weight;
        }
        if self.lash_weight.is_none() {
            self.lash_weight = fallback.lash_weight;
        }
        if self.blush_radius.is_none() {
            self.blush_radius = fallback.blush_radius;
        }
        if self.blush_strength.is_none() {
            self.blush_strength = fallback.blush_strength;
        }
        if self.blush_hex.is_none() {
            self.blush_hex = fallback.blush_hex.clone();
        }
        if self.brow_weight.is_none() {
            self.brow_weight = fallback.brow_weight;
        }
        if self.mouth_width.is_none() {
            self.mouth_width = fallback.mouth_width;
        }
        if self.mouth_curve.is_none() {
            self.mouth_curve = fallback.mouth_curve;
        }
    }

    pub fn parsed_iris_u8(&self) -> Option<[u8; 3]> {
        self.iris_hex.as_deref().and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn parsed_lid_ink_u8(&self) -> Option<[u8; 3]> {
        self.lid_ink_hex
            .as_deref()
            .and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn parsed_blush_u8(&self) -> Option<[u8; 3]> {
        self.blush_hex.as_deref().and_then(|h| parse_hex_u8(h).ok())
    }

    pub fn hash_into<H: Hasher>(&self, h: &mut H) {
        let q = |v: Option<f32>| v.map(|x| (x * 1000.0).round() as i32);
        q(self.eye_width_frac).hash(h);
        q(self.eye_height_frac).hash(h);
        q(self.iris_ratio).hash(h);
        self.iris_hex.hash(h);
        self.highlight_count.hash(h);
        q(self.highlight_size).hash(h);
        self.lid_ink_hex.hash(h);
        q(self.lid_weight).hash(h);
        q(self.lash_weight).hash(h);
        q(self.blush_radius).hash(h);
        q(self.blush_strength).hash(h);
        self.blush_hex.hash(h);
        q(self.brow_weight).hash(h);
        q(self.mouth_width).hash(h);
        q(self.mouth_curve).hash(h);
    }
}

pub fn resolve_face_preset_look(name: &str) -> FaceLook {
    static PRESETS: OnceLock<BTreeMap<String, FaceLook>> = OnceLock::new();
    let table = PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/face_presets.json"))
            .expect("embedded face_presets.json must be valid")
    });
    let key = name.trim().to_ascii_lowercase();
    table
        .get(&key)
        .or_else(|| table.get("default"))
        .cloned()
        .unwrap_or_default()
}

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
    pub fn to_face_look(&self) -> FaceLook {
        let mut look = FaceLook {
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
            let preset = resolve_face_preset_look(style_name);
            look.merge_missing(&preset);
        }
        look
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(ref hex) = self.iris_color {
            parse_strict_hex_rgb(hex)?;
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
    pub proportions_override: Option<RigProportionsOverride>,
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
        Self::from_json_str(include_str!("../../assets/style_packs.json"))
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
