//! Render profile, painterly strength, and lookdev toggles.
use super::*;

impl RigRenderer {
    pub fn adapter_summary(&self) -> &str {
        &self.adapter_summary
    }

    /// Sets the render profile (`Legacy` for bit-exact G7 compatibility, `NprV2` for sRGB + Filmic +
    /// mipmap/aniso8x + 2048 PCF directional shadows).
    pub fn set_render_profile(&mut self, profile: RenderProfile) {
        self.render_profile = profile;
    }

    /// Sets opt-in painterly NPR shader & variable-width sketchy ink strength in `[0.0, 1.0]`.
    /// Default `0.0` preserves bit-exact G7 cel-shading compatibility.
    pub fn render_profile(&self) -> RenderProfile {
        self.render_profile
    }

    pub fn set_npr_v3_settings(&mut self, settings: Option<crate::schema::NprV3Settings>) {
        self.npr_v3_settings = settings;
    }

    pub fn set_painterly_strength(&mut self, strength: f32) {
        self.painterly_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Applies film-level `render_profile` & `painterly_strength` settings with a caller-chosen
    /// fallback (`NprV2` for production preview/render/qa, `Legacy` for G7 unit invariance).
    pub fn apply_spec_render_settings(
        &mut self,
        render_profile: Option<&str>,
        painterly_strength: Option<f32>,
        default_profile: RenderProfile,
    ) {
        let profile = match render_profile.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => match s.to_ascii_lowercase().as_str() {
                "legacy" => RenderProfile::Legacy,
                "npr_v2" | "nprv2" | "v2" => RenderProfile::NprV2,
                "npr_v3" | "nprv3" | "v3" => RenderProfile::NprV3,
                _ => default_profile,
            },
            None => default_profile,
        };
        self.set_render_profile(profile);
        let default_painterly = if profile == RenderProfile::Legacy {
            0.0
        } else {
            0.22
        };
        self.set_painterly_strength(painterly_strength.unwrap_or(default_painterly));
    }
}
