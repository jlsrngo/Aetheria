//! Post-Render Pass Compositor (`scene_core::compositor`).
//!
//! Mirrors Blender's Compositor for final RGBA8 render output before video encoding or PNG output:
//! - Highlights bloom glow (separable fast box blur over bright luma highlights)
//! - Color grading / look-dev LUT approximation (exposure, contrast, saturation, shadow/highlight tint)
//! - Cinematic vignette pass

use serde::{Deserialize, Serialize};

pub mod algos;
pub mod dag;
pub mod file_output;
pub mod mask;
pub mod nodes;

pub use algos::{
    AlphaOverMode, BandsDirection, BlendMode16, BlurType, ClampType, ColorBalanceMode,
    ColorCorrectionBand, ColorRampInterp, ColorStop, CombineMode, DilateErodeMode,
    DirectionalMode, FilterKind, FlipAxis, GlareType, GradientType, KeyChannel, KuwaharaMode,
    LevelsChannel, MapRangeInterp, MathOp, ToneMapType, VectorMathOp, VoronoiFeature, WaveProfile,
    WaveType,
};
pub use dag::{
    CompositorDag, DagEvalBackend, DagEvalContext, DagLink, DagNode, DagNodeKind, DagSocketDecl,
    DagTemplate,     DagValue, SocketType, SplitAxis, StripInfoData, ViewportCompositorMode,
};
pub use file_output::{FileOutputFormat, FileSlot};
pub use mask::{MaskBlendMode, MaskDatablock, MaskLayer, MaskPoint, MaskShapeKey, MaskSpline};
pub use nodes::{CompNode, CompositorGraph, FloatImage};

/// Auxiliary AOV channel identifier for selective compositor passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AovChannel {
    Combined,
    Depth,
    Normal,
    ObjectMask,
    Specular,
    /// Grease Pencil accumulation pass (kernel K-GP25 render, D8).
    GreasePencil,
}

/// Single post-render compositor pass executed on RGBA8 image buffers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CompositorPass {
    ColorGrade {
        #[serde(default = "default_one")]
        exposure: f32,
        #[serde(default = "default_one")]
        contrast: f32,
        #[serde(default = "default_one")]
        saturation: f32,
        #[serde(default = "default_tint")]
        tint: [f32; 3],
    },
    Bloom {
        #[serde(default = "default_bloom_thresh")]
        threshold: f32,
        #[serde(default = "default_bloom_intensity")]
        intensity: f32,
        #[serde(default = "default_bloom_radius")]
        radius_px: usize,
    },
    Vignette {
        #[serde(default = "default_vignette_intensity")]
        intensity: f32,
        #[serde(default = "default_vignette_softness")]
        softness: f32,
    },
    DepthFog {
        #[serde(default = "default_fog_color")]
        color: [f32; 3],
        #[serde(default = "default_fog_density")]
        density: f32,
        #[serde(default)]
        start_depth: f32,
    },
    ObjectMaskGlow {
        target_id: u8,
        #[serde(default = "default_tint")]
        tint: [f32; 3],
        #[serde(default = "default_bloom_intensity")]
        intensity: f32,
    },
}

fn default_fog_color() -> [f32; 3] {
    [0.82, 0.88, 0.96]
}
fn default_fog_density() -> f32 {
    0.45
}

fn default_one() -> f32 {
    1.0
}
fn default_tint() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_bloom_thresh() -> f32 {
    0.78
}
fn default_bloom_intensity() -> f32 {
    0.35
}
fn default_bloom_radius() -> usize {
    2
}
fn default_vignette_intensity() -> f32 {
    0.22
}
fn default_vignette_softness() -> f32 {
    0.55
}

/// Ordered post-processing pass chain applied to rendered frames.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositorStack {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub passes: Vec<CompositorPass>,
}

fn default_true() -> bool {
    true
}

