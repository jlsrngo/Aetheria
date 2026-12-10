//! GPU Volumetric Participating Media (`render-gpu`, roadmap M35 / Blender EEVEE volumetric).
//!
//! Computes height-stratified Beer-Lambert extinction, Henyey-Greenstein directional
//! sun/light in-scattering (volumetric shafts via depth shadow map), and emission glow
//! over reconstructed G-Buffer world rays.

use serde::{Deserialize, Serialize};

/// Heterogeneous-height participating media parameters evaluated in GPU screen-space raymarch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuVolumeSettings {
    pub enabled: bool,
    /// Base extinction/density coefficient at `height_base` (`sigma_t`, meters^-1).
    pub density: f32,
    /// In-scattering albedo multiplier (`0.0..=1.0`).
    pub scattering: f32,
    /// Henyey-Greenstein anisotropy `g` in `(-0.9, 0.9)`.
    pub anisotropy: f32,
    /// Exponential vertical falloff rate above `height_base` (`exp(-falloff * (y - base))`).
    pub height_falloff: f32,
    /// Reference height `y` in meters where full `density` applies (Y-up GPU space).
    pub height_base: f32,
    /// Maximum raymarch distance in meters.
    pub max_distance: f32,
    /// Volume scattering tint (linear RGB).
    pub albedo: [f32; 3],
    /// Self-emission radiance term (linear RGB).
    pub emission: [f32; 3],
}

impl Default for GpuVolumeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            density: 0.0,
            scattering: 0.85,
            anisotropy: 0.65,
            height_falloff: 0.25,
            height_base: 0.0,
            max_distance: 24.0,
            albedo: [0.85, 0.90, 1.0],
            emission: [0.0, 0.0, 0.0],
        }
    }
}

impl GpuVolumeSettings {
    pub fn validate(&self) -> Result<(), String> {
        for (name, val) in [
            ("density", self.density),
            ("scattering", self.scattering),
            ("anisotropy", self.anisotropy),
            ("height_falloff", self.height_falloff),
            ("height_base", self.height_base),
            ("max_distance", self.max_distance),
        ] {
            if !val.is_finite() {
                return Err(format!("[CHECK] volumetric.{name} must be finite"));
            }
        }
        if self.density < 0.0 || self.scattering < 0.0 || self.height_falloff < 0.0 || self.max_distance < 0.0 {
            return Err("[CHECK] volumetric density/scattering/falloff/max_distance must be >= 0".into());
        }
        if !(-0.95..=0.95).contains(&self.anisotropy) {
            return Err(format!(
                "[CHECK] volumetric.anisotropy={} must be in -0.95..=0.95",
                self.anisotropy
            ));
        }
        if !self.albedo.iter().all(|v| v.is_finite() && *v >= 0.0)
            || !self.emission.iter().all(|v| v.is_finite() && *v >= 0.0)
        {
            return Err("[CHECK] volumetric albedo/emission must be finite and >= 0".into());
        }
        Ok(())
    }
}

/// Analytical Henyey-Greenstein phase function matching WGSL volumetric evaluation.
#[inline]
pub fn eval_hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g = g.clamp(-0.9, 0.9);
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_theta).max(1e-4);
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom * denom.sqrt())
}

/// Height-exponential volumetric density at Y-up coordinate `y`.
#[inline]
pub fn height_density_at(cfg: &GpuVolumeSettings, y: f32) -> f32 {
    if !cfg.enabled || cfg.density <= 0.0 {
        return 0.0;
    }
    let dy = (y - cfg.height_base).max(0.0);
    cfg.density * (-cfg.height_falloff.max(0.0) * dy).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hg_phase_forward_scattering_peaks_near_zero_angle() {
        let fwd = eval_hg_phase(1.0, 0.65);
        let back = eval_hg_phase(-1.0, 0.65);
        assert!(fwd > back * 10.0, "HG phase should strongly favor forward scatter: {fwd} vs {back}");
    }

    #[test]
    fn height_density_falls_off_monotonically_above_base() {
        let cfg = GpuVolumeSettings {
            enabled: true,
            density: 0.4,
            height_falloff: 0.5,
            height_base: 0.0,
            ..Default::default()
        };
        assert!((height_density_at(&cfg, -1.0) - 0.4).abs() < 1e-6);
        assert!(height_density_at(&cfg, 2.0) < 0.4);
    }
}
