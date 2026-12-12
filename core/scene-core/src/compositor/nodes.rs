//! Compositor node graph (`scene_core::compositor::nodes`, roadmap M41) — a linear
//! node chain over float RGBA buffers for HDR-friendly compositing work, evaluating
//! blur, dilate/erode, color balance, brightness/contrast, AOV mixing, and mask
//! multiplication before final RGBA8 conversion. Complements the pass stack in
//! `super` (byte-domain final passes) with graph-domain operations, mirroring
//! Blender's node compositor (`source/blender/compositor/`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::AovChannel;

/// Float RGBA image (`width * height * 4`, linear HDR values allowed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,
}

impl FloatImage {
    pub fn new(width: u32, height: u32, data: Vec<f32>) -> Result<Self, String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("[CHECK] Compositor image dimensions overflow")?;
        if data.len() != expected {
            return Err(format!(
                "[CHECK] Compositor image data length {} != {width}x{height}x4",
                data.len()
            ));
        }
        if data.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] Compositor image contains NaN/Inf".into());
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Result<Self, String> {
        let expected = (width as usize) * (height as usize) * 4;
        if rgba.len() != expected {
            return Err(format!("[CHECK] RGBA8 length {} != {width}x{height}x4", rgba.len()));
        }
        Ok(Self {
            width,
            height,
            data: rgba.iter().map(|&b| b as f32 / 255.0).collect(),
        })
    }

    pub fn to_rgba8(&self) -> Vec<u8> {
        self.data
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect()
    }
}

/// One node in a linear compositor graph chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CompNode {
    /// Separable box blur with the given pixel radius (0 = identity).
    Blur { radius: usize },
    /// Brightness max-filter (`erode=false`) or min-filter (`erode=true`), `iterations` passes of 3×3.
    DilateErode { iterations: usize, erode: bool },
    /// Lift/gamma/gain per channel: `gain * pow(max(c + lift, 0), gamma)`.
    ColorBalance { lift: [f32; 3], gamma: [f32; 3], gain: [f32; 3] },
    /// `c' = (c - 0.5) * contrast + 0.5 + brightness` on RGB.
    BrightContrast { brightness: f32, contrast: f32 },
    /// Blend current image with another AOV input: `a*(1-f) + b*f`.
    MixWith { secondary: AovChannel, factor: f32 },
    /// Multiply RGB by the mask AOV's red channel.
    MaskMultiply { mask: AovChannel },
}

/// A linear compositor node graph evaluated over named AOV inputs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CompositorGraph {
    pub nodes: Vec<CompNode>,
}

impl CompositorGraph {
    /// Evaluates the chain starting from `start` input.
    pub fn evaluate(
        &self,
        start: AovChannel,
        inputs: &BTreeMap<AovChannel, FloatImage>,
    ) -> Result<FloatImage, String> {
        let mut current = inputs
            .get(&start)
            .cloned()
            .ok_or_else(|| format!("[CHECK] Compositor graph missing start input {start:?}"))?;
        for node in &self.nodes {
            current = apply_node(&current, node, inputs)?;
        }
        Ok(current)
    }
}