impl CompositorStack {
    pub fn anime_film_default() -> Self {
        Self {
            enabled: true,
            passes: vec![
                CompositorPass::Bloom {
                    threshold: 0.80,
                    intensity: 0.28,
                    radius_px: 2,
                },
                CompositorPass::ColorGrade {
                    exposure: 1.03,
                    contrast: 1.06,
                    saturation: 1.08,
                    tint: [1.0, 0.99, 0.98],
                },
                CompositorPass::Vignette {
                    intensity: 0.14,
                    softness: 0.65,
                },
            ],
        }
    }

    /// Executes all configured passes in-place over an `RGBA8` pixel buffer (`width * height * 4`).
    pub fn apply_rgba8(&self, width: u32, height: u32, rgba: &mut [u8]) -> Result<(), String> {
        self.apply_rgba8_with_channels(width, height, rgba, None, None)
    }

    /// Executes all configured passes with optional auxiliary AOV channels (`depth` in `[0..1]`, `object_mask`).
    pub fn apply_rgba8_with_channels(
        &self,
        width: u32,
        height: u32,
        rgba: &mut [u8],
        depth_buf: Option<&[f32]>,
        mask_buf: Option<&[u8]>,
    ) -> Result<(), String> {
        if !self.enabled || self.passes.is_empty() {
            return Ok(());
        }
        let w = width as usize;
        let h = height as usize;
        let expected = w.saturating_mul(h).saturating_mul(4);
        if rgba.len() != expected {
            return Err(format!(
                "compositor: pixel buffer len {} != expected {}",
                rgba.len(),
                expected
            ));
        }
        if let Some(d) = depth_buf {
            if d.len() != w * h {
                return Err(format!("compositor: depth buffer len {} != {}", d.len(), w * h));
            }
        }
        if let Some(m) = mask_buf {
            if m.len() != w * h {
                return Err(format!("compositor: mask buffer len {} != {}", m.len(), w * h));
            }
        }
        if w == 0 || h == 0 {
            return Ok(());
        }

        for pass in &self.passes {
            match pass {
                CompositorPass::Bloom {
                    threshold,
                    intensity,
                    radius_px,
                } => apply_bloom_pass(w, h, rgba, *threshold, *intensity, (*radius_px).clamp(1, 8)),
                CompositorPass::ColorGrade {
                    exposure,
                    contrast,
                    saturation,
                    tint,
                } => apply_color_grade_pass(rgba, *exposure, *contrast, *saturation, *tint),
                CompositorPass::Vignette {
                    intensity,
                    softness,
                } => apply_vignette_pass(w, h, rgba, *intensity, *softness),
                CompositorPass::DepthFog {
                    color,
                    density,
                    start_depth,
                } => apply_depth_fog_pass(w, h, rgba, depth_buf, *color, *density, *start_depth),
                CompositorPass::ObjectMaskGlow {
                    target_id,
                    tint,
                    intensity,
                } => apply_object_mask_glow(w, h, rgba, mask_buf, *target_id, *tint, *intensity),
            }
        }
        Ok(())
    }
}

fn apply_depth_fog_pass(
    w: usize,
    h: usize,
    rgba: &mut [u8],
    depth_buf: Option<&[f32]>,
    color: [f32; 3],
    density: f32,
    start_depth: f32,
) {
    let dens = density.clamp(0.0, 2.0);
    if dens <= 1e-4 {
        return;
    }
    let start = start_depth.clamp(0.0, 0.99);
    for i in 0..(w * h) {
        let z = depth_buf
            .map(|d| d[i].clamp(0.0, 1.0))
            .unwrap_or_else(|| {
                let y = i / w;
                1.0 - (y as f32 / (h.max(1) as f32))
            });
        let span = ((z - start) / (1.0 - start).max(1e-3)).clamp(0.0, 1.0);
        let fog = (1.0 - (-span * dens * 2.0).exp()).clamp(0.0, 1.0);
        let p = &mut rgba[i * 4..i * 4 + 4];
        p[0] = ((p[0] as f32) * (1.0 - fog) + color[0].clamp(0.0, 1.0) * 255.0 * fog)
            .clamp(0.0, 255.0)
            .round() as u8;
        p[1] = ((p[1] as f32) * (1.0 - fog) + color[1].clamp(0.0, 1.0) * 255.0 * fog)
            .clamp(0.0, 255.0)
            .round() as u8;
        p[2] = ((p[2] as f32) * (1.0 - fog) + color[2].clamp(0.0, 1.0) * 255.0 * fog)
            .clamp(0.0, 255.0)
            .round() as u8;
    }
}

