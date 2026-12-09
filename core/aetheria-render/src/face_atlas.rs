//! Data-driven facial lookdev styling (`FaceLook`) and expression/viseme metadata
//! consumed by Material Core anchored visage baking and VRM expression parsing.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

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
    let rgb = crate::schema::parse_strict_hex_rgb(hex)?;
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

/// Resolves a named face preset entry from embedded data (`assets/face_presets.json`).
pub fn resolve_face_preset_look(name: &str) -> FaceLook {
    static PRESETS: OnceLock<BTreeMap<String, FaceLook>> = OnceLock::new();
    let table = PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/face_presets.json"))
            .expect("embedded face_presets.json must be valid")
    });
    let key = name.trim().to_ascii_lowercase();
    table
        .get(&key)
        .or_else(|| table.get("default"))
        .cloned()
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Viseme {
    Rest,
    A,
    I,
    U,
    E,
    O,
    M,
    F,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlassesStyle {
    None,
    Round,
    Square,
}

#[derive(Debug, Clone)]
pub struct FaceState {
    pub expr: String,
    pub blink: f32,
    pub look: [f32; 2],
    pub viseme: Viseme,
    pub mouth_open: f32,
    pub glasses: GlassesStyle,
}

impl Default for FaceState {
    fn default() -> Self {
        Self {
            expr: "neutral".to_string(),
            blink: 0.0,
            look: [0.0, 0.0],
            viseme: Viseme::Rest,
            mouth_open: 0.0,
            glasses: GlassesStyle::None,
        }
    }
}
