//! Screen-Space Global Illumination (SSGI), Screen-Space Reflections (SSR),
//! and Multi-Horizon GTAO configuration + math helpers (`render-gpu`, roadmap M33).

use glam::{Mat4, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Quality & raymarch settings for GPU screen-space effects (`SSR`, `SSGI`, `GTAO`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SsgiSsrSettings {
    /// Screen-space reflection blend strength (`0.0..=2.0`; `0.0` = disabled).
    pub ssr_strength: f32,
    /// Depth crossing thickness in meters for linear screen-space SSR hits.
    pub ssr_thickness_m: f32,
    /// Maximum raymarch world distance for SSR in meters.
    pub ssr_max_distance_m: f32,
    /// Screen-space GI indirect bounce strength (`0.0..=2.0`).
    pub ssgi_strength: f32,
    /// Screen-space GTAO horizon ambient occlusion strength (`0.0..=2.0`).
    pub ao_strength: f32,
}

impl Default for SsgiSsrSettings {
    fn default() -> Self {
        Self {
            ssr_strength: 0.0,
            ssr_thickness_m: 0.35,
            ssr_max_distance_m: 4.5,
            ssgi_strength: 0.0,
            ao_strength: 0.0,
        }
    }
}

impl SsgiSsrSettings {
    /// Validates finite bounds and clamping expectations.
    pub fn validate(&self) -> Result<(), String> {
        for (name, val) in [
            ("ssr_strength", self.ssr_strength),
            ("ssr_thickness_m", self.ssr_thickness_m),
            ("ssr_max_distance_m", self.ssr_max_distance_m),
            ("ssgi_strength", self.ssgi_strength),
            ("ao_strength", self.ao_strength),
        ] {
            if !val.is_finite() || val < 0.0 {
                return Err(format!(
                    "[CHECK] ssgi_ssr.{name}={val} must be finite and >= 0"
                ));
            }
        }
        Ok(())
    }
}

/// Schlick Fresnel approximation (`F0 = 0.04` dielectric base) matching WGSL SSR weighting.
#[inline]
pub fn schlick_fresnel_dielectric(cos_theta: f32, f0: f32) -> f32 {
    let m = (1.0 - cos_theta.clamp(0.0, 1.0)).powi(5);
    (f0 + (1.0 - f0) * m).clamp(0.0, 1.0)
}

/// Projects a world-space point through `view_proj` into `[0..1] x [0..1]` texture UV and NDC z.
pub fn project_world_to_uv(view_proj: Mat4, world_p: Vec3) -> Option<(Vec2, f32)> {
    let clip: Vec4 = view_proj * world_p.extend(1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let uv = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    Some((uv, ndc.z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera3D;

    #[test]
    fn fresnel_grazing_exceeds_normal_incidence() {
        let f_front = schlick_fresnel_dielectric(1.0, 0.04);
        let f_grazing = schlick_fresnel_dielectric(0.05, 0.04);
        assert!((f_front - 0.04).abs() < 1e-6);
        assert!(f_grazing > 0.75);
    }

    #[test]
    fn project_world_to_uv_centers_target() {
        let cam = Camera3D::default();
        let vp = cam.view_proj(1.0);
        let (uv, z) = project_world_to_uv(vp, cam.target).expect("target visible");
        assert!((uv.x - 0.5).abs() < 1e-4 && (uv.y - 0.5).abs() < 1e-4);
        assert!(z > 0.0 && z < 1.0);
    }
}