fn apply_object_mask_glow(
    w: usize,
    h: usize,
    rgba: &mut [u8],
    mask_buf: Option<&[u8]>,
    target_id: u8,
    tint: [f32; 3],
    intensity: f32,
) {
    let Some(mask) = mask_buf else {
        return;
    };
    let gain = intensity.clamp(0.0, 2.0);
    if gain <= 1e-4 {
        return;
    }
    for i in 0..(w * h) {
        if mask[i] == target_id {
            let p = &mut rgba[i * 4..i * 4 + 4];
            p[0] = ((p[0] as f32) + tint[0].clamp(0.0, 1.0) * 255.0 * gain * 0.35)
                .clamp(0.0, 255.0)
                .round() as u8;
            p[1] = ((p[1] as f32) + tint[1].clamp(0.0, 1.0) * 255.0 * gain * 0.35)
                .clamp(0.0, 255.0)
                .round() as u8;
            p[2] = ((p[2] as f32) + tint[2].clamp(0.0, 1.0) * 255.0 * gain * 0.35)
                .clamp(0.0, 255.0)
                .round() as u8;
        }
    }
}

fn apply_bloom_pass(
    w: usize,
    h: usize,
    rgba: &mut [u8],
    threshold: f32,
    intensity: f32,
    radius: usize,
) {
    let thresh = threshold.clamp(0.1, 0.99);
    let gain = intensity.clamp(0.0, 2.0);
    if gain <= 1e-4 {
        return;
    }

    // Extract bright highlight buffer
    let mut glow = vec![0.0f32; w * h * 3];
    for i in 0..(w * h) {
        let p = &rgba[i * 4..i * 4 + 4];
        let r = (p[0] as f32) / 255.0;
        let g = (p[1] as f32) / 255.0;
        let b = (p[2] as f32) / 255.0;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma > thresh {
            let k = (luma - thresh) / (1.0 - thresh).max(1e-3);
            glow[i * 3] = r * k;
            glow[i * 3 + 1] = g * k;
            glow[i * 3 + 2] = b * k;
        }
    }

    // Separable horizontal + vertical box blur
    let mut tmp = vec![0.0f32; glow.len()];
    let r_i = radius as isize;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            let mut cnt = 0.0f32;
            for dx in -r_i..=r_i {
                let nx = (x as isize + dx).clamp(0, (w - 1) as isize) as usize;
                let idx = (y * w + nx) * 3;
                acc[0] += glow[idx];
                acc[1] += glow[idx + 1];
                acc[2] += glow[idx + 2];
                cnt += 1.0;
            }
            let out_idx = (y * w + x) * 3;
            tmp[out_idx] = acc[0] / cnt;
            tmp[out_idx + 1] = acc[1] / cnt;
            tmp[out_idx + 2] = acc[2] / cnt;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            let mut cnt = 0.0f32;
            for dy in -r_i..=r_i {
                let ny = (y as isize + dy).clamp(0, (h - 1) as isize) as usize;
                let idx = (ny * w + x) * 3;
                acc[0] += tmp[idx];
                acc[1] += tmp[idx + 1];
                acc[2] += tmp[idx + 2];
                cnt += 1.0;
            }
            let p_idx = (y * w + x) * 4;
            for c in 0..3 {
                let base = (rgba[p_idx + c] as f32) / 255.0;
                let blended = (base + (acc[c] / cnt) * gain).clamp(0.0, 1.0);
                rgba[p_idx + c] = (blended * 255.0).round() as u8;
            }
        }
    }
}

