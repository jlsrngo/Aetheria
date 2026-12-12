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

/// Color Balance modes (K-CMP4.1). `LegacyLgg` preserves the historic
/// linear-kernel formula (`gain * pow(max(c+lift,0), gamma)`) for
/// backward compatibility; the Blender modes are formula-exact from
/// `node_composite_color_balance.cc` at the parity pin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorBalanceMode {
    #[default]
    LegacyLgg,
    LiftGammaGain,
    AscCdl,
    Whitepoint,
}

/// One ColorCorrection tonal band (K-CMP4.1); defaults are identity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorCorrectionBand {
    #[serde(default = "default_cc_one")]
    pub saturation: f32,
    #[serde(default = "default_cc_one")]
    pub contrast: f32,
    #[serde(default = "default_cc_one")]
    pub gamma: f32,
    #[serde(default = "default_cc_one")]
    pub gain: f32,
    #[serde(default)]
    pub offset: f32,
}

fn default_cc_one() -> f32 {
    1.0
}

impl Default for ColorCorrectionBand {
    fn default() -> Self {
        Self {
            saturation: 1.0,
            contrast: 1.0,
            gamma: 1.0,
            gain: 1.0,
            offset: 0.0,
        }
    }
}

/// ToneMap types (K-CMP4.1, Blender pin defaults to Photoreceptor).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapType {
    RhSimple,
    #[default]
    Photoreceptor,
}

/// Levels statistics channel (K-CMP4.1; Blender Levels node semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelsChannel {
    #[default]
    Combined,
    Red,
    Green,
    Blue,
    LuminanceBt709,
}