pub(crate) fn apply_node(
    image: &FloatImage,
    node: &CompNode,
    inputs: &BTreeMap<AovChannel, FloatImage>,
) -> Result<FloatImage, String> {
    let (w, h) = (image.width as i32, image.height as i32);
    let idx = |x: i32, y: i32, ch: usize| -> usize {
        let cx = x.clamp(0, w - 1) as usize;
        let cy = y.clamp(0, h - 1) as usize;
        (cy * image.width as usize + cx) * 4 + ch
    };
    match node {
        CompNode::Blur { radius } => {
            if *radius == 0 {
                return Ok(image.clone());
            }
            let r = *radius as i32;
            let mut tmp = image.data.clone();
            // Horizontal pass.
            for y in 0..h {
                for x in 0..w {
                    for ch in 0..4 {
                        let mut sum = 0.0f32;
                        let mut count = 0.0f32;
                        for dx in -r..=r {
                            sum += image.data[idx(x + dx, y, ch)];
                            count += 1.0;
                        }
                        tmp[idx(x, y, ch)] = sum / count;
                    }
                }
            }
            let mut out = tmp.clone();
            for y in 0..h {
                for x in 0..w {
                    for ch in 0..4 {
                        let mut sum = 0.0f32;
                        let mut count = 0.0f32;
                        for dy in -r..=r {
                            sum += tmp[idx(x, y + dy, ch)];
                            count += 1.0;
                        }
                        out[idx(x, y, ch)] = sum / count;
                    }
                }
            }
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data: out,
            })
        }
        CompNode::DilateErode { iterations, erode } => {
            let mut current = image.data.clone();
            for _ in 0..*iterations {
                let mut next = current.clone();
                for y in 0..h {
                    for x in 0..w {
                        for ch in 0..3 {
                            let mut best = current[idx(x, y, ch)];
                            for dy in -1..=1 {
                                for dx in -1..=1 {
                                    let v = current[idx(x + dx, y + dy, ch)];
                                    if *erode {
                                        best = best.min(v);
                                    } else {
                                        best = best.max(v);
                                    }
                                }
                            }
                            next[idx(x, y, ch)] = best;
                        }
                    }
                }
                current = next;
            }
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data: current,
            })
        }
        CompNode::ColorBalance { lift, gamma, gain } => {
            let mut data = image.data.clone();
            for px in data.chunks_exact_mut(4) {
                for ch in 0..3 {
                    let lifted = (px[ch] + lift[ch]).max(0.0);
                    px[ch] = gain[ch] * lifted.powf(gamma[ch].max(0.0));
                }
            }
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data,
            })
        }
        CompNode::BrightContrast { brightness, contrast } => {
            let mut data = image.data.clone();
            for px in data.chunks_exact_mut(4) {
                for ch in 0..3 {
                    px[ch] = (px[ch] - 0.5) * contrast + 0.5 + brightness;
                }
            }
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data,
            })
        }
        CompNode::MixWith { secondary, factor } => {
            let other = inputs
                .get(secondary)
                .ok_or_else(|| format!("[CHECK] Compositor graph missing mix input {secondary:?}"))?;
            if other.width != image.width || other.height != image.height {
                return Err("[CHECK] Compositor mix input dimensions differ".into());
            }
            let f = factor.clamp(0.0, 1.0);
            let data = image
                .data
                .iter()
                .zip(other.data.iter())
                .map(|(a, b)| a * (1.0 - f) + b * f)
                .collect();
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data,
            })
        }
        CompNode::MaskMultiply { mask } => {
            let m = inputs
                .get(mask)
                .ok_or_else(|| format!("[CHECK] Compositor graph missing mask input {mask:?}"))?;
            if m.width != image.width || m.height != image.height {
                return Err("[CHECK] Compositor mask dimensions differ".into());
            }
            let mut data = image.data.clone();
            for (px, mp) in data.chunks_exact_mut(4).zip(m.data.chunks_exact(4)) {
                let mv = mp[0];
                px[0] *= mv;
                px[1] *= mv;
                px[2] *= mv;
            }
            Ok(FloatImage {
                width: image.width,
                height: image.height,
                data,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(w: u32, h: u32, values: &[f32]) -> FloatImage {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for &v in values {
            data.extend_from_slice(&[v, v, v, 1.0]);
        }
        FloatImage::new(w, h, data).unwrap()
    }

    #[test]
    fn blur_spreads_impulse_and_dilate_fills_dark_pixel() {
        let impulse = gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]);
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, impulse.clone());
        let graph = CompositorGraph {
            nodes: vec![CompNode::Blur { radius: 1 }],
        };
        let out = graph.evaluate(AovChannel::Combined, &inputs).unwrap();
        // Center impulse spreads to neighbors at 1/3 strength.
        assert!((out.data[2 * 4] - 1.0 / 3.0).abs() < 1e-6);
        assert!((out.data[1 * 4] - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!(out.data[0], 0.0);

        let dark = gray(3, 1, &[1.0, 0.0, 1.0]);
        let mut inputs2 = BTreeMap::new();
        inputs2.insert(AovChannel::Combined, dark);
        let dilate = CompositorGraph {
            nodes: vec![CompNode::DilateErode { iterations: 1, erode: false }],
        };
        let filled = dilate.evaluate(AovChannel::Combined, &inputs2).unwrap();
        assert_eq!(filled.data[1 * 4], 1.0, "dilate fills the dark pixel from neighbors");

        let erode = CompositorGraph {
            nodes: vec![CompNode::DilateErode { iterations: 1, erode: true }],
        };
        let shrunk = erode.evaluate(AovChannel::Combined, &inputs2).unwrap();
        assert_eq!(shrunk.data[0], 0.0, "erode pulls dark neighbor into bright pixel");
    }

    #[test]
    fn color_balance_mix_and_mask_nodes() {
        let base = gray(2, 1, &[0.25, 1.0]);
        let mut inputs = BTreeMap::new();
        inputs.insert(AovChannel::Combined, base);
        inputs.insert(AovChannel::ObjectMask, gray(2, 1, &[0.0, 1.0]));
        inputs.insert(AovChannel::Specular, gray(2, 1, &[1.0, 0.0]));

        let identity = CompositorGraph {
            nodes: vec![CompNode::ColorBalance {
                lift: [0.0; 3],
                gamma: [1.0; 3],
                gain: [1.0; 3],
            }],
        };
        assert_eq!(
            identity.evaluate(AovChannel::Combined, &inputs).unwrap().data,
            inputs[&AovChannel::Combined].data
        );

        let mixed = CompositorGraph {
            nodes: vec![CompNode::MixWith {
                secondary: AovChannel::Specular,
                factor: 0.5,
            }],
        };
        let out = mixed.evaluate(AovChannel::Combined, &inputs).unwrap();
        assert!((out.data[0] - 0.625).abs() < 1e-6); // 0.25*.5 + 1*.5
        assert!((out.data[4] - 0.5).abs() < 1e-6);

        let masked = CompositorGraph {
            nodes: vec![CompNode::MaskMultiply { mask: AovChannel::ObjectMask }],
        };
        let out = masked.evaluate(AovChannel::Combined, &inputs).unwrap();
        assert_eq!(out.data[0], 0.0);
        assert_eq!(out.data[4], 1.0);

        // Dimension mismatch and missing inputs are hard errors.
        let mut bad = BTreeMap::new();
        bad.insert(AovChannel::Combined, gray(2, 1, &[0.0, 0.0]));
        bad.insert(AovChannel::Specular, gray(3, 1, &[0.0, 0.0, 0.0]));
        assert!(mixed.evaluate(AovChannel::Combined, &bad).is_err());
        assert!(FloatImage::new(2, 2, vec![0.0; 3]).is_err());
    }
}
