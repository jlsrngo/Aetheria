//! Renderer lookdev settings (`NprV3Settings`) and color-parsing helpers for `aetheria-render`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuLightKind {
    Point,
    Spot,
    /// Rectangular area light (`size` = [width, height] meters; K-REN12).
    AreaRect,
    /// Circular area light (`size[0]` = radius meters; K-REN12).
    AreaDisk,
}

/// Dynamic Point or Spot light evaluated in the GPU multi-light cel/MToon pass (`NprV3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuExtraLight {
    pub kind: GpuLightKind,
    pub position: [f32; 3],
    #[serde(default = "default_spot_dir")]
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    #[serde(default = "default_light_range")]
    pub range: f32,
    #[serde(default = "default_spot_inner_cos")]
    pub spot_inner_cos: f32,
    #[serde(default = "default_spot_outer_cos")]
    pub spot_outer_cos: f32,
    #[serde(default)]
    pub cast_shadow: bool,
    /// K-REN12 area-light size: `[width, height]` for rect, `[radius, _]` for disk (meters).
    #[serde(default = "default_light_size")]
    pub size: [f32; 2],
    /// K-REN12 area-light up vector (rect orientation hint; default +Y).
    #[serde(default = "default_light_up")]
    pub up: [f32; 3],
    /// K-REN12 correlated colour temperature in Kelvin (`0` = off; gains are
    /// relative to 6500 K so untinted colours are unchanged at neutral).
    #[serde(default)]
    pub temperature_kelvin: f32,
}

fn default_light_size() -> [f32; 2] {
    [1.0, 1.0]
}
fn default_light_up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

/// Tanner Helland correlated-colour-temperature → linear RGB (0..1 scaled).
pub fn kelvin_to_rgb(temp_k: f32) -> [f32; 3] {
    let t = (temp_k.max(1000.0) / 100.0).max(1.0);
    let r = if t <= 66.0 {
        1.0
    } else {
        (1.2929 * (t - 60.0).powf(-0.1332)).clamp(0.0, 1.0)
    };
    let g = if t <= 66.0 {
        (0.3901 * (t.ln() - 0.6317)).clamp(0.0, 1.0)
    } else {
        (1.1299 * (t - 60.0).powf(-0.0755)).clamp(0.0, 1.0)
    };
    let b = if t >= 66.0 {
        1.0
    } else if t <= 19.0 {
        0.0
    } else {
        (0.5432 * (t - 10.0).ln() - 1.0816).clamp(0.0, 1.0)
    };
    [r, g, b]
}

/// White-balance gains of `kelvin` relative to 6500 K (identity at 6500 K).
pub fn kelvin_gains(kelvin: f32) -> [f32; 3] {
    if kelvin <= 0.0 {
        return [1.0, 1.0, 1.0];
    }
    let c = kelvin_to_rgb(kelvin);
    let w = kelvin_to_rgb(6500.0);
    [
        if w[0] > 1e-6 { c[0] / w[0] } else { 1.0 },
        if w[1] > 1e-6 { c[1] / w[1] } else { 1.0 },
        if w[2] > 1e-6 { c[2] / w[2] } else { 1.0 },
    ]
}

impl Default for GpuExtraLight {
    fn default() -> Self {
        Self {
            kind: GpuLightKind::Point,
            position: [0.0, 2.0, 2.0],
            direction: default_spot_dir(),
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            range: default_light_range(),
            spot_inner_cos: default_spot_inner_cos(),
            spot_outer_cos: default_spot_outer_cos(),
            cast_shadow: false,
            size: default_light_size(),
            up: default_light_up(),
            temperature_kelvin: 0.0,
        }
    }
}