fn luma709(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn mix_factor(f: f32) -> f32 {
    // Blender interpolates with min(factor, 1) (no lower clamp).
    f.min(1.0)
}

/// Blender Lift/Gamma/Gain (pin-exact formula; lift/gamma/gain are the
/// already-combined base+color per-channel values).
pub(crate) fn blender_lift_gamma_gain(
    img: &FloatImage,
    lift: [f32; 3],
    gamma: [f32; 3],
    gain: [f32; 3],
    factor: f32,
) -> FloatImage {
    let f = mix_factor(factor);
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            let lift_balanced = (px[ch] - 1.0) * (2.0 - lift[ch]) + 1.0;
            let gain_balanced = (lift_balanced * gain[ch]).max(0.0);
            let g = gamma[ch].max(1e-6);
            let corrected = gain_balanced.powf(1.0 / g);
            px[ch] = px[ch] * (1.0 - f) + corrected * f;
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Blender ASC-CDL Offset/Power/Slope (pin-exact): `pow(max(c*slope +
/// offset, 0), power)` per channel, mixed by `factor`.
pub(crate) fn asc_cdl(
    img: &FloatImage,
    offset: [f32; 3],
    power: [f32; 3],
    slope: [f32; 3],
    factor: f32,
) -> FloatImage {
    let f = mix_factor(factor);
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            let balanced = (px[ch] * slope[ch] + offset[ch]).max(0.0);
            let corrected = balanced.powf(power[ch]);
            px[ch] = px[ch] * (1.0 - f) + corrected * f;
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn mat3_mul(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

fn mat3_inv(m: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let inv_det = 1.0 / det;
    [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det,
        ],
    ]
}

fn mat3_vec(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Planckian locus xy from color temperature (Kim et al. approximation,
/// documented deviation from Blender's table) with a small tint shift
/// on y. Identity adaptation (in == out) is exact regardless.
fn whitepoint_xy(temp_k: f32, tint: f32) -> [f32; 3] {
    let temp = temp_k.clamp(1667.0, 25000.0);
    let inv = 1000.0 / temp;
    let x = if temp <= 4000.0 {
        -0.2661239 * inv.powi(3) - 0.2343589 * inv.powi(2) + 0.8776956 * inv + 0.179910
    } else {
        -3.0258469 * inv.powi(3) + 2.1070379 * inv.powi(2) + 0.2226347 * inv + 0.240390
    };
    let y = -0.9549476 * x.powi(3) - 1.3748300 * x.powi(2) + 2.0911430 * x - 0.1674888;
    // Tint shifts green/magenta: documented small linear y offset
    // (Blender's exact tint curve is approximated; identity case exact).
    let y = (y - tint * 0.0001).max(0.01);
    [x / y, 1.0, (1.0 - x - y) / y]
}

const SCENE_TO_XYZ: [[f32; 3]; 3] = [
    [0.41239079926595934, 0.357584339383878, 0.1804807884018343],
    [0.21263900587151027, 0.715168678767756, 0.07219231536073371],
    [0.01933081871559182, 0.11919477979462598, 0.9505321522496607],
];

const BRADFORD: [[f32; 3]; 3] = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

/// White-point chromatic adaptation (K-CMP4.1): Bradford adaptation in
/// XYZ between the input and output white points, mixed by `factor`
/// (Blender `min(factor, 1)` semantics). Identical in/out points are
/// the exact identity.
pub(crate) fn whitepoint_balance(
    img: &FloatImage,
    input_temp: f32,
    input_tint: f32,
    output_temp: f32,
    output_tint: f32,
    factor: f32,
) -> Result<FloatImage, String> {
    for (name, v) in [
        ("input temperature", input_temp),
        ("input tint", input_tint),
        ("output temperature", output_temp),
        ("output tint", output_tint),
        ("factor", factor),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] whitepoint {name} must be finite"));
        }
    }
    let src = whitepoint_xy(input_temp, input_tint);
    let dst = whitepoint_xy(output_temp, output_tint);
    let cone_src = mat3_vec(BRADFORD, src);
    let cone_dst = mat3_vec(BRADFORD, dst);
    let mut adapt = [[0.0f32; 3]; 3];
    for i in 0..3 {
        adapt[i][i] = cone_dst[i] / cone_src[i];
    }
    let matrix = mat3_mul(
        mat3_inv(SCENE_TO_XYZ),
        mat3_mul(
            mat3_inv(BRADFORD),
            mat3_mul(adapt, mat3_mul(BRADFORD, SCENE_TO_XYZ)),
        ),
    );
    let f = mix_factor(factor);
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let balanced = mat3_vec(matrix, [px[0], px[1], px[2]]);
        for ch in 0..3 {
            px[ch] = px[ch] * (1.0 - f) + balanced[ch] * f;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Blender ColorCorrection (pin-exact structure): tonal band weights
/// by mean level with 0.1 margins, master scaling, gamut clamp via
/// `max(min(orig, 0), corrected)`, fallback pow, per-pixel `mask`
/// (0..=1 already resolved by the caller), channel enables.
#[allow(clippy::too_many_arguments)]
pub(crate) fn color_correction(
    img: &FloatImage,
    master: &ColorCorrectionBand,
    highlights: &ColorCorrectionBand,
    midtones: &ColorCorrectionBand,
    shadows: &ColorCorrectionBand,
    start_midtones: f32,
    end_midtones: f32,
    apply: [bool; 3],
    mask: &[f32],
) -> FloatImage {
    let margin = 0.10f32;
    let margin_divider = 0.5 / margin;
    let mut out = img.data.clone();
    for (i, px) in out.chunks_exact_mut(4).enumerate() {
        let level = (px[0] + px[1] + px[2]) / 3.0;
        let (mut ls, mut lm, mut lh) = (0.0f32, 0.0f32, 0.0f32);
        if level < start_midtones - margin {
            ls = 1.0;
        } else if level < start_midtones + margin {
            lm = (level - start_midtones) * margin_divider + 0.5;
            ls = 1.0 - lm;
        } else if level < end_midtones - margin {
            lm = 1.0;
        } else if level < end_midtones + margin {
            lh = (level - end_midtones) * margin_divider + 0.5;
            lm = 1.0 - lh;
        } else {
            lh = 1.0;
        }
        let contrast = (ls * shadows.contrast + lm * midtones.contrast + lh * highlights.contrast)
            * master.contrast;
        let saturation =
            (ls * shadows.saturation + lm * midtones.saturation + lh * highlights.saturation)
                * master.saturation;
        let gamma = (ls * shadows.gamma + lm * midtones.gamma + lh * highlights.gamma)
            * master.gamma;
        let gain = (ls * shadows.gain + lm * midtones.gain + lh * highlights.gain) * master.gain;
        let offset = ls * shadows.offset
            + lm * midtones.offset
            + lh * highlights.offset
            + master.offset;
        let luma = luma709(px[0], px[1], px[2]);
        let m = mask.get(i).copied().unwrap_or(1.0).min(1.0);
        for ch in 0..3 {
            if !apply[ch] {
                continue;
            }
            let mut corrected = luma + saturation * (px[ch] - luma);
            corrected = 0.5 + (corrected - 0.5) * contrast;
            corrected = corrected * gain + offset;
            corrected = corrected.max(px[ch].min(0.0));
            corrected = if corrected >= 0.0 && gamma > 0.0 {
                corrected.powf(1.0 / gamma)
            } else {
                corrected
            };
            px[ch] = px[ch] * (1.0 - m) + corrected * m;
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Exposure in stops: RGB multiplied by `2^stops` (alpha preserved).
pub(crate) fn exposure_grade(img: &FloatImage, stops: f32) -> Result<FloatImage, String> {
    if !stops.is_finite() {
        return Err("[CHECK] exposure stops must be finite".into());
    }
    let gain = stops.exp2();
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            px[ch] *= gain;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Global RGB min/max stretch to 0..=1 (alpha preserved; flat images
/// pass through unchanged).
pub(crate) fn normalize_image(img: &FloatImage) -> FloatImage {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for px in img.data.chunks_exact(4) {
        for ch in 0..3 {
            lo = lo.min(px[ch]);
            hi = hi.max(px[ch]);
        }
    }
    if !(hi > lo) {
        return img.clone();
    }
    let span = hi - lo;
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            px[ch] = (px[ch] - lo) / span;
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn safe_divide(a: f32, b: f32) -> f32 {
    if b != 0.0 {
        a / b
    } else {
        0.0
    }
}

fn log_luminance_stats(img: &FloatImage) -> (f32, f32, f32) {
    // (avg log luma, log max, log min) with Blender's 1e-5 floors.
    let mut sum_log = 0.0f64;
    let mut max_l = 0.0f32;
    let mut min_l = f32::INFINITY;
    for px in img.data.chunks_exact(4) {
        let l = luma709(px[0], px[1], px[2]);
        sum_log += (l.max(1e-5)).ln() as f64;
        max_l = max_l.max(l);
        min_l = min_l.min(l);
    }
    let n = (img.width as usize * img.height as usize).max(1) as f64;
    (
        (sum_log / n) as f32,
        max_l.max(1e-5).ln(),
        min_l.max(1e-5).ln(),
    )
}

/// Reinhard RhSimple tone mapping (K-CMP4.1, pin-exact CPU path):
/// geometric-mean key scaling, balance denominator, optional gamma.
pub(crate) fn tone_map_simple(
    img: &FloatImage,
    key: f32,
    balance: f32,
    gamma: f32,
) -> Result<FloatImage, String> {
    if !key.is_finite() || !balance.is_finite() || !gamma.is_finite() {
        return Err("[CHECK] tone map key/balance/gamma must be finite".into());
    }
    let (avg_log, _, _) = log_luminance_stats(img);
    let geometric_mean = avg_log.exp();
    let scale = if geometric_mean != 0.0 {
        key.max(0.0) / geometric_mean
    } else {
        0.0
    };
    let blend = balance.max(0.0);
    let inv_gamma = if gamma.max(0.0) != 0.0 {
        1.0 / gamma.max(0.0)
    } else {
        0.0
    };
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            let scaled = px[ch] * scale;
            let mut mapped = safe_divide(scaled, blend + scaled);
            if inv_gamma != 0.0 {
                mapped = mapped.max(0.0).powf(inv_gamma);
            }
            px[ch] = mapped;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// R/D Photoreceptor tone mapping (K-CMP4.1, pin-exact CPU path):
/// global adaptation from the mean color, local/global trilinear
/// blend, auto contrast from the log-luminance range when unset.
pub(crate) fn tone_map_photoreceptor(
    img: &FloatImage,
    intensity: f32,
    contrast_in: f32,
    light_adaptation: f32,
    chromatic_adaptation: f32,
) -> Result<FloatImage, String> {
    for (name, v) in [
        ("intensity", intensity),
        ("contrast", contrast_in),
        ("light adaptation", light_adaptation),
        ("chromatic adaptation", chromatic_adaptation),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] tone map {name} must be finite"));
        }
    }
    let n = (img.width as usize * img.height as usize).max(1) as f32;
    let mut mean = [0.0f32; 3];
    for px in img.data.chunks_exact(4) {
        for ch in 0..3 {
            mean[ch] += px[ch];
        }
    }
    for ch in 0..3 {
        mean[ch] /= n;
    }
    let mean_luma = luma709(mean[0], mean[1], mean[2]);
    let chroma = chromatic_adaptation.clamp(0.0, 1.0);
    let global = [
        mean_luma * (1.0 - chroma) + mean[0] * chroma,
        mean_luma * (1.0 - chroma) + mean[1] * chroma,
        mean_luma * (1.0 - chroma) + mean[2] * chroma,
    ];
    let contrast = if contrast_in.max(0.0) != 0.0 {
        contrast_in.max(0.0)
    } else {
        let (avg_log, log_max, log_min) = log_luminance_stats(img);
        if log_max == log_min {
            1.0
        } else {
            let key = (log_max - avg_log) / (log_max - log_min);
            0.3 + 0.7 * key.powf(1.4)
        }
    };
    let intensity_factor = (-intensity).exp();
    let light = light_adaptation.clamp(0.0, 1.0);
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let luma = luma709(px[0], px[1], px[2]);
        for ch in 0..3 {
            let local = luma * (1.0 - chroma) + px[ch] * chroma;
            let adaptation = global[ch] * (1.0 - light) + local * light;
            let semi = (intensity_factor * adaptation).max(0.0).powf(contrast);
            px[ch] = safe_divide(px[ch], px[ch] + semi);
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Levels statistics (K-CMP4.1): (mean, std dev, min, max) of the
/// selected scalar channel over all pixels (Blender Levels node).
pub(crate) fn levels_stats(img: &FloatImage, channel: LevelsChannel) -> (f32, f32, f32, f32) {
    let mut values: Vec<f32> = Vec::with_capacity(img.width as usize * img.height as usize);
    for px in img.data.chunks_exact(4) {
        let v = match channel {
            LevelsChannel::Combined | LevelsChannel::LuminanceBt709 => luma709(px[0], px[1], px[2]),
            LevelsChannel::Red => px[0],
            LevelsChannel::Green => px[1],
            LevelsChannel::Blue => px[2],
        };
        values.push(v);
    }
    if values.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32;
    let min = values.iter().copied().fold(f32::INFINITY, f32::min);
    let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    (mean, var.sqrt(), min, max)
}

/// RGB -> HSV (hue in turns 0..1), Blender `rgb_to_hsv_v` semantics.
pub(crate) fn rgb_to_hsv(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let mut h = 0.0f32;
    if chroma > 0.0 {
        if max == r {
            h = (((g - b) / chroma) % 6.0) / 6.0;
        } else if max == g {
            h = ((b - r) / chroma + 2.0) / 6.0;
        } else {
            h = ((r - g) / chroma + 4.0) / 6.0;
        }
        h = h.rem_euclid(1.0);
    }
    let s = if max > 0.0 { chroma / max } else { 0.0 };
    [h, s, max]
}

/// HSV (hue in turns) -> RGB, Blender `hsv_to_rgb_v` semantics.
pub(crate) fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let (h, s, v) = (hsv[0].rem_euclid(1.0), hsv[1], hsv[2]);
    let h6 = h * 6.0;
    let sector = h6.floor() as i32;
    let f = h6 - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match sector.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn sorted_curve_points(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut sorted: Vec<[f32; 2]> = points.to_vec();
    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    sorted
}

/// Catmull-Rom evaluation through sorted [x, y] points with clamped
/// ends (documented deviation from Blender's Bezier curve handles:
/// no handles in this representation). Single point = constant.
pub(crate) fn eval_curve(points: &[[f32; 2]], x: f32) -> Result<f32, String> {
    if points.is_empty() {
        return Err("[CHECK] curve needs at least one point".into());
    }
    for p in points {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Err("[CHECK] curve points must be finite".into());
        }
    }
    if !x.is_finite() {
        return Err("[CHECK] curve input must be finite".into());
    }
    let pts = sorted_curve_points(points);
    if pts.len() == 1 || x <= pts[0][0] {
        return Ok(pts[0][1]);
    }
    if x >= pts.last().unwrap()[0] {
        return Ok(pts.last().unwrap()[1]);
    }
    let seg = pts.windows(2).position(|w| x >= w[0][0] && x <= w[1][0]).unwrap();
    let p1 = pts[seg];
    let p2 = pts[seg + 1];
    let p0 = if seg > 0 { pts[seg - 1] } else { p1 };
    let p3 = if seg + 2 < pts.len() { pts[seg + 2] } else { p2 };
    let span = p2[0] - p1[0];
    if span <= 0.0 {
        return Ok(p2[1]);
    }
    let t = (x - p1[0]) / span;
    let t2 = t * t;
    let t3 = t2 * t;
    Ok(0.5
        * ((2.0 * p1[1])
            + (-p0[1] + p2[1]) * t
            + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * t2
            + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * t3))
}

/// Wrapped (periodic in x with period 1) curve evaluation for hue
/// curves: the segment between the last point and the first point
/// shifted by +1 is also interpolated.
pub(crate) fn eval_curve_wrapped(points: &[[f32; 2]], x: f32) -> Result<f32, String> {
    if points.is_empty() {
        return Err("[CHECK] curve needs at least one point".into());
    }
    let xw = x.rem_euclid(1.0);
    let mut pts = sorted_curve_points(points);
    // Extend with wrapped copies so Catmull-Rom end segments work.
    if pts.len() >= 2 {
        let first = pts[0];
        let last = *pts.last().unwrap();
        let mut extended = vec![[last[0] - 1.0, last[1]]];
        extended.extend_from_slice(&pts);
        extended.push([first[0] + 1.0, first[1]]);
        pts = extended;
    }
    eval_curve(&pts, xw)
}

fn curve_or_identity(points: &[[f32; 2]], x: f32) -> Result<f32, String> {
    if points.is_empty() {
        Ok(x)
    } else {
        eval_curve(points, x)
    }
}

fn curve_or_half(points: &[[f32; 2]], x: f32) -> Result<f32, String> {
    if points.is_empty() {
        Ok(0.5)
    } else {
        eval_curve_wrapped(points, x)
    }
}

/// Blender HueCorrect (pin-exact adjustments): identity curves are the
/// constant 0.5 (empty fields mean identity here).
pub(crate) fn hue_correct_image(
    img: &FloatImage,
    hue_curve: &[[f32; 2]],
    saturation_curve: &[[f32; 2]],
    value_curve: &[[f32; 2]],
    factor: f32,
) -> Result<FloatImage, String> {
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let mut hsv = rgb_to_hsv(px[0], px[1], px[2]);
        let parameter = hsv[0];
        hsv[0] = (hsv[0] + curve_or_half(hue_curve, parameter)? - 0.5).rem_euclid(1.0);
        hsv[1] = (hsv[1] * curve_or_half(saturation_curve, parameter)? * 2.0).clamp(0.0, 1.0);
        hsv[2] *= curve_or_half(value_curve, parameter)? * 2.0;
        let rgb = hsv_to_rgb(hsv);
        for ch in 0..3 {
            let corrected = rgb[ch].max(0.0);
            px[ch] = px[ch] * (1.0 - factor) + corrected * factor;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// HSV adjust: hue shift (turns, wrapped), saturation/value scales
/// (clamped 0..=1 after scaling), mixed by `factor`.
pub(crate) fn hsv_adjust_image(
    img: &FloatImage,
    hue_shift: f32,
    saturation_scale: f32,
    value_scale: f32,
    factor: f32,
) -> Result<FloatImage, String> {
    for v in [hue_shift, saturation_scale, value_scale, factor] {
        if !v.is_finite() {
            return Err("[CHECK] hsv parameters must be finite".into());
        }
    }
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let mut hsv = rgb_to_hsv(px[0], px[1], px[2]);
        hsv[0] = (hsv[0] + hue_shift).rem_euclid(1.0);
        hsv[1] = (hsv[1] * saturation_scale).clamp(0.0, 1.0);
        hsv[2] *= value_scale;
        let rgb = hsv_to_rgb(hsv);
        for ch in 0..3 {
            px[ch] = px[ch] * (1.0 - factor) + rgb[ch] * factor;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// RGB Curves (K-CMP4.2): black/white level remap first, then the
/// per-channel curve, then the master curve (empty curve = identity).
#[allow(clippy::too_many_arguments)]
pub(crate) fn rgb_curves_image(
    img: &FloatImage,
    master: &[[f32; 2]],
    red: &[[f32; 2]],
    green: &[[f32; 2]],
    blue: &[[f32; 2]],
    black_level: f32,
    white_level: f32,
) -> Result<FloatImage, String> {
    if !black_level.is_finite() || !white_level.is_finite() || white_level <= black_level {
        return Err(format!(
            "[CHECK] rgb curves white level must exceed black level ({}..={})",
            black_level, white_level
        ));
    }
    let curves = [red, green, blue];
    let span = white_level - black_level;
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        for ch in 0..3 {
            let t = ((px[ch] - black_level) / span).clamp(0.0, 1.0);
            let channelled = curve_or_identity(curves[ch], t)?;
            px[ch] = curve_or_identity(master, channelled)?;
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// AlphaOver modes (K-CMP4.3; premultiplied arithmetic, see
/// `alpha_over_image` docs for the disjoint/conjoint v1 semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaOverMode {
    #[default]
    Premultiplied,
    Disjoint,
    Conjoint,
}

/// Combine/Separate color modes (K-CMP4.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    #[default]
    Rgba,
    Hsva,
    Hsla,
    Ycca,
    Yuva,
}

impl CombineMode {
    /// The four component socket names for this mode.
    pub fn socket_names(&self) -> [&'static str; 4] {
        match self {
            Self::Rgba => ["r", "g", "b", "a"],
            Self::Hsva => ["h", "s", "v", "a"],
            Self::Hsla => ["h", "s", "l", "a"],
            Self::Ycca => ["y", "cb", "cr", "a"],
            Self::Yuva => ["y", "u", "v", "a"],
        }
    }
}

/// Alpha conversion (K-CMP4.3): `premultiply=true` converts straight
/// to premultiplied (rgb *= a); false converts back (rgb /= a, with
/// zero alpha mapping to black). Alpha channel is preserved.
pub(crate) fn alpha_convert_image(img: &FloatImage, premultiply: bool) -> FloatImage {
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        if premultiply {
            for ch in 0..3 {
                px[ch] *= px[3];
            }
        } else {
            for ch in 0..3 {
                px[ch] = if px[3] > 0.0 { px[ch] / px[3] } else { 0.0 };
            }
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Alpha-over compositing (K-CMP4.3). `factor` scales foreground
/// coverage (premultiplied rgb and alpha alike). Premultiplied mode
/// is the standard Porter-Duff over; Disjoint assumes non-overlapping
/// coverage (rgb sums, alpha sums clamped); Conjoint assumes full
/// overlap intent (rgb occludes like premultiplied, alpha = max).
pub(crate) fn alpha_over_image(
    bg: &FloatImage,
    fg: &FloatImage,
    mode: AlphaOverMode,
    factor: f32,
) -> Result<FloatImage, String> {
    if bg.width != fg.width || bg.height != fg.height {
        return Err(format!(
            "[CHECK] alpha over dimensions differ ({}x{} vs {}x{})",
            bg.width, bg.height, fg.width, fg.height
        ));
    }
    if !factor.is_finite() {
        return Err("[CHECK] alpha over factor must be finite".into());
    }
    let mut out = vec![0.0f32; bg.data.len()];
    for i in (0..bg.data.len()).step_by(4) {
        let fa = fg.data[i + 3] * factor;
        match mode {
            AlphaOverMode::Premultiplied | AlphaOverMode::Conjoint => {
                for ch in 0..3 {
                    out[i + ch] = fg.data[i + ch] * factor + bg.data[i + ch] * (1.0 - fa);
                }
                out[i + 3] = if mode == AlphaOverMode::Premultiplied {
                    fa + bg.data[i + 3] * (1.0 - fa)
                } else {
                    fa.max(bg.data[i + 3])
                };
            }
            AlphaOverMode::Disjoint => {
                for ch in 0..3 {
                    out[i + ch] = fg.data[i + ch] * factor + bg.data[i + ch];
                }
                out[i + 3] = (fa + bg.data[i + 3]).min(1.0);
            }
        }
    }
    Ok(FloatImage {
        width: bg.width,
        height: bg.height,
        data: out,
    })
}

/// Replaces the alpha channel with the alpha image's red channel.
pub(crate) fn set_alpha_image(
    img: &FloatImage,
    alpha: &FloatImage,
) -> Result<FloatImage, String> {
    if alpha.width != img.width || alpha.height != img.height {
        return Err(format!(
            "[CHECK] set-alpha dimensions {}x{} differ from image {}x{}",
            alpha.width, alpha.height, img.width, img.height
        ));
    }
    let mut out = img.data.clone();
    for i in (0..out.len()).step_by(4) {
        out[i + 3] = alpha.data[i];
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Per-channel inversion of all four channels (K-CMP4.3).
pub(crate) fn invert_image(img: &FloatImage) -> FloatImage {
    FloatImage {
        width: img.width,
        height: img.height,
        data: img.data.iter().map(|v| 1.0 - v).collect(),
    }
}

/// Luminance grayscale (Rec709 weights; alpha preserved).
pub(crate) fn rgb_to_bw_image(img: &FloatImage) -> FloatImage {
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let l = luma709(px[0], px[1], px[2]);
        px[0] = l;
        px[1] = l;
        px[2] = l;
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let hsv = rgb_to_hsv(r, g, b);
    let v = hsv[2];
    let min = v * (1.0 - hsv[1]);
    let l = (v + min) * 0.5;
    let s = if v == min || v == 0.0 {
        0.0
    } else {
        (v - min) / (1.0 - (2.0 * l - 1.0).abs())
    };
    [hsv[0], s, l]
}

fn hsl_to_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let (h, s, l) = (hsl[0].rem_euclid(1.0), hsl[1], hsl[2]);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match ((h * 6.0).floor() as i32).rem_euclid(6) {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

fn rgb_to_ycbcr(r: f32, g: f32, b: f32, kr: f32, kg: f32, kb: f32, offset: bool) -> [f32; 3] {
    let y = kr * r + kg * g + kb * b;
    let mut cb = (b - y) * 0.5 / (1.0 - kb);
    let mut cr = (r - y) * 0.5 / (1.0 - kr);
    if offset {
        cb += 0.5;
        cr += 0.5;
    }
    [y, cb, cr]
}

fn ycbcr_to_rgb(ycc: [f32; 3], kr: f32, kg: f32, kb: f32, offset: bool) -> [f32; 3] {
    let (y, mut cb, mut cr) = (ycc[0], ycc[1], ycc[2]);
    if offset {
        cb -= 0.5;
        cr -= 0.5;
    }
    let r = y + cr * 2.0 * (1.0 - kr);
    let b = y + cb * 2.0 * (1.0 - kb);
    let g = (y - kr * r - kb * b) / kg;
    [r, g, b]
}

/// Combines four scalar components into an RGBA color per `mode`.
/// YCCA uses BT709 full-range with 0.5-centered chroma; YUVA uses
/// BT601 with centered (signed) chroma. Documented v1 ranges.
pub(crate) fn combine_color_value(mode: CombineMode, v: [f32; 4]) -> Result<[f32; 4], String> {
    if v.iter().any(|x| !x.is_finite()) {
        return Err("[CHECK] combine color components must be finite".into());
    }
    let rgb = match mode {
        CombineMode::Rgba => [v[0], v[1], v[2]],
        CombineMode::Hsva => hsv_to_rgb([v[0], v[1], v[2]]),
        CombineMode::Hsla => hsl_to_rgb([v[0], v[1], v[2]]),
        CombineMode::Ycca => ycbcr_to_rgb(v[0..3].try_into().unwrap(), 0.2126, 0.7152, 0.0722, true),
        CombineMode::Yuva => ycbcr_to_rgb(v[0..3].try_into().unwrap(), 0.299, 0.587, 0.114, false),
    };
    Ok([rgb[0], rgb[1], rgb[2], v[3]])
}

/// Separates an RGBA color into the four components of `mode`
/// (inverse of `combine_color_value`).
pub(crate) fn separate_color_value(mode: CombineMode, rgba: [f32; 4]) -> Result<[f32; 4], String> {
    if rgba.iter().any(|x| !x.is_finite()) {
        return Err("[CHECK] separate color input must be finite".into());
    }
    let comps = match mode {
        CombineMode::Rgba => [rgba[0], rgba[1], rgba[2]],
        CombineMode::Hsva => rgb_to_hsv(rgba[0], rgba[1], rgba[2]),
        CombineMode::Hsla => rgb_to_hsl(rgba[0], rgba[1], rgba[2]),
        CombineMode::Ycca => rgb_to_ycbcr(rgba[0], rgba[1], rgba[2], 0.2126, 0.7152, 0.0722, true),
        CombineMode::Yuva => rgb_to_ycbcr(rgba[0], rgba[1], rgba[2], 0.299, 0.587, 0.114, false),
    };
    Ok([comps[0], comps[1], comps[2], rgba[3]])
}

/// Signed distance to the R=0.5 edge of a mask image (positive
/// inside), via the shared jump-flood core on R-swapped alpha.
pub(crate) fn signed_mask_distance(img: &FloatImage) -> Vec<f32> {
    let mut swapped = img.clone();
    for i in (0..swapped.data.len()).step_by(4) {
        swapped.data[i + 3] = img.data[i];
    }
    signed_alpha_distance(&swapped)
}

/// Mask-to-SDF image (K-CMP5.1): R = signed distance in pixels
/// (positive inside), G/B = 0, A = 1.
pub(crate) fn mask_to_sdf_image(img: &FloatImage) -> FloatImage {
    let signed = signed_mask_distance(img);
    let mut data = vec![0.0f32; img.data.len()];
    for (i, s) in signed.iter().enumerate() {
        data[i * 4] = *s;
        data[i * 4 + 3] = 1.0;
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data,
    }
}

/// Channel selector for `ChannelKey` (K-CMP5.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyChannel {
    #[default]
    Red,
    Green,
    Blue,
    Alpha,
}

fn smoothstep01(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rgb_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    (((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)) / 3.0).sqrt()
}

fn check_key_params(name: &str, vals: &[f32]) -> Result<(), String> {
    if vals.iter().any(|v| !v.is_finite()) {
        return Err(format!("[CHECK] {name} parameters must be finite"));
    }
    Ok(())
}

fn check_lo_hi(name: &str, lo: f32, hi: f32) -> Result<(), String> {
    check_key_params(name, &[lo, hi])?;
    if hi <= lo {
        return Err(format!("[CHECK] {name} high must exceed low ({lo}..={hi})"));
    }
    Ok(())
}

/// Suppresses spill of the key's dominant channel: the dominant
/// channel is pulled down toward the max of the other two by
/// `strength` of the excess above `balance`.
fn despill_pixel(rgb: [f32; 3], key: [f32; 3], balance: f32, strength: f32) -> [f32; 3] {
    let dom = if key[1] >= key[0] && key[1] >= key[2] {
        1
    } else if key[2] >= key[0] {
        2
    } else {
        0
    };
    let others = [0, 1, 2].iter().copied().filter(|c| *c != dom).collect::<Vec<_>>();
    let limit = rgb[others[0]].max(rgb[others[1]]) + balance;
    let excess = (rgb[dom] - limit).max(0.0);
    let mut out = rgb;
    out[dom] -= excess * strength;
    out
}

/// Advanced keying (K-CMP5.2 documented subset of Blender's Keying
/// node): RMS color distance to the key color drives the matte via
/// clip black/white smoothstep; optional pre-blur of the sampled
/// color, despill, alpha dilate/erode + feather (box), garbage/core
/// matte combination. Output is premultiplied foreground + matte alpha.
#[allow(clippy::too_many_arguments)]
pub(crate) fn keying_image(
    img: &FloatImage,
    key_color: [f32; 3],
    clip_black: f32,
    clip_white: f32,
    despill_strength: f32,
    dilate: i32,
    feather_radius: u32,
    preblur_radius: u32,
    garbage: Option<&FloatImage>,
    core: Option<&FloatImage>,
) -> Result<FloatImage, String> {
    check_key_params("keying", &[clip_black, clip_white, despill_strength])?;
    check_key_params("keying key color", &key_color)?;
    if clip_white <= clip_black {
        return Err("[CHECK] keying clip_white must exceed clip_black".into());
    }
    for (name, m) in [("garbage", garbage), ("core matte", core)] {
        if let Some(m) = m {
            if m.width != img.width || m.height != img.height {
                return Err(format!(
                    "[CHECK] keying {name} dimensions {}x{} differ from image {}x{}",
                    m.width, m.height, img.width, img.height
                ));
            }
        }
    }
    let sampled = if preblur_radius > 0 {
        let len = (2 * preblur_radius + 1) as usize;
        let kernel = vec![1.0 / len as f32; len];
        convolve_separable(img, &kernel, &kernel)?
    } else {
        img.clone()
    };
    let strength = despill_strength.clamp(0.0, 1.0);
    let mut alphas: Vec<f32> = Vec::with_capacity((img.width as usize) * (img.height as usize));
    for px in sampled.data.chunks_exact(4) {
        let d = rgb_dist([px[0], px[1], px[2]], key_color);
        let mut a = smoothstep01(clip_black, clip_white, d);
        alphas.push(a);
        let _ = &mut a;
    }
    // Alpha-space dilate/erode + feather through the disc/box helpers.
    let alpha_image = |alphas: &[f32]| -> FloatImage {
        let mut data = vec![0.0f32; alphas.len() * 4];
        for (i, a) in alphas.iter().enumerate() {
            data[i * 4] = *a;
            data[i * 4 + 1] = *a;
            data[i * 4 + 2] = *a;
            data[i * 4 + 3] = 1.0;
        }
        FloatImage {
            width: img.width,
            height: img.height,
            data,
        }
    };
    if dilate != 0 {
        let tmp = alpha_image(&alphas);
        let adjusted = dilate_erode_disc(&tmp, dilate < 0, dilate.unsigned_abs() as f32)?;
        alphas = adjusted.data.chunks_exact(4).map(|px| px[0]).collect();
    }
    if feather_radius > 0 {
        let len = (2 * feather_radius + 1) as usize;
        let kernel = vec![1.0 / len as f32; len];
        let tmp = alpha_image(&alphas);
        let blurred = convolve_separable(&tmp, &kernel, &kernel)?;
        alphas = blurred.data.chunks_exact(4).map(|px| px[0]).collect();
    }
    let mut out = vec![0.0f32; img.data.len()];
    for (i, px) in img.data.chunks_exact(4).enumerate() {
        let mut a = alphas[i];
        if let Some(g) = garbage {
            a *= 1.0 - g.data[i * 4];
        }
        if let Some(c) = core {
            a = a.max(c.data[i * 4]);
        }
        let despilled = despill_pixel([px[0], px[1], px[2]], key_color, 0.0, strength);
        out[i * 4] = despilled[0] * a;
        out[i * 4 + 1] = despilled[1] * a;
        out[i * 4 + 2] = despilled[2] * a;
        out[i * 4 + 3] = a;
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Keying Screen matte (K-CMP5.2): grayscale gradient by color
/// distance to the sampled key color (0 at key, 1 far), alpha 1.
pub(crate) fn keying_screen_image(
    img: &FloatImage,
    key_color: [f32; 3],
) -> Result<FloatImage, String> {
    check_key_params("keying screen key color", &key_color)?;
    let mut out = vec![0.0f32; img.data.len()];
    for (i, px) in img.data.chunks_exact(4).enumerate() {
        let d = rgb_dist([px[0], px[1], px[2]], key_color);
        let v = smoothstep01(0.0, 0.5, d);
        out[i * 4] = v;
        out[i * 4 + 1] = v;
        out[i * 4 + 2] = v;
        out[i * 4 + 3] = 1.0;
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

fn keyed_image(
    img: &FloatImage,
    alpha_of: &dyn Fn([f32; 4]) -> f32,
) -> FloatImage {
    let mut out = vec![0.0f32; img.data.len()];
    for (i, px) in img.data.chunks_exact(4).enumerate() {
        let a = alpha_of([px[0], px[1], px[2], px[3]]);
        out[i * 4] = px[0] * a;
        out[i * 4 + 1] = px[1] * a;
        out[i * 4 + 2] = px[2] * a;
        out[i * 4 + 3] = a;
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Legacy chroma key (K-CMP5.2): alpha from distance to the key color
/// around `threshold` with `smoothness` softness; premultiplied out.
pub(crate) fn chroma_key_image(
    img: &FloatImage,
    key_color: [f32; 3],
    threshold: f32,
    smoothness: f32,
) -> Result<FloatImage, String> {
    check_key_params("chroma key", &[threshold, smoothness])?;
    check_key_params("chroma key color", &key_color)?;
    if smoothness < 0.0 {
        return Err("[CHECK] chroma key smoothness must be >= 0".into());
    }
    Ok(keyed_image(img, &|px| {
        let d = rgb_dist([px[0], px[1], px[2]], key_color);
        smoothstep01(threshold - smoothness, threshold + smoothness, d)
    }))
}

/// Exact-color key (K-CMP5.2): matching pixels become transparent.
pub(crate) fn color_key_image(
    img: &FloatImage,
    key_color: [f32; 3],
    threshold: f32,
) -> Result<FloatImage, String> {
    check_key_params("color key", &[threshold])?;
    check_key_params("color key color", &key_color)?;
    if threshold <= 0.0 {
        return Err("[CHECK] color key threshold must be > 0".into());
    }
    Ok(keyed_image(img, &|px| {
        let d = rgb_dist([px[0], px[1], px[2]], key_color);
        1.0 - smoothstep01(0.0, threshold, d)
    }))
}

/// Distance key (K-CMP5.2): alpha by RMS distance range smoothstep.
pub(crate) fn distance_key_image(
    img: &FloatImage,
    key_color: [f32; 3],
    low: f32,
    high: f32,
) -> Result<FloatImage, String> {
    check_lo_hi("distance key", low, high)?;
    check_key_params("distance key color", &key_color)?;
    Ok(keyed_image(img, &|px| {
        smoothstep01(low, high, rgb_dist([px[0], px[1], px[2]], key_color))
    }))
}

/// Channel key (K-CMP5.2): alpha from one channel's smoothstep range.
pub(crate) fn channel_key_image(
    img: &FloatImage,
    channel: KeyChannel,
    low: f32,
    high: f32,
) -> Result<FloatImage, String> {
    check_lo_hi("channel key", low, high)?;
    let idx = match channel {
        KeyChannel::Red => 0,
        KeyChannel::Green => 1,
        KeyChannel::Blue => 2,
        KeyChannel::Alpha => 3,
    };
    Ok(keyed_image(img, &|px| smoothstep01(low, high, px[idx])))
}

/// Difference key (K-CMP5.2): alpha from mean absolute channel
/// difference between two images.
pub(crate) fn difference_key_image(
    a: &FloatImage,
    b: &FloatImage,
    low: f32,
    high: f32,
) -> Result<FloatImage, String> {
    check_lo_hi("difference key", low, high)?;
    if a.width != b.width || a.height != b.height {
        return Err(format!(
            "[CHECK] difference key dimensions differ ({}x{} vs {}x{})",
            a.width, a.height, b.width, b.height
        ));
    }
    let mut out = vec![0.0f32; a.data.len()];
    for i in (0..a.data.len()).step_by(4) {
        let diff = ((a.data[i] - b.data[i]).abs()
            + (a.data[i + 1] - b.data[i + 1]).abs()
            + (a.data[i + 2] - b.data[i + 2]).abs())
            / 3.0;
        let alpha = smoothstep01(low, high, diff);
        for ch in 0..3 {
            out[i + ch] = a.data[i + ch] * alpha;
        }
        out[i + 3] = alpha;
    }
    Ok(FloatImage {
        width: a.width,
        height: a.height,
        data: out,
    })
}

/// Luminance key (K-CMP5.2): alpha from Rec709 luma range smoothstep.
pub(crate) fn luminance_key_image(
    img: &FloatImage,
    low: f32,
    high: f32,
) -> Result<FloatImage, String> {
    check_lo_hi("luminance key", low, high)?;
    Ok(keyed_image(img, &|px| {
        smoothstep01(low, high, luma709(px[0], px[1], px[2]))
    }))
}

/// Spill suppression (K-CMP5.2): dominant key channel excess over the
/// other channels (plus `balance`) is reduced by `strength`.
pub(crate) fn color_spill_image(
    img: &FloatImage,
    key_color: [f32; 3],
    balance: f32,
    strength: f32,
) -> Result<FloatImage, String> {
    check_key_params("color spill", &[balance, strength])?;
    check_key_params("color spill key color", &key_color)?;
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let corrected = despill_pixel([px[0], px[1], px[2]], key_color, balance, strength);
        px[0] = corrected[0];
        px[1] = corrected[1];
        px[2] = corrected[2];
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

/// MurmurHash3 x64 128-bit (seeded), the Cryptomatte name hash
/// (K-CMP5.3). Empty input hashes to (0, 0).
pub(crate) fn murmur3_x64_128(data: &[u8], seed: u32) -> (u64, u64) {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let mut h1 = seed as u64;
    let mut h2 = seed as u64;
    let nblocks = data.len() / 16;
    for i in 0..nblocks {
        let mut k1 = u64::from_le_bytes(data[i * 16..i * 16 + 8].try_into().unwrap());
        let mut k2 = u64::from_le_bytes(data[i * 16 + 8..i * 16 + 16].try_into().unwrap());
        k1 = k1.wrapping_mul(C1);
        k1 = k1.rotate_left(31);
        k1 = k1.wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1.rotate_left(27);
        h1 = h1.wrapping_add(h2);
        h1 = h1.wrapping_mul(5).wrapping_add(0x52dc_e729);
        k2 = k2.wrapping_mul(C2);
        k2 = k2.rotate_left(33);
        k2 = k2.wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2.rotate_left(31);
        h2 = h2.wrapping_add(h1);
        h2 = h2.wrapping_mul(5).wrapping_add(0x3849_5ab5);
    }
    let tail = &data[nblocks * 16..];
    let rem = tail.len();
    if rem >= 9 {
        let mut k2: u64 = 0;
        for i in 8..rem {
            k2 ^= (tail[i] as u64) << (8 * (i - 8));
        }
        k2 = k2.wrapping_mul(C2);
        k2 = k2.rotate_left(33);
        k2 = k2.wrapping_mul(C1);
        h2 ^= k2;
    }
    if rem >= 1 {
        let n1 = rem.min(8);
        let mut k1: u64 = 0;
        for i in 0..n1 {
            k1 ^= (tail[i] as u64) << (8 * i);
        }
        k1 = k1.wrapping_mul(C1);
        k1 = k1.rotate_left(31);
        k1 = k1.wrapping_mul(C2);
        h1 ^= k1;
    }
    let len = data.len() as u64;
    h1 ^= len;
    h2 ^= len;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    (h1, h2)
}

/// Cryptomatte name -> float id (K-CMP5.3): low 32 bits of the
/// MurmurHash3 x64 hash bit-cast to f32, with the all-ones-exponent
/// range folded away from Inf/NaN. Documented deviation: Psyop's
/// exact `hash_to_float` repacking may differ on exponent-edge
/// hashes, so EXRs rendered by other engines can mismatch rarely;
/// encode/decode is self-consistent within this implementation.
pub(crate) fn cryptomatte_name_to_float(name: &str) -> f32 {
    let (h1, _) = murmur3_x64_128(name.as_bytes(), 0);
    let mut bits = h1 as u32;
    if bits & 0x7f80_0000 == 0x7f80_0000 {
        bits ^= 0x007f_ffff;
    }
    f32::from_bits(bits)
}

/// Cryptomatte picking (K-CMP5.3): grayscale matte where any of the
/// R/G/B rank channels matches a selected id within `tolerance`
/// (0 = exact). Empty selection yields an all-black matte.
pub(crate) fn cryptomatte_matte(
    img: &FloatImage,
    ids: &[f32],
    tolerance: f32,
) -> Result<FloatImage, String> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err("[CHECK] cryptomatte tolerance must be finite and >= 0".into());
    }
    if ids.iter().any(|v| !v.is_finite()) {
        return Err("[CHECK] cryptomatte ids must be finite".into());
    }
    let mut out = vec![0.0f32; img.data.len()];
    for i in (0..img.data.len()).step_by(4) {
        let hit = (0..3).any(|ch| ids.iter().any(|id| (img.data[i + ch] - id).abs() <= tolerance));
        let v = if hit { 1.0 } else { 0.0 };
        out[i] = v;
        out[i + 1] = v;
        out[i + 2] = v;
        out[i + 3] = 1.0;
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Object-index mask (K-CMP5.3): white where the R channel rounds to
/// `index`, black elsewhere (alpha 1).
pub(crate) fn id_mask_image(img: &FloatImage, index: u32) -> FloatImage {
    let mut out = vec![0.0f32; img.data.len()];
    for i in (0..img.data.len()).step_by(4) {
        let v = if img.data[i].round() == index as f32 {
            1.0
        } else {
            0.0
        };
        out[i] = v;
        out[i + 1] = v;
        out[i + 2] = v;
        out[i + 3] = 1.0;
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Bilinear sample returning transparent black outside the image
/// (2D transform semantics; contrast with edge-clamped sampling).
pub(crate) fn sample_bilinear_zero(img: &FloatImage, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (img.width as f32, img.height as f32);
    // Epsilon tolerance so exact-edge rotations (sin(pi) ~ -8.7e-8)
    // still sample the border instead of falling outside.
    let eps = 1e-4;
    if x < -eps || y < -eps || x > w - 1.0 + eps || y > h - 1.0 + eps {
        return [0.0; 4];
    }
    bilinear_sample(img, x, y)
}

/// Similarity transform about the image center (K-CMP6.1): destination
/// pixel maps to `center + R^-1 S^-1 (dst - center - t)` with bilinear
/// sampling and transparent black outside.
pub(crate) fn transform_image(
    img: &FloatImage,
    translate_x: f32,
    translate_y: f32,
    angle_deg: f32,
    scale_x: f32,
    scale_y: f32,
) -> Result<FloatImage, String> {
    for (name, v) in [
        ("translate_x", translate_x),
        ("translate_y", translate_y),
        ("angle", angle_deg),
        ("scale_x", scale_x),
        ("scale_y", scale_y),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] transform {name} must be finite"));
        }
    }
    if scale_x == 0.0 || scale_y == 0.0 {
        return Err("[CHECK] transform scales must be non-zero".into());
    }
    let (iw, ih) = (img.width as i32, img.height as i32);
    let (cx, cy) = ((img.width as f32 - 1.0) * 0.5, (img.height as f32 - 1.0) * 0.5);
    let a = angle_deg.to_radians();
    let (cos_a, sin_a) = (a.cos(), a.sin());
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..ih {
        for x in 0..iw {
            // Inverse map: undo translation, then rotation, then scale.
            let dx = x as f32 - cx - translate_x;
            let dy = y as f32 - cy - translate_y;
            let rx = dx * cos_a + dy * sin_a;
            let ry = -dx * sin_a + dy * cos_a;
            let sx = cx + rx / scale_x;
            let sy = cy + ry / scale_y;
            let v = sample_bilinear_zero(img, sx, sy);
            let i = ((y * iw + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&v);
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Flip axis selector (K-CMP6.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipAxis {
    #[default]
    X,
    Y,
    Both,
}

/// Mirror flip (K-CMP6.1).
pub(crate) fn flip_image(img: &FloatImage, axis: FlipAxis) -> FloatImage {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..h {
        for x in 0..w {
            let sx = match axis {
                FlipAxis::X | FlipAxis::Both => w - 1 - x,
                FlipAxis::Y => x,
            };
            let sy = match axis {
                FlipAxis::Y | FlipAxis::Both => h - 1 - y,
                FlipAxis::X => y,
            };
            let si = (sy * w + sx) * 4;
            let di = (y * w + x) * 4;
            out[di..di + 4].copy_from_slice(&img.data[si..si + 4]);
        }
    }
    FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

/// Rectangular crop to (x, y, width, height) with transparent black
/// outside the source (K-CMP6.1); offsets may be negative.
pub(crate) fn crop_image(img: &FloatImage, x: i32, y: i32, width: u32, height: u32) -> FloatImage {
    let mut out = vec![0.0f32; (width as usize) * (height as usize) * 4];
    for oy in 0..height as i32 {
        for ox in 0..width as i32 {
            let (sx, sy) = (x + ox, y + oy);
            if sx < 0 || sy < 0 || sx as u32 >= img.width || sy as u32 >= img.height {
                continue;
            }
            let si = ((sy as usize) * (img.width as usize) + sx as usize) * 4;
            let di = ((oy as usize) * (width as usize) + ox as usize) * 4;
            out[di..di + 4].copy_from_slice(&img.data[si..si + 4]);
        }
    }
    FloatImage {
        width,
        height,
        data: out,
    }
}

fn solve_square(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| {
            a[i][col].abs().partial_cmp(&a[j][col].abs()).unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv_pivot = 1.0 / a[col][col];
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = a[row][col] * inv_pivot;
            if factor == 0.0 {
                continue;
            }
            for c in col..n {
                a[row][c] -= factor * a[col][c];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = vec![0.0f64; n];
    for i in 0..n {
        x[i] = b[i] / a[i][i];
    }
    Some(x)
}

/// Homography warp (K-CMP6.2 CornerPin): destination corners map back
/// to source corners (TL, TR, BR, BL order); bilinear sampling,
/// transparent black outside. Degenerate corner sets are `[CHECK]`.
pub(crate) fn homography_warp(
    img: &FloatImage,
    src_corners: [[f32; 2]; 4],
    dst_corners: [[f32; 2]; 4],
) -> Result<FloatImage, String> {
    homography_warp_to(img, src_corners, dst_corners, img.width, img.height)
}

/// Homography warp with explicit output dimensions (K-CMP6.3 plane
/// tracks rectify into a differently-sized canvas).
pub(crate) fn homography_warp_to(
    img: &FloatImage,
    src_corners: [[f32; 2]; 4],
    dst_corners: [[f32; 2]; 4],
    out_width: u32,
    out_height: u32,
) -> Result<FloatImage, String> {
    if out_width == 0 || out_height == 0 {
        return Err("[CHECK] homography output dimensions must be non-zero".into());
    }
    // Solve dst -> src homography (h33 = 1) from 4 correspondences.
    let mut a: Vec<Vec<f64>> = Vec::with_capacity(8);
    let mut b: Vec<f64> = Vec::with_capacity(8);
    for i in 0..4 {
        let (x, y) = (dst_corners[i][0] as f64, dst_corners[i][1] as f64);
        let (u, v) = (src_corners[i][0] as f64, src_corners[i][1] as f64);
        a.push(vec![x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y]);
        b.push(u);
        a.push(vec![0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y]);
        b.push(v);
    }
    let h = solve_square(a, b).ok_or("[CHECK] corner pin corners are degenerate (singular homography)")?;
    let (iw, ih) = (out_width as i32, out_height as i32);
    let mut out = vec![0.0f32; (out_width as usize) * (out_height as usize) * 4];
    for y in 0..ih {
        for x in 0..iw {
            let (fx, fy) = (x as f64, y as f64);
            let denom = h[6] * fx + h[7] * fy + 1.0;
            if denom.abs() < 1e-12 {
                continue;
            }
            let sx = ((h[0] * fx + h[1] * fy + h[2]) / denom) as f32;
            let sy = ((h[3] * fx + h[4] * fy + h[5]) / denom) as f32;
            let v = sample_bilinear_zero(img, sx, sy);
            let i = ((y * iw + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&v);
        }
    }
    Ok(FloatImage {
        width: out_width,
        height: out_height,
        data: out,
    })
}

/// Displacement warp (K-CMP6.2): destination pixel samples the source
/// at `dst + ((disp.r - 0.5) * 2 * scale_x, (disp.g - 0.5) * 2 * scale_y)`
/// (middle gray = no displacement, Blender convention).
pub(crate) fn displace_image(
    img: &FloatImage,
    disp: &FloatImage,
    scale_x: f32,
    scale_y: f32,
) -> Result<FloatImage, String> {
    if disp.width != img.width || disp.height != img.height {
        return Err(format!(
            "[CHECK] displace dimensions {}x{} differ from image {}x{}",
            disp.width, disp.height, img.width, img.height
        ));
    }
    if !scale_x.is_finite() || !scale_y.is_finite() {
        return Err("[CHECK] displace scales must be finite".into());
    }
    let (iw, ih) = (img.width as i32, img.height as i32);
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..ih {
        for x in 0..iw {
            let i = ((y * iw + x) * 4) as usize;
            let ox = (disp.data[i] - 0.5) * 2.0 * scale_x;
            let oy = (disp.data[i + 1] - 0.5) * 2.0 * scale_y;
            let v = sample_bilinear_zero(img, x as f32 + ox, y as f32 + oy);
            out[i..i + 4].copy_from_slice(&v);
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// Radial lens distortion (K-CMP6.2): per-channel inverse radial
/// solve `rd = ru (1 + k_c ru^2)` by Newton iterations in normalized
/// coordinates (half-size units; documented approximation of
/// Blender's projector/fit model). `fit` pre-scales coordinates by
/// `1 / (1 + max(k, 0))`; `center_offset` shifts the distortion
/// center in pixels (jitter source, resolved by the node arm).
pub(crate) fn lens_distortion_image(
    img: &FloatImage,
    distortion: f32,
    dispersion: f32,
    fit: bool,
    center_offset: [f32; 2],
) -> Result<FloatImage, String> {
    for (name, v) in [
        ("distortion", distortion),
        ("dispersion", dispersion),
        ("center offset x", center_offset[0]),
        ("center offset y", center_offset[1]),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] lens distortion {name} must be finite"));
        }
    }
    let (iw, ih) = (img.width as i32, img.height as i32);
    let (cx, cy) = (
        (img.width as f32 - 1.0) * 0.5 + center_offset[0],
        (img.height as f32 - 1.0) * 0.5 + center_offset[1],
    );
    let fit_scale = if fit && distortion > 0.0 {
        1.0 / (1.0 + distortion)
    } else {
        1.0
    };
    let channel_k = |ch: usize| -> f32 {
        match ch {
            0 => distortion * (1.0 + dispersion),
            2 => distortion * (1.0 - dispersion),
            _ => distortion,
        }
    };
    let solve_ru = |rd: f32, k: f32| -> f32 {
        // Newton solve rd = ru (1 + k ru^2); starts at ru = rd.
        let mut ru = rd;
        for _ in 0..4 {
            let f = ru * (1.0 + k * ru * ru) - rd;
            let df = 1.0 + 3.0 * k * ru * ru;
            if df.abs() < 1e-9 {
                break;
            }
            ru -= f / df;
        }
        ru
    };
    let mut out = vec![0.0f32; img.data.len()];
    for y in 0..ih {
        for x in 0..iw {
            let nx = (x as f32 - cx) / (img.width as f32 * 0.5).max(1.0) * fit_scale;
            let ny = (y as f32 - cy) / (img.height as f32 * 0.5).max(1.0) * fit_scale;
            let rd = (nx * nx + ny * ny).sqrt();
            let i = ((y * iw + x) * 4) as usize;
            if rd < 1e-9 {
                out[i..i + 4].copy_from_slice(&img.data[i..i + 4]);
                continue;
            }
            for ch in 0..3 {
                let ru = solve_ru(rd, channel_k(ch));
                let s = ru / rd;
                let v = sample_bilinear_zero(img, cx + nx * s * (img.width as f32 * 0.5), cy + ny * s * (img.height as f32 * 0.5));
                out[i + ch] = v[ch];
            }
            out[i + 3] = bilinear_sample(img, x as f32, y as f32)[3];
        }
    }
    Ok(FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    })
}

/// UV remap (K-CMP6.2): output pixel samples `img` at
/// `(uv.r * (w-1), uv.g * (h-1))`, transparent outside.
pub(crate) fn map_uv_image(img: &FloatImage, uv: &FloatImage) -> FloatImage {
    let mut out = vec![0.0f32; (uv.width as usize) * (uv.height as usize) * 4];
    for y in 0..uv.height as i32 {
        for x in 0..uv.width as i32 {
            let ui = ((y * uv.width as i32 + x) * 4) as usize;
            let sx = uv.data[ui] * (img.width as f32 - 1.0);
            let sy = uv.data[ui + 1] * (img.height as f32 - 1.0);
            let v = sample_bilinear_zero(img, sx, sy);
            out[ui..ui + 4].copy_from_slice(&v);
        }
    }
    FloatImage {
        width: uv.width,
        height: uv.height,
        data: out,
    }
}

/// Blender Mix blend modes (K-CMP7.1; 16 blend operations + plain Mix).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode16 {
    #[default]
    Mix,
    Multiply,
    Add,
    Subtract,
    Screen,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

fn blend_channel(mode: BlendMode16, a: f32, b: f32) -> f32 {
    match mode {
        BlendMode16::Mix => b,
        BlendMode16::Multiply => a * b,
        BlendMode16::Add => a + b,
        BlendMode16::Subtract => a - b,
        BlendMode16::Screen => 1.0 - (1.0 - a) * (1.0 - b),
        BlendMode16::Overlay => {
            if a < 0.5 {
                2.0 * a * b
            } else {
                1.0 - 2.0 * (1.0 - a) * (1.0 - b)
            }
        }
        BlendMode16::SoftLight => (1.0 - 2.0 * b) * a * a + 2.0 * b * a,
        BlendMode16::HardLight => {
            if b < 0.5 {
                2.0 * a * b
            } else {
                // Plain screen (not the overlay-shaped branch).
                1.0 - (1.0 - a) * (1.0 - b)
            }
        }
        BlendMode16::Difference => (a - b).abs(),
        BlendMode16::Darken => a.min(b),
        BlendMode16::Lighten => a.max(b),
        BlendMode16::ColorDodge => {
            if b >= 1.0 {
                1.0
            } else if b <= 0.0 {
                a
            } else {
                (a / (1.0 - b)).min(1.0)
            }
        }
        BlendMode16::ColorBurn => {
            if b <= 0.0 {
                0.0
            } else {
                (1.0 - (1.0 - a) / b).max(0.0)
            }
        }
        BlendMode16::Hue | BlendMode16::Saturation | BlendMode16::Color | BlendMode16::Luminosity => {
            // Handled at pixel level in blend_pixel; unreachable here.
            b
        }
    }
}

/// One-pixel 16-mode blend (`base` under `blend`), all channels.
pub(crate) fn blend_pixel(mode: BlendMode16, base: [f32; 4], blend: [f32; 4]) -> [f32; 4] {
    match mode {
        BlendMode16::Hue | BlendMode16::Saturation | BlendMode16::Color | BlendMode16::Luminosity => {
            let hb = rgb_to_hsv(blend[0], blend[1], blend[2]);
            let mut ha = rgb_to_hsv(base[0], base[1], base[2]);
            match mode {
                BlendMode16::Hue => ha[0] = hb[0],
                BlendMode16::Saturation => ha[1] = hb[1],
                BlendMode16::Color => {
                    ha[0] = hb[0];
                    ha[1] = hb[1];
                }
                BlendMode16::Luminosity => ha[2] = hb[2],
                _ => unreachable!(),
            }
            let rgb = hsv_to_rgb(ha);
            [rgb[0], rgb[1], rgb[2], blend_channel(BlendMode16::Mix, base[3], blend[3])]
        }
        _ => [
            blend_channel(mode, base[0], blend[0]),
            blend_channel(mode, base[1], blend[1]),
            blend_channel(mode, base[2], blend[2]),
            blend_channel(mode, base[3], blend[3]),
        ],
    }
}

/// Whole-image blend mix (K-CMP7.1): per-pixel blend then factor mix
/// with the base (factor clamped 0..=1).
pub(crate) fn blend_mix_image(
    base: &FloatImage,
    blend: &FloatImage,
    mode: BlendMode16,
    factor: f32,
) -> Result<FloatImage, String> {
    if !factor.is_finite() {
        return Err("[CHECK] blend mix factor must be finite".into());
    }
    if base.width != blend.width || base.height != blend.height {
        return Err(format!(
            "[CHECK] blend mix dimensions differ ({}x{} vs {}x{})",
            base.width, base.height, blend.width, blend.height
        ));
    }
    let f = factor.clamp(0.0, 1.0);
    let mut out = vec![0.0f32; base.data.len()];
    for i in (0..base.data.len()).step_by(4) {
        let a = [base.data[i], base.data[i + 1], base.data[i + 2], base.data[i + 3]];
        let b = [blend.data[i], blend.data[i + 1], blend.data[i + 2], blend.data[i + 3]];
        let blended = blend_pixel(mode, a, b);
        for ch in 0..4 {
            out[i + ch] = a[ch] * (1.0 - f) + blended[ch] * f;
        }
    }
    Ok(FloatImage {
        width: base.width,
        height: base.height,
        data: out,
    })
}

/// Scalar Math node operations (K-CMP7.2; Blender Math node set).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MathOp {
    #[default]
    Add,
    Subtract,
    Multiply,
    Divide,
    MultiplyAdd,
    Power,
    Logarithm,
    Sqrt,
    InverseSqrt,
    Absolute,
    Exponent,
    Floor,
    Ceil,
    Fraction,
    Modulo,
    Wrap,
    Snap,
    PingPong,
    SmoothMin,
    SmoothMax,
    LessThan,
    GreaterThan,
    Minimum,
    Maximum,
    Sign,
    Round,
    Truncate,
    Sine,
    Cosine,
    Tangent,
    Arcsine,
    Arccosine,
    Arctangent,
    Sinh,
    Cosh,
    Tanh,
    Atan2,
    ToDegrees,
    ToRadians,
}

fn sanitize_math(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Scalar math evaluation (K-CMP7.2). Non-finite intermediate results
/// sanitize to 0 (documented; Blender propagates NaN in places).
/// `clamp` clamps the output to [0, 1] (Blender Math checkbox).
pub(crate) fn eval_math(op: MathOp, a: f32, b: f32, c: f32, clamp: bool) -> f32 {
    let r = match op {
        MathOp::Add => a + b,
        MathOp::Subtract => a - b,
        MathOp::Multiply => a * b,
        MathOp::Divide => {
            if b == 0.0 {
                0.0
            } else {
                a / b
            }
        }
        MathOp::MultiplyAdd => a * b + c,
        MathOp::Power => a.powf(b),
        MathOp::Logarithm => {
            if a > 0.0 {
                a.ln()
            } else {
                0.0
            }
        }
        MathOp::Sqrt => {
            if a >= 0.0 {
                a.sqrt()
            } else {
                0.0
            }
        }
        MathOp::InverseSqrt => {
            if a > 0.0 {
                1.0 / a.sqrt()
            } else {
                0.0
            }
        }
        MathOp::Absolute => a.abs(),
        MathOp::Exponent => a.exp(),
        MathOp::Floor => a.floor(),
        MathOp::Ceil => a.ceil(),
        MathOp::Fraction => a - a.floor(),
        MathOp::Modulo => {
            if b == 0.0 {
                0.0
            } else {
                a - b * (a / b).floor()
            }
        }
        MathOp::Wrap => {
            // b = min, c = max (Blender Wrap inputs).
            let range = c - b;
            if range <= 0.0 {
                b
            } else {
                b + (a - b).rem_euclid(range)
            }
        }
        MathOp::Snap => {
            if b == 0.0 {
                a
            } else {
                (a / b).round() * b
            }
        }
        MathOp::PingPong => {
            if b <= 0.0 {
                0.0
            } else {
                let m = a.rem_euclid(2.0 * b);
                if m <= b {
                    m
                } else {
                    2.0 * b - m
                }
            }
        }
        MathOp::SmoothMin | MathOp::SmoothMax => {
            let k = b;
            if k <= 0.0 {
                if op == MathOp::SmoothMin {
                    a.min(c)
                } else {
                    a.max(c)
                }
            } else {
                let h = (0.5 + 0.5 * (if op == MathOp::SmoothMin { c - a } else { a - c }) / k)
                    .clamp(0.0, 1.0);
                let (first, second) = if op == MathOp::SmoothMin { (c, a) } else { (c, a) };
                let mixed = first * (1.0 - h) + second * h;
                let adj = k * h * (1.0 - h);
                if op == MathOp::SmoothMin {
                    mixed - adj
                } else {
                    mixed + adj
                }
            }
        }
        MathOp::LessThan => {
            if a < b {
                1.0
            } else {
                0.0
            }
        }
        MathOp::GreaterThan => {
            if a > b {
                1.0
            } else {
                0.0
            }
        }
        MathOp::Minimum => a.min(b),
        MathOp::Maximum => a.max(b),
        MathOp::Sign => {
            if a > 0.0 {
                1.0
            } else if a < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        MathOp::Round => a.round(),
        MathOp::Truncate => a.trunc(),
        MathOp::Sine => a.sin(),
        MathOp::Cosine => a.cos(),
        MathOp::Tangent => a.tan(),
        MathOp::Arcsine => a.clamp(-1.0, 1.0).asin(),
        MathOp::Arccosine => a.clamp(-1.0, 1.0).acos(),
        MathOp::Arctangent => a.atan(),
        MathOp::Sinh => a.sinh(),
        MathOp::Cosh => a.cosh(),
        MathOp::Tanh => a.tanh(),
        MathOp::Atan2 => a.atan2(b),
        MathOp::ToDegrees => a * 180.0 / std::f32::consts::PI,
        MathOp::ToRadians => a * std::f32::consts::PI / 180.0,
    };
    let r = sanitize_math(r);
    if clamp {
        r.clamp(0.0, 1.0)
    } else {
        r
    }
}

/// Vector Math operations (K-CMP7.2; Blender Vector Math node set).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorMathOp {
    #[default]
    Add,
    Subtract,
    Multiply,
    Scale,
    Length,
    Distance,
    Normalize,
    PositivePart,
    CrossProduct,
    DotProduct,
    Project,
    Reflect,
    Refract,
    FaceForward,
    Midpoint,
}

impl VectorMathOp {
    /// Length/Distance/DotProduct produce scalar Float outputs.
    pub fn is_float_output(&self) -> bool {
        matches!(
            self,
            Self::Length | Self::Distance | Self::DotProduct
        )
    }
}

/// Vector math result (vector or scalar output per op).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VectorMathResult {
    Vector([f32; 3]),
    Float(f32),
}

/// Vector math evaluation (K-CMP7.2). `scale` is the Scale op's scalar
/// (linked socket overrides the field in the node arm); Refract uses
/// eta = 1/scale when scale != 0 else 1 (documented v1 mapping).
pub(crate) fn eval_vector_math(
    op: VectorMathOp,
    a: [f32; 3],
    b: [f32; 3],
    scale: f32,
) -> VectorMathResult {
    let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let len = |x: [f32; 3]| dot(x, x).sqrt();
    match op {
        VectorMathOp::Add => VectorMathResult::Vector([a[0] + b[0], a[1] + b[1], a[2] + b[2]]),
        VectorMathOp::Subtract => {
            VectorMathResult::Vector([a[0] - b[0], a[1] - b[1], a[2] - b[2]])
        }
        VectorMathOp::Multiply => {
            VectorMathResult::Vector([a[0] * b[0], a[1] * b[1], a[2] * b[2]])
        }
        VectorMathOp::Scale => {
            VectorMathResult::Vector([a[0] * scale, a[1] * scale, a[2] * scale])
        }
        VectorMathOp::Length => VectorMathResult::Float(sanitize_math(len(a))),
        VectorMathOp::Distance => {
            VectorMathResult::Float(sanitize_math(len([a[0] - b[0], a[1] - b[1], a[2] - b[2]])))
        }
        VectorMathOp::DotProduct => VectorMathResult::Float(sanitize_math(dot(a, b))),
        VectorMathOp::Normalize => {
            let l = len(a);
            if l > 0.0 {
                VectorMathResult::Vector([a[0] / l, a[1] / l, a[2] / l])
            } else {
                VectorMathResult::Vector(a)
            }
        }
        VectorMathOp::PositivePart => {
            VectorMathResult::Vector([a[0].max(0.0), a[1].max(0.0), a[2].max(0.0)])
        }
        VectorMathOp::Midpoint => {
            VectorMathResult::Vector([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5])
        }
        VectorMathOp::CrossProduct => VectorMathResult::Vector([
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]),
        VectorMathOp::Project => {
            let denom = dot(b, b);
            if denom == 0.0 {
                VectorMathResult::Vector([0.0; 3])
            } else {
                let t = dot(a, b) / denom;
                VectorMathResult::Vector([b[0] * t, b[1] * t, b[2] * t])
            }
        }
        VectorMathOp::Reflect => {
            let d = 2.0 * dot(a, b);
            VectorMathResult::Vector([a[0] - d * b[0], a[1] - d * b[1], a[2] - d * b[2]])
        }
        VectorMathOp::Refract => {
            let eta = if scale != 0.0 { 1.0 / scale } else { 1.0 };
            let cos_i = -dot(a, b);
            let k = 1.0 - eta * eta * (1.0 - cos_i * cos_i);
            if k < 0.0 {
                VectorMathResult::Vector([0.0; 3])
            } else {
                let f = eta * cos_i - k.sqrt();
                VectorMathResult::Vector([
                    eta * a[0] + f * b[0],
                    eta * a[1] + f * b[1],
                    eta * a[2] + f * b[2],
                ])
            }
        }
        VectorMathOp::FaceForward => {
            if dot(a, b) < 0.0 {
                VectorMathResult::Vector([-a[0], -a[1], -a[2]])
            } else {
                VectorMathResult::Vector(a)
            }
        }
    }
}

/// Map Range interpolation (K-CMP7.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapRangeInterp {
    #[default]
    Linear,
    Stepped,
    Smoothstep,
}

/// Map Range evaluation (K-CMP7.3): normalize by the from-range,
/// optionally clamp, interpolate the normalized parameter, then
/// scale into the to-range. `stepped_step` is the step size for
/// Stepped interpolation (Blender default 0.25).
pub(crate) fn map_range(
    value: f32,
    from_min: f32,
    from_max: f32,
    to_min: f32,
    to_max: f32,
    interpolation: MapRangeInterp,
    clamp: bool,
    stepped_step: f32,
) -> Result<f32, String> {
    for v in [value, from_min, from_max, to_min, to_max, stepped_step] {
        if !v.is_finite() {
            return Err("[CHECK] map range parameters must be finite".into());
        }
    }
    if from_max == from_min {
        return Err("[CHECK] map range from_max must differ from from_min".into());
    }
    if interpolation == MapRangeInterp::Stepped && stepped_step <= 0.0 {
        return Err("[CHECK] map range stepped step must be > 0".into());
    }
    let mut t = (value - from_min) / (from_max - from_min);
    if clamp {
        t = t.clamp(0.0, 1.0);
    }
    let t = match interpolation {
        MapRangeInterp::Linear => t,
        MapRangeInterp::Stepped => {
            if t >= 1.0 {
                1.0
            } else if t <= 0.0 {
                0.0
            } else {
                (t / stepped_step).floor() * stepped_step
            }
        }
        MapRangeInterp::Smoothstep => {
            let c = t.clamp(0.0, 1.0);
            c * c * (3.0 - 2.0 * c)
        }
    };
    Ok(to_min + t * (to_max - to_min))
}

/// Clamp node types (K-CMP7.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClampType {
    #[default]
    MinMax,
    Range,
}

/// Clamp evaluation (K-CMP7.3): MinMax clamps into [min, max];
/// Range wraps into [min, max) modulo the span.
pub(crate) fn clamp_value(
    value: f32,
    min: f32,
    max: f32,
    kind: ClampType,
) -> Result<f32, String> {
    if ![value, min, max].iter().all(|v| v.is_finite()) {
        return Err("[CHECK] clamp parameters must be finite".into());
    }
    if max <= min {
        return Err("[CHECK] clamp max must exceed min".into());
    }
    Ok(match kind {
        ClampType::MinMax => value.clamp(min, max),
        ClampType::Range => min + (value - min).rem_euclid(max - min),
    })
}

/// Color ramp stop (K-CMP7.3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorStop {
    pub position: f32,
    pub color: [f32; 4],
}

/// Color ramp interpolation (K-CMP7.3). `BSpline` shares the Cardinal
/// Catmull-Rom evaluation in v1 (documented).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorRampInterp {
    #[default]
    Ease,
    Cardinal,
    Linear,
    BSpline,
    Constant,
}

/// Color ramp evaluation (K-CMP7.3): stops sorted by position,
/// ends clamped; Cardinal/BSpline use Catmull-Rom per channel
/// through the stop colors.
pub(crate) fn eval_color_ramp(
    stops: &[ColorStop],
    interpolation: ColorRampInterp,
    x: f32,
) -> Result<[f32; 4], String> {
    if stops.is_empty() {
        return Err("[CHECK] color ramp needs at least one stop".into());
    }
    if !x.is_finite() {
        return Err("[CHECK] color ramp factor must be finite".into());
    }
    for s in stops {
        if !s.position.is_finite() || s.color.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] color ramp stops must be finite".into());
        }
    }
    let mut sorted: Vec<ColorStop> = stops.to_vec();
    sorted.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap_or(std::cmp::Ordering::Equal));
    if x <= sorted[0].position {
        return Ok(sorted[0].color);
    }
    if x >= sorted.last().unwrap().position {
        return Ok(sorted.last().unwrap().color);
    }
    let seg = sorted.windows(2).position(|w| x >= w[0].position && x <= w[1].position).unwrap();
    let (p1, p2) = (sorted[seg], sorted[seg + 1]);
    let span = p2.position - p1.position;
    let t = if span > 0.0 { (x - p1.position) / span } else { 0.0 };
    let mut out = [0.0f32; 4];
    match interpolation {
        ColorRampInterp::Constant => return Ok(p1.color),
        ColorRampInterp::Linear => {
            for ch in 0..4 {
                out[ch] = p1.color[ch] + (p2.color[ch] - p1.color[ch]) * t;
            }
        }
        ColorRampInterp::Ease => {
            let s = t * t * (3.0 - 2.0 * t);
            for ch in 0..4 {
                out[ch] = p1.color[ch] + (p2.color[ch] - p1.color[ch]) * s;
            }
        }
        ColorRampInterp::Cardinal | ColorRampInterp::BSpline => {
            let p0 = if seg > 0 { sorted[seg - 1] } else { p1 };
            let p3 = if seg + 2 < sorted.len() { sorted[seg + 2] } else { p2 };
            let (t2, t3) = (t * t, t * t * t);
            for ch in 0..4 {
                out[ch] = 0.5
                    * ((2.0 * p1.color[ch])
                        + (-p0.color[ch] + p2.color[ch]) * t
                        + (2.0 * p0.color[ch] - 5.0 * p1.color[ch] + 4.0 * p2.color[ch] - p3.color[ch]) * t2
                        + (-p0.color[ch] + 3.0 * p1.color[ch] - 3.0 * p2.color[ch] + p3.color[ch]) * t3);
            }
        }
    }
    Ok(out)
}

/// Deterministic integer lattice hash -> [0, 1) (splitmix64 style).
fn hash2f(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (seed as u64)
        ^ (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 40) as f32) / 16777216.0
}

fn value_noise_2d(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let v00 = hash2f(x0, y0, seed);
    let v10 = hash2f(x0 + 1, y0, seed);
    let v01 = hash2f(x0, y0 + 1, seed);
    let v11 = hash2f(x0 + 1, y0 + 1, seed);
    (v00 * (1.0 - sx) + v10 * sx) * (1.0 - sy) + (v01 * (1.0 - sx) + v11 * sx) * sy
}

fn fbm_2d(x: f32, y: f32, octaves: u32, roughness: f32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 1.0f32;
    let mut norm = 0.0f32;
    let mut fx = x;
    let mut fy = y;
    for i in 0..octaves.max(1) {
        sum += amp * value_noise_2d(fx, fy, seed.wrapping_add(i * 101));
        norm += amp;
        amp *= roughness;
        fx *= 2.0;
        fy *= 2.0;
    }
    if norm > 0.0 {
        sum / norm
    } else {
        0.0
    }
}

fn gray_image(w: u32, h: u32, f: &dyn Fn(u32, u32) -> f32) -> FloatImage {
    let mut data = vec![0.0f32; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let v = f(x, y);
            let i = ((y * w + x) * 4) as usize;
            data[i] = v;
            data[i + 1] = v;
            data[i + 2] = v;
            data[i + 3] = 1.0;
        }
    }
    FloatImage {
        width: w,
        height: h,
        data,
    }
}

/// Value-noise fBm texture (K-CMP7.4): `scale` features across the
/// image width; octaves/roughness per Blender Noise Texture; optional
/// domain distortion by a second noise field.
pub(crate) fn noise_texture_image(
    w: u32,
    h: u32,
    scale: f32,
    octaves: u32,
    roughness: f32,
    distortion: f32,
    seed: u32,
) -> FloatImage {
    let oct = octaves.clamp(1, 16);
    gray_image(w, h, &|x, y| {
        let (u, v) = (x as f32 / w.max(1) as f32 * scale, y as f32 / h.max(1) as f32 * scale);
        if distortion != 0.0 {
            let dx = (value_noise_2d(u * 0.5, v * 0.5, seed ^ 0x51ab) - 0.5) * 2.0 * distortion;
            let dy = (value_noise_2d(u * 0.5, v * 0.5, seed ^ 0x9e37) - 0.5) * 2.0 * distortion;
            fbm_2d(u + dx, v + dy, oct, roughness, seed)
        } else {
            fbm_2d(u, v, oct, roughness, seed)
        }
    })
}

/// Voronoi feature selector (K-CMP7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoronoiFeature {
    #[default]
    F1,
    SmoothF1,
    DistanceToEdge,
}

/// Jittered-grid Voronoi texture (K-CMP7.4): F1 / smooth-F1 /
/// distance-to-edge fields, normalized by scale (documented v1:
/// smooth F1 uses polynomial smooth-min mixing of the two nearest).
pub(crate) fn voronoi_texture_image(
    w: u32,
    h: u32,
    scale: f32,
    feature: VoronoiFeature,
    smoothness: f32,
    randomness: f32,
    seed: u32,
) -> FloatImage {
    let jitter = randomness.clamp(0.0, 1.0);
    gray_image(w, h, &|x, y| {
        let (fx, fy) = (x as f32 / w.max(1) as f32 * scale, y as f32 / h.max(1) as f32 * scale);
        let (cx, cy) = (fx.floor() as i32, fy.floor() as i32);
        let mut f1 = f32::INFINITY;
        let mut f2 = f32::INFINITY;
        for cell_y in cy - 1..=cy + 1 {
            for cell_x in cx - 1..=cx + 1 {
                let px_ = cell_x as f32 + hash2f(cell_x, cell_y, seed) * jitter;
                let py_ = cell_y as f32 + hash2f(cell_x, cell_y, seed ^ 0x85eb) * jitter;
                let d = ((fx - px_).powi(2) + (fy - py_).powi(2)).sqrt();
                if d < f1 {
                    f2 = f1;
                    f1 = d;
                } else if d < f2 {
                    f2 = d;
                }
            }
        }
        let v = match feature {
            VoronoiFeature::F1 => f1,
            VoronoiFeature::DistanceToEdge => (f2 - f1).max(0.0),
            VoronoiFeature::SmoothF1 => {
                let k = smoothness.max(0.001);
                let h = ((f2 - f1) / k).clamp(0.0, 1.0);
                let mixed = f1 * (1.0 - h) + f2 * h;
                mixed - k * h * (1.0 - h)
            }
        };
        (v / scale.max(1e-6)).clamp(0.0, 1.0)
    })
}

/// Wave kind (K-CMP7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveType {
    #[default]
    Bands,
    Rings,
}

/// Wave band direction (K-CMP7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandsDirection {
    #[default]
    X,
    Y,
    Diagonal,
}

/// Wave profile (K-CMP7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveProfile {
    #[default]
    Sine,
    Sawtooth,
    Triangle,
}

/// Wave texture (K-CMP7.4 documented simplification): band/ring phase
/// with optional fBm turbulence from `detail` octaves scaled by
/// `detail_scale` (Blender's distortion/detail model approximated).
#[allow(clippy::too_many_arguments)]
pub(crate) fn wave_texture_image(
    w: u32,
    h: u32,
    wave_type: WaveType,
    direction: BandsDirection,
    profile: WaveProfile,
    scale: f32,
    distortion: f32,
    detail: u32,
    detail_scale: f32,
    phase_offset: f32,
    seed: u32,
) -> FloatImage {
    gray_image(w, h, &|x, y| {
        let (u, v) = (x as f32 / w.max(1) as f32, y as f32 / h.max(1) as f32);
        let mut coord = match wave_type {
            WaveType::Bands => match direction {
                BandsDirection::X => u,
                BandsDirection::Y => v,
                BandsDirection::Diagonal => (u + v) * 0.5,
            },
            WaveType::Rings => {
                let (dx, dy) = (u - 0.5, v - 0.5);
                (dx * dx + dy * dy).sqrt() * 2.0
            }
        };
        if distortion != 0.0 {
            coord += (fbm_2d(u * 3.0, v * 3.0, detail.max(1), detail_scale.clamp(0.0, 1.0), seed)
                - 0.5)
                * distortion;
        }
        let phase = coord * scale + phase_offset;
        let frac = phase.rem_euclid(1.0);
        match profile {
            WaveProfile::Sine => 0.5 + 0.5 * (phase * std::f32::consts::TAU).sin(),
            WaveProfile::Sawtooth => frac,
            WaveProfile::Triangle => {
                if frac < 0.5 {
                    frac * 2.0
                } else {
                    2.0 - frac * 2.0
                }
            }
        }
    })
}

/// Gabor stand-in texture (K-CMP7.4 documented approximation): a
/// single oriented sinusoid with noise phase instead of stochastic
/// Gabor kernel summation.
pub(crate) fn gabor_texture_image(
    w: u32,
    h: u32,
    scale: f32,
    angle_deg: f32,
    seed: u32,
) -> FloatImage {
    let a = angle_deg.to_radians();
    gray_image(w, h, &|x, y| {
        let (u, v) = (x as f32 / w.max(1) as f32, y as f32 / h.max(1) as f32);
        let turb = (value_noise_2d(u * 4.0, v * 4.0, seed) - 0.5) * 2.0;
        let phase = (u * a.cos() + v * a.sin()) * scale + turb;
        0.5 + 0.5 * (phase * std::f32::consts::TAU).sin()
    })
}

/// Brick texture (K-CMP7.4 documented subset): running-bond bricks
/// with per-brick color bias, mortar lines, offset/squash patterns.
#[allow(clippy::too_many_arguments)]
pub(crate) fn brick_texture_image(
    w: u32,
    h: u32,
    color1: [f32; 3],
    color2: [f32; 3],
    mortar: [f32; 3],
    offset: f32,
    offset_frequency: u32,
    squash: f32,
    squash_frequency: u32,
    brick_width: u32,
    row_height: u32,
    mortar_size: u32,
    bias: f32,
    seed: u32,
) -> FloatImage {
    let mut data = vec![0.0f32; (w as usize) * (h as usize) * 4];
    let bw = brick_width.max(1) as i32;
    let rh = row_height.max(1) as i32;
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let row = y.div_euclid(rh);
            let row_in = y.rem_euclid(rh);
            let mut row_len = bw as f32;
            if squash_frequency > 0 && row.rem_euclid(squash_frequency as i32 * 2) >= squash_frequency as i32 {
                row_len *= squash.clamp(0.05, 20.0);
            }
            let mut shift = 0.0f32;
            if offset_frequency > 0 && row.rem_euclid(offset_frequency as i32 * 2) >= offset_frequency as i32 {
                shift = offset * row_len;
            }
            let lx = (x as f32 + shift).rem_euclid(row_len.max(1.0));
            let mortar_px = mortar_size as f32;
            let in_mortar_x = lx < mortar_px || lx > row_len - mortar_px;
            let in_mortar_y = (row_in as f32) < mortar_px;
            let col = (((x as f32 + shift) / row_len.max(1.0)).floor() as i64).rem_euclid(2) == 0;
            let hashv = hash2f((x as f32 / row_len.max(1.0)).floor() as i32, row, seed);
            let t = ((hashv - 0.5) * bias).clamp(-0.5, 0.5) + if col { 0.5 } else { 0.0 };
            let t = t.clamp(0.0, 1.0);
            let base = [
                color1[0] * (1.0 - t) + color2[0] * t,
                color1[1] * (1.0 - t) + color2[1] * t,
                color1[2] * (1.0 - t) + color2[2] * t,
            ];
            let rgb = if in_mortar_x || in_mortar_y { mortar } else { base };
            let i = ((y * w as i32 + x) * 4) as usize;
            data[i] = rgb[0];
            data[i + 1] = rgb[1];
            data[i + 2] = rgb[2];
            data[i + 3] = 1.0;
        }
    }
    FloatImage {
        width: w,
        height: h,
        data,
    }
}

/// Two-color checkerboard (K-CMP7.4).
pub(crate) fn checker_texture_image(
    w: u32,
    h: u32,
    color1: [f32; 3],
    color2: [f32; 3],
    cell_size: u32,
) -> FloatImage {
    let cell = cell_size.max(1);
    let mut data = vec![0.0f32; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let c = ((x / cell + y / cell) % 2 == 0).then_some(color1).unwrap_or(color2);
            let i = ((y * w + x) * 4) as usize;
            data[i] = c[0];
            data[i + 1] = c[1];
            data[i + 2] = c[2];
            data[i + 3] = 1.0;
        }
    }
    FloatImage {
        width: w,
        height: h,
        data,
    }
}

/// Gradient kinds (K-CMP7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientType {
    #[default]
    Linear,
    Quadratic,
    Radial,
    QuadraticSphere,
    Diagonal,
    Spherical,
}

/// Gradient texture (K-CMP7.4): normalized coordinate fields.
pub(crate) fn gradient_texture_image(w: u32, h: u32, kind: GradientType) -> FloatImage {
    gray_image(w, h, &|x, y| {
        let (u, v) = (x as f32 / (w.max(1) - 1).max(1) as f32, y as f32 / (h.max(1) - 1).max(1) as f32);
        match kind {
            GradientType::Linear => u,
            GradientType::Quadratic => u * u,
            GradientType::Diagonal => (u + v) * 0.5,
            GradientType::Radial => {
                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
                (d * 2.0).clamp(0.0, 1.0)
            }
            GradientType::QuadraticSphere => {
                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.0;
                (d * d).clamp(0.0, 1.0)
            }
            GradientType::Spherical => {
                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.0;
                (1.0 - d).clamp(0.0, 1.0)
            }
        }
    })
}

/// Magic turbulence texture (K-CMP7.4 documented sin-turbulence
/// approximation of Blender's magic texture).
pub(crate) fn magic_texture_image(
    w: u32,
    h: u32,
    scale: f32,
    distortion: f32,
    seed: u32,
) -> FloatImage {
    gray_image(w, h, &|x, y| {
        let (u, v) = (x as f32 / w.max(1) as f32 * scale, y as f32 / h.max(1) as f32 * scale);
        let turb = distortion
            * (value_noise_2d(u * 0.5 + seed as f32 * 0.01, v * 0.5, seed) - 0.5)
            * 10.0;
        let s = (u + v + turb).sin() + (u - v + turb * 0.5).sin();
        (0.5 + 0.25 * s).clamp(0.0, 1.0)
    })
}

/// Per-pixel white noise (K-CMP7.4): deterministic hash per pixel.
pub(crate) fn white_noise_image(w: u32, h: u32, seed: u32) -> FloatImage {
    gray_image(w, h, &|x, y| hash2f(x as i32, y as i32, seed))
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
