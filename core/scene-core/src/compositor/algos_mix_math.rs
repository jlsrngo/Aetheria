use super::*;
use serde::{Deserialize, Serialize};
use super::super::nodes::FloatImage;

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaOverMode {
    #[default]
    Premultiplied,
    Disjoint,
    Conjoint,
}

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

pub(crate) fn invert_image(img: &FloatImage) -> FloatImage {
    FloatImage {
        width: img.width,
        height: img.height,
        data: img.data.iter().map(|v| 1.0 - v).collect(),
    }
}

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

pub(crate) fn combine_color_value(mode: CombineMode, v: [f32; 4]) -> Result<[f32; 4], String> {
    if v.iter().any(|x| !x.is_finite()) {
        return Err("[CHECK] combine color components must be finite".into());
    }
    let rgb = match mode {
        CombineMode::Rgba => [v[0], v[1], v[2]],
        CombineMode::Hsva => hsv_to_rgb([v[0], v[1], v[2]]),
        CombineMode::Hsla => hsl_to_rgb([v[0], v[1], v[2]]),
        CombineMode::Ycca => ycbcr_to_rgb([v[0], v[1], v[2]], 0.2126, 0.7152, 0.0722, true),
        CombineMode::Yuva => ycbcr_to_rgb([v[0], v[1], v[2]], 0.299, 0.587, 0.114, false),
    };
    Ok([rgb[0], rgb[1], rgb[2], v[3]])
}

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

pub(crate) fn signed_mask_distance(img: &FloatImage) -> Vec<f32> {
    let mut swapped = img.clone();
    for i in (0..swapped.data.len()).step_by(4) {
        swapped.data[i + 3] = img.data[i];
    }
    signed_alpha_distance(&swapped)
}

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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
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

pub(crate) fn murmur3_x64_128(data: &[u8], seed: u32) -> (u64, u64) {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let mut h1 = seed as u64;
    let mut h2 = seed as u64;
    let nblocks = data.len() / 16;
    for i in 0..nblocks {
        let o = i * 16;
        let mut k1 = u64::from_le_bytes([
            data[o], data[o + 1], data[o + 2], data[o + 3], data[o + 4], data[o + 5], data[o + 6],
            data[o + 7],
        ]);
        let mut k2 = u64::from_le_bytes([
            data[o + 8], data[o + 9], data[o + 10], data[o + 11], data[o + 12], data[o + 13],
            data[o + 14], data[o + 15],
        ]);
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

pub(crate) fn cryptomatte_name_to_float(name: &str) -> f32 {
    let (h1, _) = murmur3_x64_128(name.as_bytes(), 0);
    let mut bits = h1 as u32;
    if bits & 0x7f80_0000 == 0x7f80_0000 {
        bits ^= 0x007f_ffff;
    }
    f32::from_bits(bits)
}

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

pub(crate) fn sample_bilinear_zero(img: &FloatImage, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (img.width as f32, img.height as f32);
    let eps = 1e-4;
    if x < -eps || y < -eps || x > w - 1.0 + eps || y > h - 1.0 + eps {
        return [0.0; 4];
    }
    bilinear_sample(img, x, y)
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipAxis {
    #[default]
    X,
    Y,
    Both,
}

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

pub(crate) fn homography_warp(
    img: &FloatImage,
    src_corners: [[f32; 2]; 4],
    dst_corners: [[f32; 2]; 4],
) -> Result<FloatImage, String> {
    homography_warp_to(img, src_corners, dst_corners, img.width, img.height)
}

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
            b
        }
    }
}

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
                let (first, second) = (c, a);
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
    pub fn is_float_output(&self) -> bool {
        matches!(
            self,
            Self::Length | Self::Distance | Self::DotProduct
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VectorMathResult {
    Vector([f32; 3]),
    Float(f32),
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapRangeInterp {
    #[default]
    Linear,
    Stepped,
    Smoothstep,
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClampType {
    #[default]
    MinMax,
    Range,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorStop {
    pub position: f32,
    pub color: [f32; 4],
}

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
    let Some(last) = sorted.last() else {
        return Ok([0.0; 4]);
    };
    if x >= last.position {
        return Ok(last.color);
    }
    let Some(seg) = sorted
        .windows(2)
        .position(|w| x >= w[0].position && x <= w[1].position)
    else {
        return Ok(last.color);
    };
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoronoiFeature {
    #[default]
    F1,
    SmoothF1,
    DistanceToEdge,
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveType {
    #[default]
    Bands,
    Rings,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandsDirection {
    #[default]
    X,
    Y,
    Diagonal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveProfile {
    #[default]
    Sine,
    Sawtooth,
    Triangle,
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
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

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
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

pub(crate) fn white_noise_image(w: u32, h: u32, seed: u32) -> FloatImage {
    gray_image(w, h, &|x, y| hash2f(x as i32, y as i32, seed))
}