fn default_spot_dir() -> [f32; 3] {
    [0.0, -1.0, 0.0]
}
fn default_light_range() -> f32 {
    8.0
}
fn default_spot_inner_cos() -> f32 {
    0.92
}
fn default_spot_outer_cos() -> f32 {
    0.78
}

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
    #[serde(alias = "extraLights", default)]
    pub extra_lights: Vec<GpuExtraLight>,
    #[serde(alias = "ssaoStrength", default)]
    pub ssao_strength: f32,
    #[serde(alias = "iblSkyTint", default)]
    pub ibl_sky_tint: [f32; 3],
    #[serde(alias = "iblIntensity", default)]
    pub ibl_intensity: f32,
    #[serde(alias = "bloomStrength", default)]
    pub bloom_strength: f32,
    #[serde(alias = "dofStrength", default)]
    pub dof_strength: f32,
    #[serde(alias = "dofFocusZ", default = "default_dof_focus_z")]
    pub dof_focus_z: f32,
    #[serde(alias = "dofAperture", default = "default_dof_aperture")]
    pub dof_aperture: f32,
    /// K-REN18 physical DoF: f-stop (`0` = legacy normalized aperture path).
    #[serde(alias = "dofFstop", default)]
    pub dof_fstop: f32,
    /// K-REN18 physical DoF: focal length in mm (default 50).
    #[serde(alias = "dofFocalMm", default = "default_dof_focal_mm")]
    pub dof_focal_mm: f32,
    /// K-REN18 physical DoF: absolute focus distance in meters
    /// (`0` = derive from normalized `dof_focus_z * scene_rad`).
    #[serde(alias = "dofFocusDistanceM", default)]
    pub dof_focus_distance_m: f32,
    /// K-REN18 aperture blades (`0` = circular bokeh, `>=3` polygonal).
    #[serde(alias = "dofBlades", default)]
    pub dof_blades: u32,
    /// K-REN18 aperture rotation in radians.
    #[serde(alias = "dofRotation", default)]
    pub dof_rotation: f32,
    /// K-REN18 anamorphic ratio (x-axis CoC stretch; 1.0 = spherical).
    #[serde(alias = "dofRatio", default = "default_dof_ratio")]
    pub dof_ratio: f32,
    #[serde(alias = "pcssSoftness", default)]
    pub pcss_softness: f32,
    #[serde(alias = "agxTonemap", default)]
    pub agx_tonemap: bool,
    #[serde(alias = "csmEnabled", default)]
    pub csm_enabled: bool,
    #[serde(alias = "csmFarM", default = "default_csm_far_m")]
    pub csm_far_m: f32,
    #[serde(alias = "ssgiStrength", default)]
    pub ssgi_strength: f32,
    #[serde(alias = "ssrStrength", default)]
    pub ssr_strength: f32,
    /// K-REN13 SSR raymarch thickness in meters (`0` = legacy 0.28/scene_rad).
    #[serde(alias = "ssrThicknessM", default)]
    pub ssr_thickness_m: f32,
    /// K-REN13 SSR max raymarch distance in meters (`0` = legacy 4.5).
    #[serde(alias = "ssrMaxDistanceM", default)]
    pub ssr_max_distance_m: f32,
    /// K-REN13 Fast-GI horizon rings (1..=4; `0` = legacy 2-ring SSGI).
    #[serde(alias = "fastGiRings", default)]
    pub fast_gi_rings: u32,
    #[serde(alias = "motionBlurStrength", default)]
    pub motion_blur_strength: f32,
    /// K-REN12 per-light direct contribution luminance clamp (`0` = off).
    #[serde(alias = "directLightClamp", default)]
    pub direct_light_clamp: f32,
    /// K-REN16 separable screen-space SSS strength (`0` = off).
    #[serde(alias = "sssStrength", default)]
    pub sss_strength: f32,
    /// K-REN16 SSS blur radius in pixels at scene focal plane (default 6).
    #[serde(alias = "sssRadius", default = "default_sss_radius")]
    pub sss_radius: f32,
    /// K-REN17 temporal anti-aliasing (Halton jitter + history blend).
    #[serde(alias = "taaEnabled", default)]
    pub taa_enabled: bool,
    /// K-REN17 history weight (`0.9` default; clamped `0..=0.98` at packing).
    #[serde(alias = "taaBlend", default = "default_taa_blend")]
    pub taa_blend: f32,
    #[serde(alias = "irradianceProbe", default, skip_serializing_if = "Option::is_none")]
    pub irradiance_probe: Option<crate::pipeline::light_probes::IrradianceProbeSh>,
    /// K-REN14 multiple sphere probes (max 4; empty = single-probe path).
    #[serde(alias = "sphereProbes", default, skip_serializing_if = "Vec::is_empty")]
    pub sphere_probes: Vec<crate::pipeline::light_probes::SphereProbeDesc>,
    #[serde(alias = "planarReflection", default, skip_serializing_if = "Option::is_none")]
    pub planar_reflection: Option<crate::pipeline::light_probes::PlanarReflectionDesc>,
    #[serde(alias = "volumetric", default, skip_serializing_if = "Option::is_none")]
    pub volumetric: Option<crate::pipeline::volumetric::GpuVolumeSettings>,
}

