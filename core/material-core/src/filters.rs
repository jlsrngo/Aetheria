//! Pure-CPU spatial compositor filters (`filters.rs`): fixed-point blur, sharpen, slope-blur,
//! warp / directional warp, Euclidean/chessboard bevel, histogram scan, and HSL adjustment.
//!
//! Adapted from TextureCraft `crates/compose/src/{eval.rs, shape_distance.rs, slope_texel.rs, warp_texel.rs, histogram_scan.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use crate::color_math::{perceptive_hsl_adjust, shift_unit};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

const FIX: f64 = (1i64 << 24) as f64;
const INV_FIX: f64 = 1.0 / FIX;

#[inline]
fn f32_to_fix(v: f32) -> i64 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(-1e6, 1e6) as f64 * FIX).round() as i64
}

fn box_line_fix(src: &[i64], dst: &mut [i64], radius: usize) {
    let n = src.len();
    if n == 0 {
        return;
    }
    let r = radius;
    let d = (2 * r + 1) as i64;
    let first = src[0];
    let last = src[n - 1];
    let mut acc: i128 = 0;
    for k in -(r as isize)..=(r as isize) {
        let s = if k < 0 {
            first
        } else if (k as usize) >= n {
            last
        } else {
            src[k as usize]
        };
        acc += s as i128;
    }
    for i in 0..n {
        let div = (2 * acc + d as i128).div_euclid((2 * d) as i128);
        dst[i] = div as i64;
        let sub = if i <= r { first } else { src[i - r] };
        let add = if i + r + 1 < n {
            src[i + r + 1]
        } else {
            last
        };
        acc += add as i128 - sub as i128;
    }
}

fn three_pass_box_fix(buf: &mut [i64], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let mut row_tmp = vec![0i64; w];
    let mut row_src = vec![0i64; w];
    for y in 0..h {
        let base = y * w;
        row_src.copy_from_slice(&buf[base..base + w]);
        box_line_fix(&row_src, &mut row_tmp, radius);
        box_line_fix(&row_tmp, &mut row_src, radius);
        box_line_fix(&row_src, &mut row_tmp, radius);
        buf[base..base + w].copy_from_slice(&row_tmp);
    }
    let mut col_src = vec![0i64; h];
    let mut col_tmp = vec![0i64; h];
    for x in 0..w {
        for y in 0..h {
            col_src[y] = buf[y * w + x];
        }
        box_line_fix(&col_src, &mut col_tmp, radius);
        box_line_fix(&col_tmp, &mut col_src, radius);
        box_line_fix(&col_src, &mut col_tmp, radius);
        for y in 0..h {
            buf[y * w + x] = col_tmp[y];
        }
    }
}

/// Three-pass fixed-point separable box blur with optional `covered` coverage weighting.
pub fn blur_f32(src: &[f32], covered: Option<&[bool]>, w: u32, h: u32, radius: usize) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if src.len() < total || radius == 0 {
        return src.to_vec();
    }

    if let Some(cov) = covered {
        if cov.len() >= total {
            let mut sums: Vec<i64> = (0..total)
                .map(|i| if cov[i] { f32_to_fix(src[i]) } else { 0 })
                .collect();
            let mut weights: Vec<i64> = (0..total)
                .map(|i| if cov[i] { FIX as i64 } else { 0 })
                .collect();
            three_pass_box_fix(&mut sums, wi, hi, radius);
            three_pass_box_fix(&mut weights, wi, hi, radius);
            return (0..total)
                .map(|i| {
                    let wt = (weights[i] as f64) * INV_FIX;
                    if wt > 1e-6 {
                        (((sums[i] as f64) * INV_FIX) / wt) as f32
                    } else {
                        src[i]
                    }
                })
                .collect();
        }
    }

    let mut buf: Vec<i64> = src[..total].iter().map(|&v| f32_to_fix(v)).collect();
    three_pass_box_fix(&mut buf, wi, hi, radius);
    buf.into_iter()
        .map(|v| ((v as f64) * INV_FIX) as f32)
        .collect()
}

