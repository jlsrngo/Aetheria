//! Outline uniform packing.
use super::pipeline::GbufferPipeline;
use super::prelude::*;
use super::types::*;

impl GbufferPipeline {
    pub(crate) fn build_outline_uniform(
        ssaa_w: u32,
        ssaa_h: u32,
        ssaa_scale: u32,
        settings: &crate::schema::NprV3Settings,
        camera: &Camera3D,
    ) -> OutlineUniform {
        let scene_rad = camera.eye.distance(camera.target).max(16.0);
        let eff_w = settings.effective_outline_width_px();
        let dilate = if eff_w <= 0.001 {
            0.0
        } else {
            (eff_w * ssaa_scale as f32).ceil().clamp(1.0, 3.0)
        };
        let ink_color = match settings.parsed_outline_ink_rgb() {
            Some([r, g, b]) => [r, g, b, 1.0],
            None => [0.0, 0.0, 0.0, 0.0],
        };
        OutlineUniform {
            dims: [
                ssaa_w as f32,
                ssaa_h as f32,
                camera.fov_deg.to_radians(),
                scene_rad,
            ],
            params: [
                settings.outline_darken,
                settings.crease_deg.to_radians().cos(),
                settings.albedo_edge_thresh.powi(2),
                dilate,
            ],
            ink_color,
        }
    }
}