fn default_csm_far_m() -> f32 {
    24.0
}

fn default_dof_focus_z() -> f32 {
    0.35
}
fn default_dof_aperture() -> f32 {
    0.025
}
fn default_dof_focal_mm() -> f32 {
    50.0
}
fn default_dof_ratio() -> f32 {
    1.0
}
fn default_taa_blend() -> f32 {
    0.9
}
fn default_sss_radius() -> f32 {
    6.0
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
            extra_lights: Vec::new(),
            ssao_strength: 0.0,
            ibl_sky_tint: [0.0, 0.0, 0.0],
            ibl_intensity: 0.0,
            bloom_strength: 0.0,
            dof_strength: 0.0,
            dof_focus_z: default_dof_focus_z(),
            dof_aperture: default_dof_aperture(),
            dof_fstop: 0.0,
            dof_focal_mm: default_dof_focal_mm(),
            dof_focus_distance_m: 0.0,
            dof_blades: 0,
            dof_rotation: 0.0,
            dof_ratio: default_dof_ratio(),
            pcss_softness: 0.0,
            agx_tonemap: false,
            csm_enabled: false,
            csm_far_m: default_csm_far_m(),
            ssgi_strength: 0.0,
            ssr_strength: 0.0,
            ssr_thickness_m: 0.0,
            ssr_max_distance_m: 0.0,
            fast_gi_rings: 0,
            motion_blur_strength: 0.0,
            direct_light_clamp: 0.0,
            sss_strength: 0.0,
            sss_radius: default_sss_radius(),
            taa_enabled: false,
            taa_blend: default_taa_blend(),
            irradiance_probe: None,
            sphere_probes: Vec::new(),
            planar_reflection: None,
            volumetric: None,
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
        if !self.ssao_strength.is_finite()
            || !self.ibl_intensity.is_finite()
            || !self.bloom_strength.is_finite()
            || !self.dof_strength.is_finite()
            || !self.dof_focus_z.is_finite()
            || !self.dof_aperture.is_finite()
            || !self.pcss_softness.is_finite()
            || !self.ssr_strength.is_finite()
            || self.ssr_strength < 0.0
            || !self.ssr_thickness_m.is_finite()
            || self.ssr_thickness_m < 0.0
            || !self.ssr_max_distance_m.is_finite()
            || self.ssr_max_distance_m < 0.0
            || self.fast_gi_rings > 4
            || !self.dof_fstop.is_finite()
            || self.dof_fstop < 0.0
            || !self.dof_focal_mm.is_finite()
            || self.dof_focal_mm <= 0.0
            || !self.dof_focus_distance_m.is_finite()
            || self.dof_focus_distance_m < 0.0
            || !self.dof_rotation.is_finite()
            || !self.dof_ratio.is_finite()
            || !(0.1..=8.0).contains(&self.dof_ratio)
            || !self.taa_blend.is_finite()
            || !(0.0..=1.0).contains(&self.taa_blend)
            || !self.sss_strength.is_finite()
            || self.sss_strength < 0.0
            || !self.direct_light_clamp.is_finite()
            || self.direct_light_clamp < 0.0
            || !self.sss_radius.is_finite()
            || self.sss_radius < 0.0
            || (self.dof_blades > 0 && self.dof_blades < 3)
        {
            return Err("[CHECK] npr_v3_settings lighting/postfx contains invalid value".into());
        }
        if let Some(ref probe) = self.irradiance_probe {
            probe.validate()?;
        }
        if self.sphere_probes.len() > 4 {
            return Err(format!(
                "[CHECK] sphere_probes count {} exceeds GPU limit 4",
                self.sphere_probes.len()
            ));
        }
        for probe in &self.sphere_probes {
            probe.validate()?;
        }
        if let Some(ref pr) = self.planar_reflection {
            pr.validate()?;
        }
        if let Some(ref vol) = self.volumetric {
            vol.validate()?;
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
