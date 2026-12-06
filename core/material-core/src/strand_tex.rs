//! Universal Anisotropic Strand Texture & Highlight Mask Synthesizer (`strand_tex.rs`).
//!
//! Generates directional fiber/strand albedo and anisotropic specular highlight masks for fine
//! organic filaments, feathers, woven tassels, and fibrous surfaces.

use crate::image_buf::{clamp_u8, fbm_2d, lerp, TextureGray, TextureRgba};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrandTextureParams {
    pub base_rgb: [f32; 3],
    pub tip_tint_rgb: [f32; 3],
    pub strand_contrast: f32,
    pub highlight_band_strength: f32,
    pub seed: u32,
}

impl StrandTextureParams {
    pub fn from_base_rgb(base_rgb: [f32; 3]) -> Self {
        Self {
            base_rgb,
            tip_tint_rgb: [
                (base_rgb[0] * 1.14 + 0.04).min(1.0),
                (base_rgb[1] * 1.10 + 0.03).min(1.0),
                (base_rgb[2] * 1.08 + 0.03).min(1.0),
            ],
            strand_contrast: 0.20,
            highlight_band_strength: 0.72,
            seed: 42,
        }
    }
}

/// Synthesizes `(albedo, anisotropic_highlight_mask)` at `size x size`.
pub fn synthesize_strand_textures(
    params: &StrandTextureParams,
    size: u32,
) -> (TextureRgba, TextureGray) {
    let size = size.clamp(64, 1024);
    let mut albedo = TextureRgba::filled(size, size, [0, 0, 0, 255]);
    let mut spec_mask = TextureGray::filled(size, size, 0);
    let inv = 1.0 / (size - 1).max(1) as f32;

    let [br, bg, bb] = params.base_rgb;
    let [tr, tg, tb] = params.tip_tint_rgb;
    let sc = params.strand_contrast.clamp(0.0, 0.45);
    let ar = params.highlight_band_strength.clamp(0.0, 1.0);

    for y in 0..size {
        let v = y as f32 * inv;
        for x in 0..size {
            let u = x as f32 * inv;

            let s1 = (u * 14.0 * TAU + (v * 2.2).sin() * 0.45).sin();
            let s2 = (u * 34.0 * TAU + 1.3).sin() * 0.55;
            let s3 = (fbm_2d(u * 42.0, v * 3.5, 3, params.seed) - 0.5) * 1.4;
            let strand = (s1 * 0.45 + s2 * 0.35 + s3 * 0.20).clamp(-1.0, 1.0);

            let root_ao = 0.80 + 0.20 * (v / 0.18).clamp(0.0, 1.0);
            let tip_t = ((v - 0.55) / 0.45).clamp(0.0, 1.0);
            let mut r = lerp(br, tr, tip_t * 0.45) * root_ao;
            let mut g = lerp(bg, tg, tip_t * 0.45) * root_ao;
            let mut b = lerp(bb, tb, tip_t * 0.45) * root_ao;

            let shade_mul = 1.0 + strand * sc;
            r *= shade_mul;
            g *= shade_mul;
            b *= shade_mul;

            // Scalloped anisotropic highlight halo band around v ~ 0.31
            let zigzag = 0.036 * (u * 11.0 * TAU).sin() + 0.018 * (u * 23.0 * TAU + 0.8).cos();
            let ring_dist = ((v - (0.31 + zigzag)) / 0.052).abs();
            let ring_core = (-ring_dist * ring_dist * 2.4).exp();
            let ring2_dist = ((v - (0.46 + zigzag * 0.6)) / 0.030).abs();
            let ring2 = (-ring2_dist * ring2_dist * 2.8).exp() * 0.38;
            let strand_gate = (0.48 + 0.52 * (s1 * 0.6 + s2 * 0.4).max(0.0)).clamp(0.0, 1.0);
            let spec = ((ring_core + ring2) * strand_gate * ar).clamp(0.0, 1.0);

            let hl_r = (br * 0.40 + 0.60).min(1.0);
            let hl_g = (bg * 0.40 + 0.59).min(1.0);
            let hl_b = (bb * 0.40 + 0.62).min(1.0);
            let bake = spec * 0.44;
            r = lerp(r, hl_r, bake).clamp(0.0, 1.0);
            g = lerp(g, hl_g, bake).clamp(0.0, 1.0);
            b = lerp(b, hl_b, bake).clamp(0.0, 1.0);

            albedo.set(x, y, [r, g, b, 1.0]);
            spec_mask.pixels[(y as usize) * (size as usize) + (x as usize)] = clamp_u8(spec);
        }
    }

    (albedo, spec_mask)
}
