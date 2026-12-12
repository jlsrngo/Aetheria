//! Compositor filter algorithms (`scene_core::compositor::algos`,
//! kernel K-CMP3.1 foundation).
//!
//! Numeric helpers shared by the K-CMP3 filter nodes: truncated-kernel
//! Gaussian (Blender's recursive Deriche/Van Vliet IIR filters are
//! approximated by a normalized kernel truncated at 3 sigma — equal up
//! to truncation error, documented deviation), separable/general
//! convolution with edge clamp, summed-area-table box blur, bilinear
//! sampling, bilateral blur, directional blur, pixelate, posterize,
//! and the Blender-pin Filter kernels (`node_composite_filter.cc` at
//! `065ab41f`, including edge-magnitude mode and Factor mixing).

use serde::{Deserialize, Serialize};

use super::nodes::FloatImage;

/// Blur family selector (K-CMP3.1). `Box` preserves the legacy linear
/// kernel semantics; `FastGaussian`/`Gaussian` both evaluate the same
/// truncated Gaussian kernel in v1 (Blender's Deriche/Van Vliet
/// distinction is an IIR implementation detail, see module docs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurType {
    #[default]
    Box,
    FastGaussian,
    Gaussian,
    Bokeh,
    VariableSize,
}

/// Directional blur modes (K-CMP3.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectionalMode {
    #[default]
    Linear,
    Zoom,
    Spin,
}

/// Blender Filter node kernel types (pin `065ab41f`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    #[default]
    Soften,
    SharpenBox,
    SharpenDiamond,
    Laplace,
    Sobel,
    Prewitt,
    Kirsch,
    Shadow,
}

impl FilterKind {
    /// Row-major 3x3 kernel, top row first (edge kernels are X-direction;
    /// Y is the transpose, per Blender source).
    pub fn kernel(&self) -> [f32; 9] {
        match self {
            Self::Soften => [
                1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0,
                2.0 / 16.0, 4.0 / 16.0, 2.0 / 16.0,
                1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0,
            ],
            Self::SharpenBox => [
                -1.0, -1.0, -1.0,
                -1.0, 9.0, -1.0,
                -1.0, -1.0, -1.0,
            ],
            Self::SharpenDiamond => [
                0.0, -1.0, 0.0,
                -1.0, 5.0, -1.0,
                0.0, -1.0, 0.0,
            ],
            Self::Laplace => [
                -1.0 / 8.0, -1.0 / 8.0, -1.0 / 8.0,
                -1.0 / 8.0, 1.0, -1.0 / 8.0,
                -1.0 / 8.0, -1.0 / 8.0, -1.0 / 8.0,
            ],
            Self::Sobel => [
                1.0, 0.0, -1.0,
                2.0, 0.0, -2.0,
                1.0, 0.0, -1.0,
            ],
            Self::Prewitt => [
                1.0, 0.0, -1.0,
                1.0, 0.0, -1.0,
                1.0, 0.0, -1.0,
            ],
            Self::Kirsch => [
                5.0, -3.0, -2.0,
                5.0, -3.0, -2.0,
                5.0, -3.0, -2.0,
            ],
            Self::Shadow => [
                1.0, 2.0, 1.0,
                0.0, 1.0, 0.0,
                -1.0, -2.0, -1.0,
            ],
        }
    }

    /// Edge-magnitude filters (Laplace/Sobel/Prewitt/Kirsch in Blender).
    pub fn is_edge(&self) -> bool {
        matches!(
            self,
            Self::Laplace | Self::Sobel | Self::Prewitt | Self::Kirsch
        )
    }
}

fn px(img: &FloatImage, x: i32, y: i32, ch: usize) -> f32 {
    let cx = x.clamp(0, img.width as i32 - 1) as usize;
    let cy = y.clamp(0, img.height as i32 - 1) as usize;
    img.data[(cy * img.width as usize + cx) * 4 + ch]
}

/// Bilinear sample with edge clamp (all four channels).
pub(crate) fn bilinear_sample(img: &FloatImage, x: f32, y: f32) -> [f32; 4] {
    let x = x.clamp(0.0, (img.width - 1) as f32);
    let y = y.clamp(0.0, (img.height - 1) as f32);
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let mut out = [0.0f32; 4];
    for ch in 0..4 {
        let v00 = px(img, x0, y0, ch);
        let v10 = px(img, x0 + 1, y0, ch);
        let v01 = px(img, x0, y0 + 1, ch);
        let v11 = px(img, x0 + 1, y0 + 1, ch);
        out[ch] = v00 * (1.0 - fx) * (1.0 - fy)
            + v10 * fx * (1.0 - fy)
            + v01 * (1.0 - fx) * fy
            + v11 * fx * fy;
    }
    out
}

/// Normalized 1D Gaussian kernel truncated at 3 sigma (odd length).
pub(crate) fn gaussian_kernel_1d(sigma: f32) -> Result<Vec<f32>, String> {
    if !sigma.is_finite() || sigma <= 0.0 {
        return Err(format!(
            "[CHECK] gaussian sigma must be finite and > 0 (got {sigma})"
        ));
    }
    let radius = (3.0 * sigma).ceil() as i32;
    let mut kernel = Vec::with_capacity((2 * radius + 1) as usize);
    let mut sum = 0.0f32;
    for d in -radius..=radius {
        let v = (-(d as f32).powi(2) / (2.0 * sigma * sigma)).exp();
        kernel.push(v);
        sum += v;
    }
    for v in &mut kernel {
        *v /= sum;
    }
    Ok(kernel)
}

fn check_odd_kernel(len: usize, what: &str) -> Result<i32, String> {
    if len == 0 || len % 2 == 0 {
        return Err(format!(
            "[CHECK] {what} kernel length must be odd and non-empty (got {len})"
        ));
    }
    Ok((len as i32) / 2)
}