/// Resolution-scaled unsharp-mask sharpen filter.
pub fn sharpen_f32(src: &[f32], w: u32, h: u32, amount: f32) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if src.len() < total || amount.abs() < 1e-6 {
        return src.to_vec();
    }
    let res = w.max(h) as f32;
    let radius = ((1.5 * res / 2048.0).max(0.75)).round().max(1.0) as usize;
    let blurred = blur_f32(&src[..total], None, w, h, radius);
    (0..total)
        .map(|i| (src[i] + amount * (src[i] - blurred[i])).clamp(0.0, 1.0))
        .collect()
}

#[inline]
fn sample_bilinear_clamped(buf: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let cx = x.clamp(0.0, (w - 1) as f32);
    let cy = y.clamp(0.0, (h - 1) as f32);
    let x0 = cx.floor() as usize;
    let y0 = cy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = cx - (x0 as f32);
    let fy = cy - (y0 as f32);
    let s00 = buf[y0 * w + x0];
    let s10 = buf[y0 * w + x1];
    let s01 = buf[y1 * w + x0];
    let s11 = buf[y1 * w + x1];
    let top = s00 + (s10 - s00) * fx;
    let bot = s01 + (s11 - s01) * fx;
    top + (bot - top) * fy
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlopeBlurMode {
    #[default]
    Blur,
    Max,
    Min,
}

/// Slope-driven directional erosion/dilation along the downhill gradient of `slope_src`.
pub fn slope_blur_f32(
    src: &[f32],
    slope_src: &[f32],
    w: u32,
    h: u32,
    intensity: f32,
    quality: f32,
    mode: SlopeBlurMode,
) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if src.len() < total || slope_src.len() < total || intensity.abs() < 1e-6 {
        return src.to_vec();
    }
    let res = w.max(h) as f32;
    let reach = (intensity.clamp(0.0, 1.0) * 0.05) * res;
    if reach < 0.05 {
        return src.to_vec();
    }
    let probe = (res / 256.0).max(1.0);
    let steps = ((reach * 0.5).ceil().max(1.0) * quality.clamp(0.25, 4.0))
        .round()
        .clamp(1.0, 32.0) as usize;

    let mut out = vec![0.0f32; total];
    for y in 0..hi {
        for x in 0..wi {
            let fx = x as f32;
            let fy = y as f32;
            let dx = sample_bilinear_clamped(slope_src, wi, hi, fx - probe, fy)
                - sample_bilinear_clamped(slope_src, wi, hi, fx + probe, fy);
            let dy = sample_bilinear_clamped(slope_src, wi, hi, fx, fy - probe)
                - sample_bilinear_clamped(slope_src, wi, hi, fx, fy + probe);
            let mag = dx.hypot(dy);
            if mag <= 1e-6 {
                out[y * wi + x] = src[y * wi + x];
                continue;
            }
            let ux = dx / mag;
            let uy = dy / mag;
            let mut acc = 0.0f32;
            let mut extremum = src[y * wi + x];
            for s in 0..=steps {
                let t = ((s as f32) / (steps as f32)) * reach;
                let v = sample_bilinear_clamped(src, wi, hi, fx + ux * t, fy + uy * t);
                match mode {
                    SlopeBlurMode::Blur => acc += v,
                    SlopeBlurMode::Max => extremum = extremum.max(v),
                    SlopeBlurMode::Min => extremum = extremum.min(v),
                }
            }
            out[y * wi + x] = match mode {
                SlopeBlurMode::Blur => (acc / (steps + 1) as f32).clamp(0.0, 1.0),
                SlopeBlurMode::Max | SlopeBlurMode::Min => extremum.clamp(0.0, 1.0),
            };
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarpCombine {
    #[default]
    Average,
    Max,
    Min,
    Chain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarpMode {
    #[default]
    Warp,
    Directional,
    MultiDirectional {
        count: u8,
        combine: WarpCombine,
    },
}

/// Slope warp, single-direction warp, and 2/4-direction multi-directional warp.
pub fn warp_f32(
    src: &[f32],
    guide: &[f32],
    w: u32,
    h: u32,
    intensity: f32,
    angle_deg: f32,
    mode: WarpMode,
) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if src.len() < total || guide.len() < total || intensity.abs() < 1e-6 {
        return src.to_vec();
    }
    let res = w.max(h) as f32;
    let reach = intensity * 0.05 * res;
    let mut out = vec![0.0f32; total];

    match mode {
        WarpMode::Warp => {
            let probe = (res / 256.0).max(1.0);
            let across = (2.0 * probe) / res.max(1.0);
            for y in 0..hi {
                for x in 0..wi {
                    let fx = x as f32;
                    let fy = y as f32;
                    let rx = sample_bilinear_clamped(guide, wi, hi, fx + probe, fy)
                        - sample_bilinear_clamped(guide, wi, hi, fx - probe, fy);
                    let ry = sample_bilinear_clamped(guide, wi, hi, fx, fy + probe)
                        - sample_bilinear_clamped(guide, wi, hi, fx, fy - probe);
                    let mut vx = rx / across * 0.25;
                    let mut vy = ry / across * 0.25;
                    let mag = vx.hypot(vy);
                    if mag > 1.0 {
                        vx /= mag;
                        vy /= mag;
                    }
                    out[y * wi + x] =
                        sample_bilinear_clamped(src, wi, hi, fx + vx * reach, fy + vy * reach);
                }
            }
        }
        WarpMode::Directional => {
            let rad = angle_deg.to_radians();
            let (dx, dy) = (rad.cos(), rad.sin());
            for y in 0..hi {
                for x in 0..wi {
                    let along = (2.0 * guide[y * wi + x] - 1.0).clamp(-1.0, 1.0) * reach;
                    out[y * wi + x] = sample_bilinear_clamped(
                        src,
                        wi,
                        hi,
                        x as f32 + dx * along,
                        y as f32 + dy * along,
                    );
                }
            }
        }
        WarpMode::MultiDirectional { count, combine } => {
            let n_dirs = match count {
                0 | 1 => 1usize,
                2 => 2usize,
                _ => 4usize,
            };
            let base = angle_deg.to_radians();
            if matches!(combine, WarpCombine::Chain) {
                let mut cur = src[..total].to_vec();
                let mut next = vec![0.0f32; total];
                for d in 0..n_dirs {
                    let rad = base + (d as f32) * (TAU / (n_dirs as f32));
                    let (dx, dy) = (rad.cos(), rad.sin());
                    for y in 0..hi {
                        for x in 0..wi {
                            let along = (2.0 * guide[y * wi + x] - 1.0).clamp(-1.0, 1.0) * reach;
                            next[y * wi + x] = sample_bilinear_clamped(
                                &cur,
                                wi,
                                hi,
                                x as f32 + dx * along,
                                y as f32 + dy * along,
                            );
                        }
                    }
                    std::mem::swap(&mut cur, &mut next);
                }
                return cur;
            }
            let dirs: Vec<(f32, f32)> = (0..n_dirs)
                .map(|d| {
                    let rad = base + (d as f32) * (TAU / (n_dirs as f32));
                    (rad.cos(), rad.sin())
                })
                .collect();
            for y in 0..hi {
                for x in 0..wi {
                    let along = (2.0 * guide[y * wi + x] - 1.0).clamp(-1.0, 1.0) * reach;
                    let mut sum = 0.0f32;
                    let mut best = if matches!(combine, WarpCombine::Max) {
                        f32::NEG_INFINITY
                    } else {
                        f32::INFINITY
                    };
                    for &(dx, dy) in &dirs {
                        let s = sample_bilinear_clamped(
                            src,
                            wi,
                            hi,
                            x as f32 + dx * along,
                            y as f32 + dy * along,
                        );
                        sum += s;
                        if matches!(combine, WarpCombine::Max) {
                            best = best.max(s);
                        } else {
                            best = best.min(s);
                        }
                    }
                    out[y * wi + x] = match combine {
                        WarpCombine::Average => sum / (n_dirs as f32),
                        WarpCombine::Max | WarpCombine::Min => best,
                        WarpCombine::Chain => unreachable!(),
                    };
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BevelMode {
    FastBlur,
    #[default]
    Round,
    Angular,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BevelSmooth {
    #[default]
    None,
    Uniform,
    NonUniform,
}

fn edt_1d_f64(f: &[f64], v: &mut [usize], z: &mut [f64], d: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let fq = f[q];
        if fq.is_infinite() {
            continue;
        }
        let mut s = ((fq + (q * q) as f64) - (f[v[k]] + (v[k] * v[k]) as f64))
            / (2.0 * (q as f64 - v[k] as f64));
        while s <= z[k] {
            k -= 1;
            s = ((fq + (q * q) as f64) - (f[v[k]] + (v[k] * v[k]) as f64))
                / (2.0 * (q as f64 - v[k] as f64));
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    let mut k = 0usize;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let dx = q as f64 - v[k] as f64;
        d[q] = dx * dx + f[v[k]];
    }
}

fn euclidean_distance_to_mask(mask: &[bool], target_val: bool, w: usize, h: usize) -> Vec<f32> {
    let total = w * h;
    let inf = 1e20f64;
    let mut grid = vec![inf; total];
    let mut any_seed = false;
    for (i, &m) in mask.iter().take(total).enumerate() {
        if m == target_val {
            grid[i] = 0.0;
            any_seed = true;
        }
    }
    if !any_seed {
        return vec![1e6; total];
    }
    let len = w.max(h);
    let mut f = vec![0.0f64; len];
    let mut d = vec![0.0f64; len];
    let mut v = vec![0usize; len];
    let mut z = vec![0.0f64; len + 1];

    for x in 0..w {
        for y in 0..h {
            f[y] = grid[y * w + x];
        }
        edt_1d_f64(&f[..h], &mut v, &mut z, &mut d[..h]);
        for y in 0..h {
            grid[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        let row = &grid[y * w..y * w + w];
        f[..w].copy_from_slice(row);
        edt_1d_f64(&f[..w], &mut v, &mut z, &mut d[..w]);
        for x in 0..w {
            grid[y * w + x] = d[x].sqrt();
        }
    }
    grid.into_iter().map(|v| v as f32).collect()
}

fn chessboard_distance_to_mask(mask: &[bool], target_val: bool, w: usize, h: usize) -> Vec<f32> {
    let total = w * h;
    let max_d = (w + h) as u32 + 4;
    let mut dist = vec![max_d; total];
    for (i, &m) in mask.iter().take(total).enumerate() {
        if m == target_val {
            dist[i] = 0;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut d = dist[i];
            if x > 0 {
                d = d.min(dist[i - 1] + 1);
            }
            if y > 0 {
                d = d.min(dist[i - w] + 1);
                if x > 0 {
                    d = d.min(dist[i - w - 1] + 1);
                }
                if x + 1 < w {
                    d = d.min(dist[i - w + 1] + 1);
                }
            }
            dist[i] = d;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            let mut d = dist[i];
            if x + 1 < w {
                d = d.min(dist[i + 1] + 1);
            }
            if y + 1 < h {
                d = d.min(dist[i + w] + 1);
                if x > 0 {
                    d = d.min(dist[i + w - 1] + 1);
                }
                if x + 1 < w {
                    d = d.min(dist[i + w + 1] + 1);
                }
            }
            dist[i] = d;
        }
    }
    dist.into_iter().map(|d| d as f32).collect()
}

/// Mask bevel supporting `FastBlur`, exact Euclidean `Round`, and Chebyshev `Angular`,
/// plus optional uniform / non-uniform post-smoothing.
pub fn bevel_f32(
    src: &[f32],
    w: u32,
    h: u32,
    distance: f32,
    mode: BevelMode,
    smooth: BevelSmooth,
) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if src.len() < total || distance.abs() < 1e-6 {
        return src.to_vec();
    }
    let reach = distance.abs().max(1.0);

    let mut sharp = match mode {
        BevelMode::FastBlur => {
            let blurred = blur_f32(&src[..total], None, w, h, reach.round() as usize);
            (0..total)
                .map(|i| {
                    let o = src[i];
                    let b = blurred[i];
                    let s = o.signum();
                    if s == 0.0 {
                        0.0
                    } else {
                        (s * o.abs().min((2.0 * b * s - o.abs()).max(0.0))).clamp(0.0, 1.0)
                    }
                })
                .collect::<Vec<f32>>()
        }
        BevelMode::Round | BevelMode::Angular => {
            let mask: Vec<bool> = src[..total].iter().map(|&v| v >= 0.5).collect();
            let (d_out, d_in) = if matches!(mode, BevelMode::Round) {
                (
                    euclidean_distance_to_mask(&mask, true, wi, hi),
                    euclidean_distance_to_mask(&mask, false, wi, hi),
                )
            } else {
                (
                    chessboard_distance_to_mask(&mask, true, wi, hi),
                    chessboard_distance_to_mask(&mask, false, wi, hi),
                )
            };
            let signed_in = distance < 0.0;
            (0..total)
                .map(|i| {
                    let val = src[i];
                    let inside = mask[i];
                    if signed_in {
                        if !inside {
                            0.0
                        } else {
                            let edge = (d_in[i] - 0.5).max(0.0);
                            let slope = (edge / reach).clamp(0.0, 1.0);
                            (val * slope).clamp(0.0, 1.0)
                        }
                    } else if inside {
                        val.clamp(0.0, 1.0)
                    } else {
                        let edge = (d_out[i] - 0.5).max(0.0);
                        let slope = 1.0 - (edge / reach).clamp(0.0, 1.0);
                        val.max(slope).clamp(0.0, 1.0)
                    }
                })
                .collect()
        }
    };

    if !matches!(smooth, BevelSmooth::None) {
        let sr = (reach * 0.35).round().max(1.0) as usize;
        let blurred = blur_f32(&sharp, None, w, h, sr);
        match smooth {
            BevelSmooth::None => {}
            BevelSmooth::Uniform => sharp = blurred,
            BevelSmooth::NonUniform => {
                for i in 0..total {
                    sharp[i] = (sharp[i] + (blurred[i] - sharp[i]) * sharp[i]).clamp(0.0, 1.0);
                }
            }
        }
    }
    sharp
}

/// Histogram Scan mask contrast/position remapping matching TextureCraft `histogram_scan.rs`.
pub fn histogram_scan_f32(input: &[f32], position: f32, contrast: f32) -> Vec<f32> {
    if position <= 0.0 {
        return vec![0.0; input.len()];
    }
    if position >= 1.0 {
        return vec![1.0; input.len()];
    }
    let width = 1.0 - contrast.clamp(0.0, 1.0);
    let low = (1.0 - position) * (1.0 + width) - width;
    input
        .iter()
        .map(|&v| {
            if width <= 1e-6 {
                if v >= low {
                    1.0
                } else {
                    0.0
                }
            } else {
                ((v - low) / width).clamp(0.0, 1.0)
            }
        })
        .collect()
}

/// Standard HSL conversion helpers + OKLCh perceptual adjustment on linear RGB `[r, g, b, a]` slices.
pub fn hsl_adjust_rgba(
    rgba: &mut [[f32; 4]],
    hue: f32,
    sat: f32,
    light: f32,
    perceptive: bool,
) {
    if perceptive {
        for px in rgba.iter_mut() {
            let adj = perceptive_hsl_adjust([px[0], px[1], px[2]], hue, sat, light);
            px[0] = adj[0];
            px[1] = adj[1];
            px[2] = adj[2];
        }
        return;
    }

    let h_shift = hue.rem_euclid(1.0);
    for px in rgba.iter_mut() {
        let r = px[0].clamp(0.0, 1.0);
        let g = px[1].clamp(0.0, 1.0);
        let b = px[2].clamp(0.0, 1.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = 0.5 * (max + min);
        let d = max - min;
        let (mut h, mut s) = if d < 1e-6 {
            (0.0f32, 0.0f32)
        } else {
            let s0 = if l > 0.5 {
                d / (2.0 - max - min)
            } else {
                d / (max + min).max(1e-6)
            };
            let h0 = if (max - r).abs() < 1e-6 {
                ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
            } else if (max - g).abs() < 1e-6 {
                ((b - r) / d + 2.0) / 6.0
            } else {
                ((r - g) / d + 4.0) / 6.0
            };
            (h0, s0)
        };
        h = (h + h_shift).rem_euclid(1.0);
        s = shift_unit(s, sat).clamp(0.0, 1.0);
        let l2 = shift_unit(l, light).clamp(0.0, 1.0);
        let q = if l2 < 0.5 {
            l2 * (1.0 + s)
        } else {
            l2 + s - l2 * s
        };
        let p = 2.0 * l2 - q;
        let hue_to_rgb = |t0: f32| -> f32 {
            let t = t0.rem_euclid(1.0);
            if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            }
        };
        if s < 1e-6 {
            px[0] = l2;
            px[1] = l2;
            px[2] = l2;
        } else {
            px[0] = hue_to_rgb(h + 1.0 / 3.0).clamp(0.0, 1.0);
            px[1] = hue_to_rgb(h).clamp(0.0, 1.0);
            px[2] = hue_to_rgb(h - 1.0 / 3.0).clamp(0.0, 1.0);
        }
    }
}