fn apply_color_grade_pass(
    rgba: &mut [u8],
    exposure: f32,
    contrast: f32,
    saturation: f32,
    tint: [f32; 3],
) {
    let exp = exposure.clamp(0.1, 4.0);
    let con = contrast.clamp(0.2, 3.0);
    let sat = saturation.clamp(0.0, 2.5);
    for px in rgba.chunks_exact_mut(4) {
        let mut r = ((px[0] as f32) / 255.0) * exp * tint[0];
        let mut g = ((px[1] as f32) / 255.0) * exp * tint[1];
        let mut b = ((px[2] as f32) / 255.0) * exp * tint[2];

        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = luma + (r - luma) * sat;
        g = luma + (g - luma) * sat;
        b = luma + (b - luma) * sat;

        // Smooth toe-preserving S-curve contrast above 1.0 avoids crushing near-black bloom/shadow gradients;
        // below 1.0 linearly blends toward mid-gray.
        let contrast_channel = |v: f32| -> f32 {
            let vc = v.clamp(0.0, 1.0);
            if con >= 1.0 {
                let s = vc * vc * (3.0 - 2.0 * vc);
                (vc + (s - vc) * (con - 1.0).clamp(0.0, 1.5)).clamp(0.0, 1.0)
            } else {
                (0.5 + (vc - 0.5) * con).clamp(0.0, 1.0)
            }
        };
        r = contrast_channel(r);
        g = contrast_channel(g);
        b = contrast_channel(b);

        px[0] = (r * 255.0).round() as u8;
        px[1] = (g * 255.0).round() as u8;
        px[2] = (b * 255.0).round() as u8;
    }
}

fn apply_vignette_pass(w: usize, h: usize, rgba: &mut [u8], intensity: f32, softness: f32) {
    let vig = intensity.clamp(0.0, 1.0);
    let soft = softness.clamp(0.1, 1.5);
    if vig <= 1e-4 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        let ny = ((y as f32 + 0.5) / hf) * 2.0 - 1.0;
        for x in 0..w {
            let nx = ((x as f32 + 0.5) / wf) * 2.0 - 1.0;
            let dist = ((nx * nx + ny * ny) * 0.5).sqrt();
            let falloff = ((dist - (1.0 - soft)).max(0.0) / soft).clamp(0.0, 1.0);
            let factor = (1.0 - vig * falloff * falloff).clamp(0.0, 1.0);
            let idx = (y * w + x) * 4;
            rgba[idx] = ((rgba[idx] as f32) * factor).round() as u8;
            rgba[idx + 1] = ((rgba[idx + 1] as f32) * factor).round() as u8;
            rgba[idx + 2] = ((rgba[idx + 2] as f32) * factor).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_bloom_bleeds_bright_highlights_into_dark_neighbors() {
        let w = 9u32;
        let h = 9u32;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        // Bright center pixel
        let center = (4 * 9 + 4) * 4;
        buf[center] = 255;
        buf[center + 1] = 255;
        buf[center + 2] = 255;

        let stack = CompositorStack::anime_film_default();
        stack.apply_rgba8(w, h, &mut buf).expect("compositor pass ok");

        let neighbor = (4 * 9 + 5) * 4;
        assert!(
            buf[neighbor] > 0,
            "bloom pass should glow onto adjacent pixels"
        );
    }

    #[test]
    fn compositor_depth_fog_and_mask_glow_channels_work() {
        let mut rgba = vec![40u8, 40, 40, 255, 40, 40, 40, 255];
        let depth = [0.05f32, 0.95f32];
        let mask = [0u8, 3u8];
        let stack = CompositorStack {
            enabled: true,
            passes: vec![
                CompositorPass::DepthFog {
                    color: [1.0, 1.0, 1.0],
                    density: 1.0,
                    start_depth: 0.1,
                },
                CompositorPass::ObjectMaskGlow {
                    target_id: 3,
                    tint: [1.0, 0.5, 0.0],
                    intensity: 0.8,
                },
            ],
        };
        stack
            .apply_rgba8_with_channels(2, 1, &mut rgba, Some(&depth), Some(&mask))
            .expect("aov compositor");
        assert_eq!(rgba[0], 40);
        assert!(rgba[4] > rgba[0] && rgba[4] > rgba[6]);
        let _ = AovChannel::Depth;
    }
}