/// Separable convolution (X then Y), edge-clamped, all channels.
pub(crate) fn convolve_separable(
    img: &FloatImage,
    kx: &[f32],
    ky: &[f32],
) -> Result<FloatImage, String> {
    let rx = check_odd_kernel(kx.len(), "convolve X")?;
    let ry = check_odd_kernel(ky.len(), "convolve Y")?;
    let (w, h) = (img.width as i32, img.height as i32);
    let mut tmp = vec![0.0f32; img.data.len()];
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            for ch in 0..4 {
                let mut acc = 0.0f32;
                for (i, k) in kx.iter().enumerate() {
                    acc += k * px(img, x + i as i32 - rx, y, ch);
                }
                tmp[((y * w + x) * 4) as usize + ch] = acc;
            }
        }
    }
    let tmp_img = FloatImage {
        width: img.width,
        height: img.height,
        data: tmp,
    };
    for y in 0..h {
        for x in 0..w {
            for ch in 0..4 {
                let mut acc = 0.0f32;
                for (j, k) in ky.iter().enumerate() {
                    acc += k * px(&tmp_img, x, y + j as i32 - ry, ch);
                }
                out[((y * w + x) * 4) as usize + ch] = acc;
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// General 2D convolution, center-anchored, edge-clamped, all channels.
pub(crate) fn convolve_general(
    img: &FloatImage,
    kernel: &[f32],
    kw: u32,
    kh: u32,
) -> Result<FloatImage, String> {
    if kw == 0 || kh == 0 || kw % 2 == 0 || kh % 2 == 0 {
        return Err(format!(
            "[CHECK] convolve kernel dimensions must be odd and non-zero ({}x{})",
            kw, kh
        ));
    }
    if kernel.len() != (kw as usize) * (kh as usize) {
        return Err(format!(
            "[CHECK] convolve kernel length {} != {}x{}",
            kernel.len(),
            kw,
            kh
        ));
    }
    let (rw, rh) = ((kw as i32) / 2, (kh as i32) / 2);
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            for ch in 0..4 {
                let mut acc = 0.0f32;
                for j in 0..kh as i32 {
                    for i in 0..kw as i32 {
                        acc += kernel[(j * kw as i32 + i) as usize]
                            * px(img, x + i - rw, y + j - rh, ch);
                    }
                }
                out[((y * w + x) * 4) as usize + ch] = acc;
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Box blur via summed-area table over an edge-replicated pad
/// (mathematically the separable box kernel; foundation for Glare
/// downsampling in K-CMP3.2). `radius == 0` is the identity.
pub(crate) fn box_blur_sat(img: &FloatImage, radius: u32) -> FloatImage {
    if radius == 0 {
        return img.clone();
    }
    let r = radius as i32;
    let (w, h) = (img.width as i32, img.height as i32);
    let pw = w + 2 * r;
    let ph = h + 2 * r;
    // Summed-area table (pw+1) x (ph+1), per channel in one plane stride 4.
    let sw = (pw + 1) as usize;
    let mut sat = vec![0.0f32; sw * (ph as usize + 1) * 4];
    for y in 0..ph {
        let sy = (y - r).clamp(0, h - 1);
        let mut row_acc = [0.0f32; 4];
        for x in 0..pw {
            let sx = (x - r).clamp(0, w - 1);
            for ch in 0..4 {
                row_acc[ch] += px(img, sx, sy, ch);
            }
            let dst = (((y + 1) as usize) * sw + (x as usize + 1)) * 4;
            let up = ((y as usize) * sw + (x as usize + 1)) * 4;
            for ch in 0..4 {
                sat[dst + ch] = sat[up + ch] + row_acc[ch];
            }
        }
    }
    let win = (2 * r + 1) as f32;
    let denom = win * win;
    let mut out = vec![0.0f32; img.data.len()];
    let sat_at = |x: i32, y: i32, ch: usize| -> f32 {
        sat[((y as usize) * sw + x as usize) * 4 + ch]
    };
    for y in 0..h {
        for x in 0..w {
            // Window in padded coords: [x, x+2r] x [y, y+2r] inclusive.
            let (x1, y1, x2, y2) = ((x) as usize, (y) as usize, (x + 2 * r) as usize, (y + 2 * r) as usize);
            for ch in 0..4 {
                let sum = sat_at((x2 + 1) as i32, (y2 + 1) as i32, ch)
                    - sat_at(x1 as i32, (y2 + 1) as i32, ch)
                    - sat_at((x2 + 1) as i32, y1 as i32, ch)
                    + sat_at(x1 as i32, y1 as i32, ch);
                out[((y * w + x) * 4) as usize + ch] = sum / denom;
            }
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Self-guided bilateral blur (color weights from center difference,
/// spatial weights from the Gaussian kernel; alpha = center alpha).
pub(crate) fn bilateral_blur(
    img: &FloatImage,
    sigma_color: f32,
    sigma_space: f32,
) -> Result<FloatImage, String> {
    if !sigma_color.is_finite() || sigma_color <= 0.0 {
        return Err(format!(
            "[CHECK] bilateral sigma_color must be finite and > 0 (got {sigma_color})"
        ));
    }
    if !sigma_space.is_finite() || sigma_space <= 0.0 {
        return Err(format!(
            "[CHECK] bilateral sigma_space must be finite and > 0 (got {sigma_space})"
        ));
    }
    let radius = ((3.0 * sigma_space).ceil() as i32).clamp(1, 32);
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    let denom_c = 2.0 * sigma_color * sigma_color;
    let denom_s = 2.0 * sigma_space * sigma_space;
    for y in 0..h {
        for x in 0..w {
            let center = [px(img, x, y, 0), px(img, x, y, 1), px(img, x, y, 2)];
            let mut acc = [0.0f32; 3];
            let mut wsum = 0.0f32;
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let dr = px(img, x + dx, y + dy, 0) - center[0];
                    let dg = px(img, x + dx, y + dy, 1) - center[1];
                    let db = px(img, x + dx, y + dy, 2) - center[2];
                    let dist2 = (dx * dx + dy * dy) as f32;
                    let weight = (-dist2 / denom_s).exp()
                        * (-(dr * dr + dg * dg + db * db) / denom_c).exp();
                    acc[0] += weight * px(img, x + dx, y + dy, 0);
                    acc[1] += weight * px(img, x + dx, y + dy, 1);
                    acc[2] += weight * px(img, x + dx, y + dy, 2);
                    wsum += weight;
                }
            }
            let i = ((y * w + x) * 4) as usize;
            out[i] = acc[0] / wsum;
            out[i + 1] = acc[1] / wsum;
            out[i + 2] = acc[2] / wsum;
            out[i + 3] = px(img, x, y, 3);
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Directional blur (K-CMP3.1): `Linear` averages `iterations` bilinear
/// taps along `angle_deg` spanning `distance` px; `Zoom` averages taps
/// scaled about the image center (distance = percent spread, clamped
/// to 95%); `Spin` averages taps rotated about the center (distance =
/// total degrees).
pub(crate) fn directional_blur(
    img: &FloatImage,
    mode: DirectionalMode,
    iterations: u32,
    angle_deg: f32,
    distance: f32,
) -> Result<FloatImage, String> {
    if iterations == 0 {
        return Err("[CHECK] directional blur iterations must be >= 1".into());
    }
    if !angle_deg.is_finite() || !distance.is_finite() {
        return Err("[CHECK] directional blur angle/distance must be finite".into());
    }
    let (w, h) = (img.width as i32, img.height as i32);
    let (cx, cy) = ((w - 1) as f32 * 0.5, (h - 1) as f32 * 0.5);
    let n = iterations as i32;
    let angle = angle_deg.to_radians();
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for k in 0..n {
                let t = if n > 1 {
                    k as f32 / (n - 1) as f32 - 0.5
                } else {
                    0.0
                };
                let (sx, sy) = match mode {
                    DirectionalMode::Linear => (
                        x as f32 + t * distance * angle.cos(),
                        y as f32 + t * distance * angle.sin(),
                    ),
                    DirectionalMode::Zoom => {
                        let amt = (distance * 0.01).clamp(0.0, 0.95);
                        let s = 1.0 + t * 2.0 * amt;
                        (cx + (x as f32 - cx) * s, cy + (y as f32 - cy) * s)
                    }
                    DirectionalMode::Spin => {
                        let a = t * distance.to_radians();
                        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                        (
                            cx + dx * a.cos() - dy * a.sin(),
                            cy + dx * a.sin() + dy * a.cos(),
                        )
                    }
                };
                let v = bilinear_sample(img, sx, sy);
                for ch in 0..4 {
                    acc[ch] += v[ch];
                }
            }
            let i = ((y * w + x) * 4) as usize;
            for ch in 0..4 {
                out[i + ch] = acc[ch] / n as f32;
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Block-average pixelate (`pixel_size == 1` is the identity).
pub(crate) fn pixelate(img: &FloatImage, pixel_size: u32) -> Result<FloatImage, String> {
    if pixel_size == 0 {
        return Err("[CHECK] pixelate pixel_size must be >= 1".into());
    }
    let (w, h, s) = (img.width as usize, img.height as usize, pixel_size as usize);
    let mut out = vec![0.0f32; img.data.len()];
    for by in (0..h).step_by(s) {
        for bx in (0..w).step_by(s) {
            let x1 = (bx + s).min(w);
            let y1 = (by + s).min(h);
            let count = ((x1 - bx) * (y1 - by)) as f32;
            let mut acc = [0.0f32; 4];
            for y in by..y1 {
                for x in bx..x1 {
                    for ch in 0..4 {
                        acc[ch] += px(img, x as i32, y as i32, ch);
                    }
                }
            }
            for y in by..y1 {
                for x in bx..x1 {
                    let i = (y * w + x) * 4;
                    for ch in 0..4 {
                        out[i + ch] = acc[ch] / count;
                    }
                }
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Hard posterize quantization on RGB (alpha preserved); `steps >= 2`.
pub(crate) fn posterize(img: &FloatImage, steps: u32) -> Result<FloatImage, String> {
    if steps < 2 {
        return Err(format!(
            "[CHECK] posterize steps must be >= 2 (got {steps})"
        ));
    }
    let levels = (steps - 1) as f32;
    let mut out = img.data.clone();
    for px4 in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            px4[ch] = (px4[ch] * levels + 0.5).floor() / levels;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Blender-pin Filter node evaluation: edge kinds produce the
/// channel-wise gradient magnitude, other kinds the plain convolution;
/// both mix with the original by `factor` (clamped 0..=1). Non-edge
/// results clamp to >= 0 (all channels, as Blender); edge results keep
/// the original alpha.
pub(crate) fn filter_image(img: &FloatImage, kind: FilterKind, factor: f32) -> FloatImage {
    let kernel = kind.kernel();
    let f = factor.clamp(0.0, 1.0);
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if kind.is_edge() {
                let mut gx = [0.0f32; 3];
                let mut gy = [0.0f32; 3];
                for j in 0..3i32 {
                    for ii in 0..3i32 {
                        let kx = kernel[(j * 3 + ii) as usize];
                        let ky = kernel[(ii * 3 + j) as usize];
                        for ch in 0..3 {
                            let v = px(img, x + ii - 1, y + j - 1, ch);
                            gx[ch] += v * kx;
                            gy[ch] += v * ky;
                        }
                    }
                }
                for ch in 0..3 {
                    let magnitude = (gx[ch] * gx[ch] + gy[ch] * gy[ch]).sqrt();
                    out[i + ch] = img.data[i + ch] * (1.0 - f) + magnitude * f;
                }
                out[i + 3] = px(img, x, y, 3);
            } else {
                for ch in 0..4 {
                    let mut acc = 0.0f32;
                    for j in 0..3i32 {
                        for ii in 0..3i32 {
                            acc += kernel[(j * 3 + ii) as usize]
                                * px(img, x + ii - 1, y + j - 1, ch);
                        }
                    }
                    let mixed = img.data[i + ch] * (1.0 - f) + acc * f;
                    out[i + ch] = mixed.max(0.0);
                }
            }
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Glare modes (K-CMP3.2, Blender Glare node types).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlareType {
    #[default]
    FogGlow,
    Bloom,
    Streaks,
    Ghosts,
    SimpleStar,
    SunBeams,
}

fn bright_pass(img: &FloatImage, threshold: f32) -> FloatImage {
    let mut out = vec![0.0f32; img.data.len()];
    for (i, px) in img.data.chunks_exact(4).enumerate() {
        let luma = 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2];
        if luma > threshold {
            out[i * 4] = px[0];
            out[i * 4 + 1] = px[1];
            out[i * 4 + 2] = px[2];
            out[i * 4 + 3] = px[3];
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Blender Glare evaluation (K-CMP3.2): bright-pass highlights are
/// spread per `kind`, then mixed with the original by `mix`
/// (-1 = glare only, 0 = half/half, 1 = image only, Blender semantics);
/// output alpha is always the original alpha. Parameter mapping is
/// documented per mode in the parity report (Blender's internal
/// downsampling pyramids differ; result parity is the target).
#[allow(clippy::too_many_arguments)]
pub(crate) fn glare(
    img: &FloatImage,
    kind: GlareType,
    threshold: f32,
    mix: f32,
    size: u32,
    streaks: u32,
    angle_deg: f32,
    iterations: u32,
    sun_x: f32,
    sun_y: f32,
) -> Result<FloatImage, String> {
    if !threshold.is_finite() || !mix.is_finite() || !angle_deg.is_finite() {
        return Err("[CHECK] glare threshold/mix/angle must be finite".into());
    }
    if !sun_x.is_finite() || !sun_y.is_finite() {
        return Err("[CHECK] glare sun position must be finite".into());
    }
    if size == 0 {
        return Err("[CHECK] glare size must be >= 1".into());
    }
    if iterations == 0 {
        return Err("[CHECK] glare iterations must be >= 1".into());
    }
    let thr = threshold.clamp(0.0, 1.0);
    let highways = bright_pass(img, thr);
    let octaves = iterations.min(8);
    let glow: FloatImage = match kind {
        GlareType::FogGlow | GlareType::Bloom => {
            let base = if kind == GlareType::FogGlow {
                size.saturating_mul(4).max(1)
            } else {
                size.max(1)
            };
            let mut acc = vec![0.0f32; highways.data.len()];
            for i in 0..octaves {
                let radius = (base.saturating_mul(1u32 << i.min(10))).min(256);
                let blurred = box_blur_sat(&highways, radius);
                for (a, v) in acc.iter_mut().zip(blurred.data.iter()) {
                    *a += *v;
                }
            }
            let inv = 1.0 / octaves as f32;
            FloatImage {
                width: img.width,
                height: img.height,
                data: acc.iter().map(|v| v * inv).collect(),
            }
        }
        GlareType::Streaks => {
            if streaks == 0 {
                return Err("[CHECK] glare streaks count must be >= 1".into());
            }
            let mut acc = vec![0.0f32; highways.data.len()];
            for k in 0..streaks {
                let ang = angle_deg + (k as f32) * 180.0 / streaks as f32;
                let streak = directional_blur(
                    &highways,
                    DirectionalMode::Linear,
                    16,
                    ang,
                    size as f32 * 8.0,
                )?;
                for (a, v) in acc.iter_mut().zip(streak.data.iter()) {
                    *a += *v;
                }
            }
            let inv = 1.0 / streaks as f32;
            FloatImage {
                width: img.width,
                height: img.height,
                data: acc.iter().map(|v| v * inv).collect(),
            }
        }
        GlareType::Ghosts => {
            let count = octaves;
            let mut acc = highways.data.clone();
            let (w, h) = (img.width as i32, img.height as i32);
            for k in 1..=count {
                let ang = (angle_deg + k as f32 * 137.5).to_radians();
                let dist = size as f32 * (k as f32 + 1.0);
                let (dx, dy) = (dist * ang.cos(), dist * ang.sin());
                let gain = 0.5f32.powi(k as i32);
                for y in 0..h {
                    for x in 0..w {
                        let v = bilinear_sample(
                            &highways,
                            x as f32 - dx,
                            y as f32 - dy,
                        );
                        let i = ((y * w + x) * 4) as usize;
                        for ch in 0..3 {
                            acc[i + ch] += v[ch] * gain;
                        }
                    }
                }
            }
            FloatImage {
                width: img.width,
                height: img.height,
                data: acc,
            }
        }
        GlareType::SimpleStar => {
            let horiz = directional_blur(
                &highways,
                DirectionalMode::Linear,
                16,
                0.0,
                size as f32 * 16.0,
            )?;
            let vert = directional_blur(
                &highways,
                DirectionalMode::Linear,
                16,
                90.0,
                size as f32 * 16.0,
            )?;
            let mut data = vec![0.0f32; img.data.len()];
            for i in 0..data.len() {
                data[i] = (horiz.data[i] + vert.data[i]) * 0.5;
            }
            FloatImage {
                width: img.width,
                height: img.height,
                data,
            }
        }
        GlareType::SunBeams => {
            let taps = iterations.clamp(1, 64);
            let spread = (size as f32 * 0.1).clamp(0.0, 4.0);
            let (sx, sy) = (
                (img.width - 1) as f32 * sun_x.clamp(0.0, 1.0),
                (img.height - 1) as f32 * sun_y.clamp(0.0, 1.0),
            );
            let (w, h) = (img.width as i32, img.height as i32);
            let mut data = vec![0.0f32; img.data.len()];
            for y in 0..h {
                for x in 0..w {
                    let mut acc = [0.0f32; 4];
                    for k in 0..taps {
                        let s = if taps > 1 {
                            (k as f32) / (taps - 1) as f32 * (1.0 + spread)
                        } else {
                            0.0
                        };
                        let v = bilinear_sample(
                            &highways,
                            sx + (x as f32 - sx) * s,
                            sy + (y as f32 - sy) * s,
                        );
                        for ch in 0..4 {
                            acc[ch] += v[ch];
                        }
                    }
                    let i = ((y * w + x) * 4) as usize;
                    for ch in 0..4 {
                        data[i + ch] = acc[ch] / taps as f32;
                    }
                }
            }
            FloatImage {
                width: img.width,
                height: img.height,
                data,
            }
        }
    };

    let t = ((mix.clamp(-1.0, 1.0)) + 1.0) * 0.5;
    let mut out = vec![0.0f32; img.data.len()];
    for i in (0..img.data.len()).step_by(4) {
        for ch in 0..3 {
            out[i + ch] = img.data[i + ch] * t + glow.data[i + ch] * (1.0 - t);
        }
        out[i + 3] = img.data[i + 3];
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Extracts a normalized convolution kernel from a bokeh image's
/// luminance (odd dimensions required, positive sum required).
pub(crate) fn bokeh_kernel(bokeh: &FloatImage) -> Result<(Vec<f32>, u32, u32), String> {
    if bokeh.width == 0 || bokeh.height == 0 || bokeh.width % 2 == 0 || bokeh.height % 2 == 0 {
        return Err(format!(
            "[CHECK] bokeh kernel dimensions must be odd and non-zero ({}x{})",
            bokeh.width, bokeh.height
        ));
    }
    let mut kernel: Vec<f32> = Vec::with_capacity((bokeh.width as usize) * (bokeh.height as usize));
    let mut sum = 0.0f32;
    for px in bokeh.data.chunks_exact(4) {
        let luma = (px[0] + px[1] + px[2]) / 3.0;
        kernel.push(luma);
        sum += luma;
    }
    if !sum.is_finite() || sum <= 0.0 {
        return Err(format!(
            "[CHECK] bokeh kernel sum must be positive (got {sum})"
        ));
    }
    for k in &mut kernel {
        *k /= sum;
    }
    Ok((kernel, bokeh.width, bokeh.height))
}

/// Bokeh blur: convolution with the normalized bokeh-image kernel.
pub(crate) fn bokeh_blur(img: &FloatImage, bokeh: &FloatImage) -> Result<FloatImage, String> {
    let (kernel, kw, kh) = bokeh_kernel(bokeh)?;
    convolve_general(img, &kernel, kw, kh)
}

/// Depth-of-field defocus (K-CMP3.3): per-pixel gather box radius
/// `clamp(|z - focus_z| * scale, 0, max_blur)` where `z` is the depth
/// image's red channel in the same units as `focus_z`. In-focus pixels
/// (`z == focus_z`) are unchanged. Blender's f-stop/aperture circle
/// derivation is approximated by the explicit `scale`/`max_blur`
/// mapping (documented deviation).
pub(crate) fn defocus_blur(
    img: &FloatImage,
    z: &FloatImage,
    focus_z: f32,
    max_blur: f32,
    scale: f32,
) -> Result<FloatImage, String> {
    if z.width != img.width || z.height != img.height {
        return Err(format!(
            "[CHECK] defocus depth dimensions {}x{} differ from image {}x{}",
            z.width, z.height, img.width, img.height
        ));
    }
    if !focus_z.is_finite() || !max_blur.is_finite() || !scale.is_finite() {
        return Err("[CHECK] defocus parameters must be finite".into());
    }
    if max_blur < 0.0 {
        return Err("[CHECK] defocus max_blur must be >= 0".into());
    }
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let zv = z.data[i];
            let r = ((zv - focus_z).abs() * scale).clamp(0.0, max_blur).round() as i32;
            if r == 0 {
                out[i..i + 4].copy_from_slice(&img.data[i..i + 4]);
                continue;
            }
            let mut acc = [0.0f32; 4];
            let mut count = 0.0f32;
            for dy in -r..=r {
                for dx in -r..=r {
                    let cx = (x + dx).clamp(0, w - 1) as usize;
                    let cy = (y + dy).clamp(0, h - 1) as usize;
                    let si = (cy * img.width as usize + cx) * 4;
                    for ch in 0..4 {
                        acc[ch] += img.data[si + ch];
                    }
                    count += 1.0;
                }
            }
            for ch in 0..4 {
                out[i + ch] = acc[ch] / count;
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Motion-vector blur (K-CMP3.3): per-pixel average of `samples`
/// bilinear taps spread symmetrically along the vector image's
/// (R, G) velocity in pixels, scaled by `scale`.
pub(crate) fn vector_blur(
    img: &FloatImage,
    vector: &FloatImage,
    samples: u32,
    scale: f32,
) -> Result<FloatImage, String> {
    if vector.width != img.width || vector.height != img.height {
        return Err(format!(
            "[CHECK] vector blur vector dimensions {}x{} differ from image {}x{}",
            vector.width, vector.height, img.width, img.height
        ));
    }
    if samples == 0 {
        return Err("[CHECK] vector blur samples must be >= 1".into());
    }
    if !scale.is_finite() {
        return Err("[CHECK] vector blur scale must be finite".into());
    }
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (vx, vy) = (vector.data[i] * scale, vector.data[i + 1] * scale);
            let mut acc = [0.0f32; 4];
            for k in 0..samples as i32 {
                let t = if samples > 1 {
                    k as f32 / (samples - 1) as f32 - 0.5
                } else {
                    0.0
                };
                let v = bilinear_sample(img, x as f32 + vx * t, y as f32 + vy * t);
                for ch in 0..4 {
                    acc[ch] += v[ch];
                }
            }
            for ch in 0..4 {
                out[i + ch] = acc[ch] / samples as f32;
            }
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Dilate/Erode modes (K-CMP3.4): `Step` is the legacy iterative 3x3
/// kernel; `Distance` gathers a disc of radius `distance`; `Feather`
/// softens the alpha edge over `distance` px via a jump-flood signed
/// distance field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DilateErodeMode {
    #[default]
    Step,
    Distance,
    Feather,
}

/// Kuwahara modes (K-CMP3.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KuwaharaMode {
    #[default]
    Classic,
    Anisotropic,
}

fn dist2(a: (i32, i32), b: (i32, i32)) -> i64 {
    let dx = a.0 as i64 - b.0 as i64;
    let dy = a.1 as i64 - b.1 as i64;
    dx * dx + dy * dy
}

/// Jump Flooding nearest-seed Voronoi diagram over a w*h grid
/// (seeds outside the grid are ignored; pixels unreachable from any
/// seed keep (-1, -1)).
fn voronoi_nearest(w: usize, h: usize, seeds: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut grid = vec![(-1i32, -1i32); w * h];
    for &(sx, sy) in seeds {
        if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
            grid[(sy as usize) * w + sx as usize] = (sx, sy);
        }
    }
    let max_dim = w.max(h).max(1);
    let mut step = 1usize;
    while step * 2 <= max_dim {
        step *= 2;
    }
    loop {
        let mut next = grid.clone();
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let idx = (y as usize) * w + x as usize;
                let mut best = grid[idx];
                let mut best_d = if best.0 < 0 { i64::MAX } else { dist2(best, (x, y)) };
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x + dx * step as i32, y + dy * step as i32);
                        if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                            continue;
                        }
                        let cand = grid[(ny as usize) * w + nx as usize];
                        if cand.0 < 0 {
                            continue;
                        }
                        let d = dist2(cand, (x, y));
                        if d < best_d {
                            best_d = d;
                            best = cand;
                        }
                    }
                }
                next[idx] = best;
            }
        }
        grid = next;
        if step == 1 {
            break;
        }
        step /= 2;
    }
    grid
}

/// Signed distance to the alpha=0.5 edge: positive inside foreground
/// (distance to nearest background seed), negative outside (negative
/// distance to nearest foreground seed). Missing class is capped at
/// the image diagonal.
fn signed_alpha_distance(img: &FloatImage) -> Vec<f32> {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut fg: Vec<(i32, i32)> = Vec::new();
    let mut bg: Vec<(i32, i32)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = img.data[(y * w + x) * 4 + 3];
            if a > 0.5 {
                fg.push((x as i32, y as i32));
            } else {
                bg.push((x as i32, y as i32));
            }
        }
    }
    let cap = (w + h) as f32;
    let near_bg = voronoi_nearest(w, h, &bg);
    let near_fg = voronoi_nearest(w, h, &fg);
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let alpha = img.data[idx * 4 + 3];
            out[idx] = if alpha > 0.5 {
                let s = near_bg[idx];
                if s.0 < 0 {
                    cap
                } else {
                    (dist2(s, (x as i32, y as i32)) as f32).sqrt()
                }
            } else {
                let s = near_fg[idx];
                if s.0 < 0 {
                    -cap
                } else {
                    -(dist2(s, (x as i32, y as i32)) as f32).sqrt()
                }
            };
        }
    }
    out
}

/// Feathered alpha edge (K-CMP3.4): alpha becomes a smooth ramp of
/// half-width `width_px` centered on the edge shifted outward
/// (dilate) or inward (erode) by `width_px`. RGB preserved.
pub(crate) fn feather_alpha(
    img: &FloatImage,
    erode: bool,
    width_px: f32,
) -> Result<FloatImage, String> {
    if !width_px.is_finite() || width_px <= 0.0 {
        return Err(format!(
            "[CHECK] feather width must be finite and > 0 (got {width_px})"
        ));
    }
    let signed = signed_alpha_distance(img);
    let shift = if erode { -width_px } else { width_px };
    let mut data = img.data.clone();
    for (i, s) in signed.iter().enumerate() {
        data[i * 4 + 3] = (0.5 + (s + shift) / (2.0 * width_px)).clamp(0.0, 1.0);
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data,
    })
}

/// Disc-structuring-element dilate/erode (K-CMP3.4 Distance mode):
/// max (dilate) or min (erode) over the disc of `distance` px radius.
pub(crate) fn dilate_erode_disc(
    img: &FloatImage,
    erode: bool,
    distance: f32,
) -> Result<FloatImage, String> {
    if !distance.is_finite() || distance < 0.0 {
        return Err(format!(
            "[CHECK] dilate/erode distance must be finite and >= 0 (got {distance})"
        ));
    }
    let r = distance.round() as i32;
    if r == 0 {
        return Ok(img.clone());
    }
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let mut best = [f32::NEG_INFINITY; 4];
            if erode {
                best = [f32::INFINITY; 4];
            }
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r * r {
                        continue;
                    }
                    for ch in 0..4 {
                        let v = px(img, x + dx, y + dy, ch);
                        if erode {
                            best[ch] = best[ch].min(v);
                        } else {
                            best[ch] = best[ch].max(v);
                        }
                    }
                }
            }
            let i = ((y * w + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&best);
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Hole filling by BFS layer diffusion from known pixels (K-CMP3.4
/// Inpaint): hole = mask red channel > 0.5; each layer averages the
/// already-filled 4-neighbors. Whole-image holes are `[CHECK]` errors.
pub(crate) fn inpaint_fill(img: &FloatImage, mask: &FloatImage) -> Result<FloatImage, String> {
    if mask.width != img.width || mask.height != img.height {
        return Err(format!(
            "[CHECK] inpaint mask dimensions {}x{} differ from image {}x{}",
            mask.width, mask.height, img.width, img.height
        ));
    }
    let (w, h) = (img.width as usize, img.height as usize);
    let mut filled: Vec<bool> = (0..w * h).map(|i| mask.data[i * 4] <= 0.5).collect();
    if !filled.iter().any(|f| *f) {
        return Err("[CHECK] inpaint mask covers the whole image (no known pixels)".into());
    }
    let mut out = img.data.clone();
    loop {
        let mut pending: Vec<(usize, [f32; 4])> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if filled[idx] {
                    continue;
                }
                let mut acc = [0.0f32; 4];
                let mut count = 0.0f32;
                for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        continue;
                    }
                    let ni = (ny as usize) * w + nx as usize;
                    if filled[ni] {
                        for ch in 0..4 {
                            acc[ch] += out[ni * 4 + ch];
                        }
                        count += 1.0;
                    }
                }
                if count > 0.0 {
                    pending.push((idx, [acc[0] / count, acc[1] / count, acc[2] / count, acc[3] / count]));
                }
            }
        }
        if pending.is_empty() {
            break;
        }
        for (idx, v) in pending {
            out[idx * 4..idx * 4 + 4].copy_from_slice(&v);
            filled[idx] = true;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// 3x3 per-channel median despeckle (K-CMP3.4; alpha = center alpha).
/// Documented approximation of Blender's selective despeckle blur.
pub(crate) fn despeckle_median(img: &FloatImage) -> FloatImage {
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            for ch in 0..3 {
                let mut vals = [0.0f32; 9];
                let mut n = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        vals[n] = px(img, x + dx, y + dy, ch);
                        n += 1;
                    }
                }
                vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                out[i + ch] = vals[4];
            }
            out[i + 3] = px(img, x, y, 3);
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Edge-aware smoothing stand-in for SMAA (K-CMP3.4): pixels whose
/// luma gradient exceeds `threshold` are averaged with their two
/// neighbors along the edge tangent; flat pixels pass through.
/// Documented deviation: no SMAA area lookup tables / subpixel search.
pub(crate) fn smaa_edge_smooth(img: &FloatImage, threshold: f32) -> FloatImage {
    let luma = |x: i32, y: i32| -> f32 {
        0.2126 * px(img, x, y, 0) + 0.7152 * px(img, x, y, 1) + 0.0722 * px(img, x, y, 2)
    };
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = img.data.clone();
    for y in 0..h {
        for x in 0..w {
            let gx = (luma(x + 1, y) - luma(x - 1, y)).abs();
            let gy = (luma(x, y + 1) - luma(x, y - 1)).abs();
            if gx.max(gy) <= threshold {
                continue;
            }
            let i = ((y * w + x) * 4) as usize;
            // Tangent direction: perpendicular to the dominant gradient.
            let (ax, ay) = if gx >= gy {
                (x, y - 1)
            } else {
                (x - 1, y)
            };
            let (bx, by) = if gx >= gy { (x, y + 1) } else { (x + 1, y) };
            for ch in 0..4 {
                out[i + ch] = (px(img, ax, ay, ch) + px(img, bx, by, ch)) * 0.5;
            }
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn quadrant_stats(img: &FloatImage, center: (i32, i32), offsets: &[(i32, i32)]) -> ([f32; 3], f32) {
    let mut mean = [0.0f32; 3];
    let mut count = 0.0f32;
    let mut vals: Vec<[f32; 3]> = Vec::with_capacity(offsets.len());
    for &(dx, dy) in offsets {
        let v = [
            px(img, center.0 + dx, center.1 + dy, 0),
            px(img, center.0 + dx, center.1 + dy, 1),
            px(img, center.0 + dx, center.1 + dy, 2),
        ];
        for ch in 0..3 {
            mean[ch] += v[ch];
        }
        vals.push(v);
        count += 1.0;
    }
    for ch in 0..3 {
        mean[ch] /= count;
    }
    let mut var = 0.0f32;
    for v in &vals {
        for ch in 0..3 {
            var += (v[ch] - mean[ch]).powi(2);
        }
    }
    (mean, var / count)
}

/// Classic Kuwahara filter (K-CMP3.4): per pixel, the mean of the
/// lowest-variance quadrant (radius `radius`, quadrants include the
/// center) replaces RGB; alpha = center alpha.
pub(crate) fn kuwahara_classic(img: &FloatImage, radius: u32) -> FloatImage {
    let r = radius as i32;
    let mut nw: Vec<(i32, i32)> = Vec::new();
    let mut ne: Vec<(i32, i32)> = Vec::new();
    let mut sw: Vec<(i32, i32)> = Vec::new();
    let mut se: Vec<(i32, i32)> = Vec::new();
    for dy in -r..=0 {
        for dx in -r..=0 {
            nw.push((dx, dy));
        }
    }
    for dy in -r..=0 {
        for dx in 0..=r {
            ne.push((dx, dy));
        }
    }
    for dy in 0..=r {
        for dx in -r..=0 {
            sw.push((dx, dy));
        }
    }
    for dy in 0..=r {
        for dx in 0..=r {
            se.push((dx, dy));
        }
    }
    let quadrants = [nw, ne, sw, se];
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let mut best_mean = [0.0f32; 3];
            let mut best_var = f32::INFINITY;
            for offsets in &quadrants {
                let (mean, var) = quadrant_stats(img, (x, y), offsets);
                if var < best_var {
                    best_var = var;
                    best_mean = mean;
                }
            }
            let i = ((y * w + x) * 4) as usize;
            out[i] = best_mean[0];
            out[i + 1] = best_mean[1];
            out[i + 2] = best_mean[2];
            out[i + 3] = px(img, x, y, 3);
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Simplified anisotropic Kuwahara (K-CMP3.4): 8 disc sectors rotated
/// by the local luma-gradient angle; lowest-variance sector mean wins.
/// Deviation: Blender uses elliptic structuring tensors; sectors here
/// are circular wedges rotated by the gradient direction.
pub(crate) fn kuwahara_anisotropic(img: &FloatImage, radius: u32) -> FloatImage {
    let r = radius as i32;
    let luma = |x: i32, y: i32| -> f32 {
        0.2126 * px(img, x, y, 0) + 0.7152 * px(img, x, y, 1) + 0.0722 * px(img, x, y, 2)
    };
    let (w, h) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let gx = luma(x + 1, y) - luma(x - 1, y);
            let gy = luma(x, y + 1) - luma(x, y - 1);
            let base_angle = gy.atan2(gx);
            let mut best_mean = [0.0f32; 3];
            let mut best_var = f32::INFINITY;
            for sector in 0..8 {
                let center_angle = base_angle + (sector as f32) * std::f32::consts::FRAC_PI_4;
                let mut offsets: Vec<(i32, i32)> = Vec::new();
                for dy in -r..=r {
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        if dx == 0 && dy == 0 {
                            offsets.push((dx, dy));
                            continue;
                        }
                        let mut da = ((dy as f32).atan2(dx as f32) - center_angle)
                            .rem_euclid(std::f32::consts::TAU);
                        if da > std::f32::consts::PI {
                            da -= std::f32::consts::TAU;
                        }
                        if da.abs() <= std::f32::consts::FRAC_PI_4 {
                            offsets.push((dx, dy));
                        }
                    }
                }
                let (mean, var) = quadrant_stats(img, (x, y), &offsets);
                if var < best_var {
                    best_var = var;
                    best_mean = mean;
                }
            }
            let i = ((y * w + x) * 4) as usize;
            out[i] = best_mean[0];
            out[i + 1] = best_mean[1];
            out[i + 2] = best_mean[2];
            out[i + 3] = px(img, x, y, 3);
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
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
        FloatImage {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn gaussian_kernel_is_normalized_symmetric_with_analytic_ratio() {
        let k = gaussian_kernel_1d(1.0).unwrap();
        assert_eq!(k.len(), 7, "3 sigma at sigma=1 -> radius 3");
        let sum: f32 = k.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "normalized: {sum}");
        for i in 0..3 {
            assert!((k[i] - k[6 - i]).abs() < 1e-7, "symmetric at {i}");
        }
        // Gaussian ratio k(1)/k(0) = exp(-1/(2 sigma^2)) = exp(-0.5).
        let ratio = k[4] / k[3];
        assert!((ratio - (-0.5f32).exp()).abs() < 1e-6, "ratio {ratio}");
        assert!(gaussian_kernel_1d(0.0).is_err());
        assert!(gaussian_kernel_1d(-1.0).is_err());
        assert!(gaussian_kernel_1d(f32::NAN).is_err());
    }

    #[test]
    fn sat_box_matches_naive_impulse_spread() {
        // 5x1 impulse, radius 1 -> [0, 1/3, 1/3, 1/3, 0] (same oracle as
        // the separable CPU blur kernel).
        let img = gray(5, 1, &[0.0, 0.0, 1.0, 0.0, 0.0]);
        let out = box_blur_sat(&img, 1);
        let want = [0.0f32, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0];
        for x in 0..5 {
            assert!(
                (out.data[x * 4] - want[x]).abs() < 1e-6,
                "sat x={x} {} != {}",
                out.data[x * 4],
                want[x]
            );
        }
        // Radius 0 is identity.
        assert_eq!(box_blur_sat(&img, 0).data, img.data);
    }

    #[test]
    fn separable_identity_kernel_and_sobel_magnitude() {
        let img = gray(2, 2, &[0.25, 0.5, 0.75, 1.0]);
        let ident = convolve_separable(&img, &[0.0, 1.0, 0.0], &[0.0, 1.0, 0.0]).unwrap();
        assert_eq!(ident.data, img.data);

        // Vertical step edge, Sobel magnitude at center = 4 (gx=-4, gy=0).
        let mut step = Vec::new();
        for row in 0..3 {
            for col in 0..3 {
                let v = if col == 2 { 1.0 } else { 0.0 };
                step.push(v);
                let _ = row;
            }
        }
        let img = gray(3, 3, &step);
        let out = filter_image(&img, FilterKind::Sobel, 1.0);
        let center = (1 * 3 + 1) * 4;
        assert!((out.data[center] - 4.0).abs() < 1e-6, "sobel center: {}", out.data[center]);
        assert!((out.data[center + 3] - 1.0).abs() < 1e-6, "alpha preserved");

        // Soften preserves a flat field; Sharpen amplifies an impulse.
        let flat = gray(3, 3, &[0.4; 9]);
        let soft = filter_image(&flat, FilterKind::Soften, 1.0);
        assert!((soft.data[center] - 0.4).abs() < 1e-6);
        let imp = gray(3, 3, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        let sharp = filter_image(&imp, FilterKind::SharpenBox, 1.0);
        assert!((sharp.data[center] - 9.0).abs() < 1e-6, "sharpen center: {}", sharp.data[center]);
    }
}
