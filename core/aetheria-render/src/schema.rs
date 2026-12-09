//! Renderer lookdev settings (`NprV3Settings`) and color-parsing helpers for `aetheria-render`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NprV3Settings {
    #[serde(alias = "outlineWidthPx")]
    pub outline_width_px: f32,
    #[serde(alias = "outlineWidthScale", skip_serializing_if = "Option::is_none")]
    pub outline_width_scale: Option<f32>,
    #[serde(alias = "outlineInkHex", skip_serializing_if = "Option::is_none")]
    pub outline_ink_hex: Option<String>,
    #[serde(alias = "rimStrength", skip_serializing_if = "Option::is_none")]
    pub rim_strength: Option<f32>,
    #[serde(alias = "creaseDeg")]
    pub crease_deg: f32,
    #[serde(alias = "albedoEdgeThresh")]
    pub albedo_edge_thresh: f32,
    #[serde(alias = "outlineDarken")]
    pub outline_darken: f32,
    #[serde(alias = "shadeSteps")]
    pub shade_steps: u32,
}

impl Default for NprV3Settings {
    fn default() -> Self {
        Self {
            outline_width_px: 1.0,
            outline_width_scale: None,
            outline_ink_hex: None,
            rim_strength: None,
            crease_deg: 50.0,
            albedo_edge_thresh: 0.14,
            outline_darken: 0.50,
            shade_steps: 2,
        }
    }
}

pub fn parse_strict_hex_rgb(hex: &str) -> Result<[f32; 3], String> {
    let s = hex.trim();
    let body = s
        .strip_prefix('#')
        .ok_or_else(|| format!("[CHECK] invalid hex color '{hex}' (expected #RRGGBB or #RRGGBBAA)"))?;
    if body.len() != 6 && body.len() != 8 {
        return Err(format!(
            "[CHECK] invalid hex color '{hex}' (expected #RRGGBB or #RRGGBBAA)"
        ));
    }
    let parse_byte = |range: std::ops::Range<usize>| -> Result<f32, String> {
        u8::from_str_radix(&body[range], 16)
            .map(|v| v as f32 / 255.0)
            .map_err(|_| format!("[CHECK] invalid hex color '{hex}'"))
    };
    let r = parse_byte(0..2)?;
    let g = parse_byte(2..4)?;
    let b = parse_byte(4..6)?;
    if body.len() == 8 {
        let _ = parse_byte(6..8)?;
    }
    Ok([r, g, b])
}

impl NprV3Settings {
    pub fn effective_outline_width_px(&self) -> f32 {
        (self.outline_width_px * self.outline_width_scale.unwrap_or(1.0)).clamp(0.0, 3.0)
    }

    pub fn parsed_outline_ink_rgb(&self) -> Option<[f32; 3]> {
        self.outline_ink_hex
            .as_deref()
            .and_then(|h| parse_strict_hex_rgb(h).ok())
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.outline_width_px.is_finite()
            || !(0.0..=3.0).contains(&self.outline_width_px)
            || !self.crease_deg.is_finite()
            || !(0.0..=180.0).contains(&self.crease_deg)
            || !self.albedo_edge_thresh.is_finite()
            || self.albedo_edge_thresh < 0.0
            || !self.outline_darken.is_finite()
            || !(0.0..=1.0).contains(&self.outline_darken)
            || !(1..=8).contains(&self.shade_steps)
        {
            return Err("[CHECK] npr_v3_settings values out of range".to_string());
        }
        if let Some(scale) = self.outline_width_scale {
            if !scale.is_finite() || !(0.0..=3.0).contains(&scale) {
                return Err(format!(
                    "[CHECK] npr_v3_settings.outline_width_scale={scale} must be in 0.0..=3.0"
                ));
            }
        }
        if let Some(rim) = self.rim_strength {
            if !rim.is_finite() || !(0.0..=2.0).contains(&rim) {
                return Err(format!(
                    "[CHECK] npr_v3_settings.rim_strength={rim} must be in 0.0..=2.0"
                ));
            }
        }
        if let Some(ref ink) = self.outline_ink_hex {
            parse_strict_hex_rgb(ink)?;
        }
        Ok(())
    }
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex colors into linear-friendly normalized `[r, g, b, a]` (0..=1).
pub fn parse_hex_rgba(hex: &str, fallback: [f32; 4]) -> [f32; 4] {
    let s = hex.trim().trim_start_matches('#');
    let parse_byte = |range: std::ops::Range<usize>| -> Option<f32> {
        u8::from_str_radix(s.get(range)?, 16)
            .ok()
            .map(|v| v as f32 / 255.0)
    };
    match s.len() {
        6 => match (parse_byte(0..2), parse_byte(2..4), parse_byte(4..6)) {
            (Some(r), Some(g), Some(b)) => [r, g, b, 1.0],
            _ => fallback,
        },
        8 => match (
            parse_byte(0..2),
            parse_byte(2..4),
            parse_byte(4..6),
            parse_byte(6..8),
        ) {
            (Some(r), Some(g), Some(b), Some(a)) => [r, g, b, a],
            _ => fallback,
        },
        _ => fallback,
    }
}

/// Computes a harmonious cool-tinted cel shadow color from a base color.
pub fn derive_cel_shadow(base: [f32; 4]) -> [f32; 4] {
    [
        (base[0] * 0.68).clamp(0.0, 1.0),
        (base[1] * 0.67).clamp(0.0, 1.0),
        (base[2] * 0.74 + 0.03).clamp(0.0, 1.0),
        base[3],
    ]
}
