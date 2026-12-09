//! Micro-detail curvature (DoG/Sobel), 16-dir horizon micro-AO, multi-radius `CurvatureSizes` pyramid,
//! and Amanatides-Woo DDA 3D cross-seam padding (`micro_detail.rs`).
//!
//! Adapted from TextureCraft `crates/compose/src/{micro_detail/mod.rs, curvature_sizes.rs, seam_padding.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0).
//! Pure CPU, deterministic, `#![forbid(unsafe_code)]`, Edition 2021 / MSRV 1.82, WASM-safe.

use crate::image_buf::DilationMap;
use geometry::core::enhanced::uv_gbuffer::{UvGBuffer, UvIslandPartition, UvSeamEdge, NO_TRI};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicroCurvatureType {
    #[default]
    Standard,
    Sobel,
    Smooth,
}

#[inline]
fn wrap_idx(i: isize, len: usize) -> usize {
    i.rem_euclid(len as isize) as usize
}

fn sobel_xy_wrapped(buf: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let n = w * h;
    let mut sx = vec![0.0f32; n];
    let mut sy = vec![0.0f32; n];
    if w == 0 || h == 0 || buf.len() < n {
        return (sx, sy);
    }
    let at = |x: isize, y: isize| buf[wrap_idx(y, h) * w + wrap_idx(x, w)];
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let ul = at(xi - 1, yi - 1);
            let u = at(xi, yi - 1);
            let ur = at(xi + 1, yi - 1);
            let l = at(xi - 1, yi);
            let r = at(xi + 1, yi);
            let ll = at(xi - 1, yi + 1);
            let d = at(xi, yi + 1);
            let lr = at(xi + 1, yi + 1);
            let i = y * w + x;
            sx[i] = (ur + 2.0 * r + lr - ul - 2.0 * l - ll) * 0.125;
            sy[i] = (ll + 2.0 * d + lr - ul - 2.0 * u - ur) * 0.125;
        }
    }
    (sx, sy)
}

fn box_blur_wrapped_1d(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let k = (2 * radius + 1) as f32;
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut sum = 0.0f32;
        for ox in -(radius as isize)..=(radius as isize) {
            sum += row[wrap_idx(ox, w)];
        }
        for x in 0..w {
            tmp[y * w + x] = sum / k;
            let add_x = wrap_idx(x as isize + radius as isize + 1, w);
            let sub_x = wrap_idx(x as isize - radius as isize, w);
            sum += row[add_x] - row[sub_x];
        }
    }
    let mut out = vec![0.0f32; w * h];
    for x in 0..w {
        let mut sum = 0.0f32;
        for oy in -(radius as isize)..=(radius as isize) {
            sum += tmp[wrap_idx(oy, h) * w + x];
        }
        for y in 0..h {
            out[y * w + x] = sum / k;
            let add_y = wrap_idx(y as isize + radius as isize + 1, h);
            let sub_y = wrap_idx(y as isize - radius as isize, h);
            sum += tmp[add_y * w + x] - tmp[sub_y * w + x];
        }
    }
    out
}

fn gaussian_wrapped(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.2 || w == 0 || h == 0 {
        return src.to_vec();
    }
    if sigma < 2.0 {
        let r = (sigma * 3.0).ceil() as isize;
        let mut weights = Vec::with_capacity((2 * r + 1) as usize);
        let mut wsum = 0.0f32;
        for k in -r..=r {
            let wt = (-0.5 * ((k as f32) / sigma).powi(2)).exp();
            weights.push(wt);
            wsum += wt;
        }
        for wt in &mut weights {
            *wt /= wsum;
        }
        let mut tmp = vec![0.0f32; w * h];
        for y in 0..h {
            let row = &src[y * w..(y + 1) * w];
            for x in 0..w {
                let mut acc = 0.0f32;
                for (wi, &wt) in weights.iter().enumerate() {
                    let ox = wi as isize - r;
                    acc += row[wrap_idx(x as isize + ox, w)] * wt;
                }
                tmp[y * w + x] = acc;
            }
        }
        let mut out = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0f32;
                for (wi, &wt) in weights.iter().enumerate() {
                    let oy = wi as isize - r;
                    acc += tmp[wrap_idx(y as isize + oy, h) * w + x] * wt;
                }
                out[y * w + x] = acc;
            }
        }
        out
    } else {
        let r = (((1.0 + 4.0 * sigma * sigma).sqrt() - 1.0) * 0.5)
            .round()
            .max(1.0) as usize;
        let b1 = box_blur_wrapped_1d(src, w, h, r);
        let b2 = box_blur_wrapped_1d(&b1, w, h, r);
        box_blur_wrapped_1d(&b2, w, h, r)
    }
}

/// Evaluates TextureCraft micro-detail curvature deviation centered at `0.0` (clamped output in `[-1.0, 1.0]`).
pub fn micro_curvature(
    height: Option<&[f32]>,
    normal_xy: Option<&[[f32; 2]]>,
    w: u32,
    h: u32,
    kind: MicroCurvatureType,
    height_intensity: f32,
    curvature_intensity: f32,
) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    let texel_scale = (wi as f32) / 2048.0;
    let (offset, height_gain, normal_gain) = match kind {
        MicroCurvatureType::Standard => (0.00876f32, 12.36f32, 9.49f32),
        MicroCurvatureType::Sobel => (0.0, 5.72, 4.46),
        MicroCurvatureType::Smooth => (-0.00332, 0.969, 34.2),
    };

    let mut out = vec![offset; total];
    if let Some(ht) = height {
        if ht.len() >= total && height_intensity.abs() > 1e-6 {
            match kind {
                MicroCurvatureType::Standard | MicroCurvatureType::Sobel => {
                    let (sx, sy) = sobel_xy_wrapped(ht, wi, hi);
                    let strength = 5.9 * height_intensity * texel_scale;
                    let mut nx = vec![0.0f32; total];
                    let mut ny = vec![0.0f32; total];
                    for i in 0..total {
                        let tx = -strength * sx[i];
                        let ty = -strength * sy[i];
                        let len = (tx * tx + ty * ty + 1.0).sqrt();
                        nx[i] = tx / len;
                        ny[i] = ty / len;
                    }
                    let (dx, _) = sobel_xy_wrapped(&nx, wi, hi);
                    let (_, dy) = sobel_xy_wrapped(&ny, wi, hi);
                    let gain = height_gain * texel_scale;
                    for i in 0..total {
                        out[i] += (dx[i] + dy[i]) * gain;
                    }
                }
                MicroCurvatureType::Smooth => {
                    const SMOOTH_SIGMAS: [f32; 7] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
                    let mut dog_sum = vec![0.0f32; total];
                    for &s in &SMOOTH_SIGMAS {
                        let blurred = gaussian_wrapped(ht, wi, hi, s * texel_scale);
                        for i in 0..total {
                            dog_sum[i] += ht[i] - blurred[i];
                        }
                    }
                    let inv = (height_intensity * height_gain) / (SMOOTH_SIGMAS.len() as f32);
                    for i in 0..total {
                        out[i] += dog_sum[i] * inv;
                    }
                }
            }
        }
    }

    if let Some(nxy) = normal_xy {
        if nxy.len() >= total && curvature_intensity.abs() > 1e-6 {
            let nx: Vec<f32> = nxy[..total].iter().map(|v| v[0]).collect();
            let ny: Vec<f32> = nxy[..total].iter().map(|v| v[1]).collect();
            let (dx, _) = sobel_xy_wrapped(&nx, wi, hi);
            let (_, dy) = sobel_xy_wrapped(&ny, wi, hi);
            let gain = curvature_intensity * normal_gain * texel_scale;
            for i in 0..total {
                out[i] += (dx[i] + dy[i]) * gain;
            }
        }
    }

    for v in &mut out {
        *v = v.clamp(-1.0, 1.0);
    }
    out
}

#[inline]
fn horizon_sin(s: f32) -> f32 {
    s / (1.0 + s * s).sqrt()
}

/// 16-direction × up to 16-step screen/height-field horizon micro-AO returning `[0.0, 1.0]`.
pub fn micro_occlusion_factor(
    height: &[f32],
    w: u32,
    h: u32,
    ao_radius: f32,
    ao_depth: f32,
) -> Vec<f32> {
    let wi = w.max(1) as usize;
    let hi = h.max(1) as usize;
    let total = wi * hi;
    if height.len() < total {
        return vec![1.0; total];
    }
    let tile_scale = (wi as f32) / 1024.0;
    let radius_1k = 47.675 * ao_radius.max(0.0).powf(1.663);
    if radius_1k < 2.0 {
        return vec![1.0; total];
    }
    let radius = (radius_1k * tile_scale).round().max(1.0);
    if radius < 1.0 {
        return vec![1.0; total];
    }
    let depth = 1473.8 * ao_depth.max(0.0).powf(1.0654) * tile_scale;
    let step_count = (radius as usize).min(16);
    let mut dists = Vec::with_capacity(step_count);
    if radius <= 16.0 {
        for s in 1..=(radius as usize) {
            dists.push(s as f32);
        }
    } else {
        for s in 0..16 {
            let t = (s as f32) / 15.0;
            dists.push(1.0 + t * (radius - 1.0));
        }
    }

    let mut dirs = [(0.0f32, 0.0f32); 16];
    for (i, slot) in dirs.iter_mut().enumerate() {
        let ang = (i as f32) * TAU / 16.0;
        *slot = (ang.cos(), ang.sin());
    }

    let at = |x: isize, y: isize| -> f32 {
        height[wrap_idx(y, hi) * wi + wrap_idx(x, wi)]
    };

    let mut out = vec![1.0f32; total];
    for y in 0..hi {
        let yi = y as isize;
        for x in 0..wi {
            let xi = x as isize;
            let hc = at(xi, yi);
            let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
            let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
            let mut occ_sum = 0.0f32;
            for &(dx, dy) in &dirs {
                let tangent = gx * dx + gy * dy;
                let sin_t = horizon_sin(tangent * depth);
                let mut max_s = f32::NEG_INFINITY;
                for &dist in &dists {
                    let sx = (x as f32 + dx * dist).round() as isize;
                    let sy = (y as f32 + dy * dist).round() as isize;
                    let slope = (at(sx, sy) - hc) / dist;
                    if slope > max_s {
                        max_s = slope;
                    }
                }
                let sin_h = horizon_sin(max_s * depth);
                occ_sum += (sin_h - sin_t).max(0.0);
            }
            out[y * wi + x] = (1.0 - 0.3232 * occ_sum / 16.0).clamp(0.0, 1.0);
        }
    }
    out
}

/// 8-radius normalized curvature mip pyramid (`1, 2, 4, 8, 16, 32, 64, 128` px at 2K).
#[derive(Debug, Clone)]
pub struct CurvatureSizes {
    pub width: u32,
    pub height: u32,
    pub levels: Vec<CurvatureLevel>,
}

#[derive(Debug, Clone)]
pub struct CurvatureLevel {
    pub width: u32,
    pub height: u32,
    pub radius_px: f32,
    pub data: Vec<i16>,
}

pub const CURVATURE_LEVEL_RADII: [f32; 8] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0];
pub const BROAD_WEIGHTS: [f32; 7] = [1.0, 0.85, 0.7, 0.55, 0.4, 0.25, 0.15];
pub const EDGE_WEIGHTS: [f32; 7] = [1.0, 0.8, 0.5, 0.25, 0.1, 0.0, 0.0];
const DEVIATION_SCALE: f32 = (i16::MAX as f32) * 2.0;

#[inline]
fn window_inside(len: usize, idx: usize, r: usize) -> usize {
    let lo = idx.saturating_sub(r);
    let hi = (idx + r).min(len - 1);
    hi - lo + 1
}

fn box_blur_edge_normalized(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut cur = src.to_vec();
    let mut tmp = vec![0.0f32; w * h];
    let mut next = vec![0.0f32; w * h];
    for _pass in 0..3 {
        for y in 0..h {
            let row = &cur[y * w..(y + 1) * w];
            for x in 0..w {
                let lo = x.saturating_sub(radius);
                let hi = (x + radius).min(w - 1);
                let mut sum = 0.0f32;
                for &v in &row[lo..=hi] {
                    sum += v;
                }
                let norm = window_inside(w, x, radius) as f32;
                tmp[y * w + x] = sum / norm.max(1.0);
            }
        }
        for x in 0..w {
            for y in 0..h {
                let lo = y.saturating_sub(radius);
                let hi = (y + radius).min(h - 1);
                let mut sum = 0.0f32;
                for yy in lo..=hi {
                    sum += tmp[yy * w + x];
                }
                let norm = window_inside(h, y, radius) as f32;
                next[y * w + x] = sum / norm.max(1.0);
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

impl CurvatureSizes {
    /// Builds the 8-radius coarsened `i16` curvature deviation pyramid from `[0.0, 1.0]` curvature.
    pub fn build(curvature: &[f32], covered: &[bool], width: u32, height: u32) -> Self {
        let wi = width.max(1) as usize;
        let hi = height.max(1) as usize;
        let total = wi * hi;
        let mut base = vec![0.0f32; total];
        if curvature.len() >= total {
            let dmap = if covered.len() >= total {
                Some(DilationMap::new(covered, width.max(1), height.max(1), None))
            } else {
                None
            };
            for i in 0..total {
                let src_i = dmap
                    .as_ref()
                    .and_then(|d| {
                        let s = d.src[i];
                        if s != DilationMap::NONE {
                            Some(s as usize)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(i);
                base[i] = curvature[src_i] - 0.5;
            }
        }

        let mut levels = Vec::with_capacity(CURVATURE_LEVEL_RADII.len());
        let scale = (wi as f32) / 2048.0;
        for &size in &CURVATURE_LEVEL_RADII {
            let radius = (size * scale).round().max(1.0);
            let blurred = box_blur_edge_normalized(&base, wi, hi, radius as usize);
            let step = ((radius * 0.5) as u32).max(1).next_power_of_two() as usize;
            let lw = (wi + step - 1) / step;
            let lh = (hi + step - 1) / step;
            let mut data = Vec::with_capacity(lw * lh);
            for ly in 0..lh {
                let sy = (ly * step).min(hi - 1);
                for lx in 0..lw {
                    let sx = (lx * step).min(wi - 1);
                    let dev = (blurred[sy * wi + sx] * DEVIATION_SCALE)
                        .round()
                        .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                    data.push(dev);
                }
            }
            levels.push(CurvatureLevel {
                width: lw as u32,
                height: lh as u32,
                radius_px: radius,
                data,
            });
        }

        Self {
            width: width.max(1),
            height: height.max(1),
            levels,
        }
    }

    /// Bilinearly samples deviation (`[-0.5, 0.5]`) at full-res pixel `(x, y)` on pyramid `level`.
    pub fn sample_level(&self, level: usize, x: f32, y: f32) -> f32 {
        let Some(lvl) = self.levels.get(level) else {
            return 0.0;
        };
        if lvl.data.is_empty() {
            return 0.0;
        }
        let u = (x / (self.width.max(1) as f32)) * (lvl.width as f32) - 0.5;
        let v = (y / (self.height.max(1) as f32)) * (lvl.height as f32) - 0.5;
        let x0 = (u.floor() as isize).clamp(0, lvl.width as isize - 1) as usize;
        let y0 = (v.floor() as isize).clamp(0, lvl.height as isize - 1) as usize;
        let x1 = (x0 + 1).min(lvl.width as usize - 1);
        let y1 = (y0 + 1).min(lvl.height as usize - 1);
        let fx = (u - (u.floor())).clamp(0.0, 1.0);
        let fy = (v - (v.floor())).clamp(0.0, 1.0);
        let lw = lvl.width as usize;
        let s00 = lvl.data[y0 * lw + x0] as f32 / DEVIATION_SCALE;
        let s10 = lvl.data[y0 * lw + x1] as f32 / DEVIATION_SCALE;
        let s01 = lvl.data[y1 * lw + x0] as f32 / DEVIATION_SCALE;
        let s11 = lvl.data[y1 * lw + x1] as f32 / DEVIATION_SCALE;
        let top = s00 + (s10 - s00) * fx;
        let bot = s01 + (s11 - s01) * fx;
        top + (bot - top) * fy
    }

    /// Weighted multi-scale curvature value normalized back around `0.5` (`[0.0, 1.0]`).
    pub fn sample_weighted(&self, x: f32, y: f32, weights: &[f32]) -> f32 {
        let mut sum = 0.0f32;
        let mut wsum = 0.0f32;
        for (i, &w) in weights.iter().enumerate() {
            if w > 0.0 && i < self.levels.len() {
                sum += self.sample_level(i, x, y) * w;
                wsum += w;
            }
        }
        if wsum > 1e-6 {
            (0.5 + sum / wsum).clamp(0.0, 1.0)
        } else {
            0.5
        }
    }
}

/// Precomputed 3D seam-crossing padding table (`gutter_idx -> far_island_covered_idx`).
#[derive(Debug, Clone, Default)]
pub struct SeamPadMap {
    pub width: u32,
    pub height: u32,
    /// Pairs `(gutter_texel_idx, source_texel_idx_on_far_island)`.
    pub pairs: Vec<(usize, usize)>,
}

impl SeamPadMap {
    /// Copies covered texels across UV seams into opposite exterior gutters for scalar maps.
    pub fn apply_scalar(&self, buf: &mut [f32]) {
        for &(dst, src) in &self.pairs {
            if dst < buf.len() && src < buf.len() {
                buf[dst] = buf[src];
            }
        }
    }

    /// Copies covered texels across UV seams into opposite exterior gutters for RGBA8 maps (RGB+A).
    pub fn apply_rgba(&self, rgba: &mut [u8]) {
        for &(dst, src) in &self.pairs {
            if dst * 4 + 3 < rgba.len() && src * 4 + 3 < rgba.len() {
                for c in 0..4 {
                    rgba[dst * 4 + c] = rgba[src * 4 + c];
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TexelEdge {
    start: [f32; 2],
    end: [f32; 2],
    inward: [f32; 2],
    len: f32,
}

fn make_texel_edge(uv0: [f32; 2], uv1: [f32; 2], interior: [f32; 2], wf: f32, hf: f32) -> Option<TexelEdge> {
    let s = [uv0[0] * wf, uv0[1] * hf];
    let e = [uv1[0] * wf, uv1[1] * hf];
    let ex = e[0] - s[0];
    let ey = e[1] - s[1];
    let len = ex.hypot(ey);
    if len < 1e-4 {
        return None;
    }
    let nx = -ey / len;
    let ny = ex / len;
    let ix = interior[0] * wf - 0.5 * (s[0] + e[0]);
    let iy = interior[1] * hf - 0.5 * (s[1] + e[1]);
    let sign = if nx * ix + ny * iy >= 0.0 { 1.0 } else { -1.0 };
    Some(TexelEdge {
        start: s,
        end: e,
        inward: [nx * sign, ny * sign],
        len,
    })
}

/// Amanatides-Woo 2D grid DDA traversal verifying every traversed texel stays inside `far_island`.
fn follows_island(
    from: [f32; 2],
    to: [f32; 2],
    far_island: u32,
    w: usize,
    h: usize,
    gbuf: &UvGBuffer,
    islands: &UvIslandPartition,
) -> bool {
    let tx_of = |fx: f32, fy: f32| -> Option<(isize, isize)> {
        let px = fx.floor() as isize;
        let py = fy.floor() as isize;
        if px < 0 || py < 0 || px >= w as isize || py >= h as isize {
            None
        } else {
            Some((px, py))
        }
    };
    let on_island = |px: isize, py: isize| -> bool {
        if px < 0 || py < 0 || px >= w as isize || py >= h as isize {
            return false;
        }
        let idx = (py as usize) * w + (px as usize);
        if !gbuf.covered[idx] || gbuf.tri[idx] == NO_TRI {
            return false;
        }
        islands
            .tri_island
            .get(gbuf.tri[idx] as usize)
            .copied()
            == Some(far_island)
    };

    let Some((mut cx, mut cy)) = tx_of(from[0], from[1]) else {
        return false;
    };
    let Some((gx, gy)) = tx_of(to[0], to[1]) else {
        return false;
    };
    if !on_island(cx, cy) || !on_island(gx, gy) {
        return false;
    }

    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let step_x: isize = if dx > 0.0 { 1 } else if dx < 0.0 { -1 } else { 0 };
    let step_y: isize = if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
    let t_delta_x = if dx.abs() > 1e-6 { (1.0 / dx).abs() } else { f32::INFINITY };
    let t_delta_y = if dy.abs() > 1e-6 { (1.0 / dy).abs() } else { f32::INFINITY };
    let mut t_max_x = if dx > 0.0 {
        ((cx as f32 + 1.0) - from[0]) * t_delta_x
    } else if dx < 0.0 {
        (from[0] - cx as f32) * t_delta_x
    } else {
        f32::INFINITY
    };
    let mut t_max_y = if dy > 0.0 {
        ((cy as f32 + 1.0) - from[1]) * t_delta_y
    } else if dy < 0.0 {
        (from[1] - cy as f32) * t_delta_y
    } else {
        f32::INFINITY
    };

    let max_steps = ((gx - cx).abs() + (gy - cy).abs() + 2) as usize;
    for _ in 0..max_steps {
        if cx == gx && cy == gy {
            return true;
        }
        if t_max_x < t_max_y {
            t_max_x += t_delta_x;
            cx += step_x;
        } else {
            t_max_y += t_delta_y;
            cy += step_y;
        }
        if !on_island(cx, cy) {
            return false;
        }
    }
    cx == gx && cy == gy
}

/// Builds a 3D seam-crossing gutter padding map (`SEAM_REACH = 32` at 2048px, min 4px scaled cleanly).
pub fn build_cross_seams(
    seams: &[UvSeamEdge],
    islands: &UvIslandPartition,
    gbuf: &UvGBuffer,
    dmap: &DilationMap,
) -> SeamPadMap {
    let w = gbuf.width as usize;
    let h = gbuf.height as usize;
    let total = w * h;
    if w == 0 || h == 0 || seams.is_empty() || dmap.src.len() < total {
        return SeamPadMap {
            width: gbuf.width,
            height: gbuf.height,
            pairs: Vec::new(),
        };
    }

    let wf = gbuf.width as f32;
    let hf = gbuf.height as f32;
    let side = gbuf.width.max(gbuf.height);
    let reach = ((32 * side) / 2048).max(4).min(side / 2).max(1) as f32;
    let mut best_dist = vec![f32::INFINITY; total];
    let mut best_src = vec![usize::MAX; total];

    for seam in seams {
        let Some(ia) = islands.tri_island.get(seam.a_tri).copied() else {
            continue;
        };
        let Some(ib) = islands.tri_island.get(seam.b_tri).copied() else {
            continue;
        };
        let Some(ea) = make_texel_edge(seam.a_uv[0], seam.a_uv[1], seam.interior_a, wf, hf) else {
            continue;
        };
        let Some(eb) = make_texel_edge(seam.b_uv[0], seam.b_uv[1], seam.interior_b, wf, hf) else {
            continue;
        };

        for (near_edge, far_edge, near_island, far_island) in
            [(ea, eb, ia, ib), (eb, ea, ib, ia)]
        {
            let ex = near_edge.end[0] - near_edge.start[0];
            let ey = near_edge.end[1] - near_edge.start[1];
            let min_x = (near_edge.start[0].min(near_edge.end[0]) - reach).floor().max(0.0) as usize;
            let max_x = (near_edge.start[0].max(near_edge.end[0]) + reach)
                .ceil()
                .min(wf - 1.0) as usize;
            let min_y = (near_edge.start[1].min(near_edge.end[1]) - reach).floor().max(0.0) as usize;
            let max_y = (near_edge.start[1].max(near_edge.end[1]) + reach)
                .ceil()
                .min(hf - 1.0) as usize;

            for py in min_y..=max_y {
                let cy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let idx = py * w + px;
                    if gbuf.covered[idx] {
                        continue;
                    }
                    let flat_src = dmap.src[idx];
                    if flat_src == DilationMap::NONE {
                        continue;
                    }
                    let fs = flat_src as usize;
                    if gbuf.tri.get(fs).copied().unwrap_or(NO_TRI) == NO_TRI {
                        continue;
                    }
                    if islands.tri_island.get(gbuf.tri[fs] as usize).copied() != Some(near_island)
                    {
                        continue;
                    }
                    let cx = px as f32 + 0.5;
                    let sx = (fs % w) as isize;
                    let sy = (fs / w) as isize;
                    let cheb = ((sx - px as isize).abs().max((sy - py as isize).abs())) as f32;

                    let vx = cx - near_edge.start[0];
                    let vy = cy - near_edge.start[1];
                    let along = (vx * ex + vy * ey) / (near_edge.len * near_edge.len);
                    if !(0.0..=1.0).contains(&along) {
                        continue;
                    }
                    let inward_signed = vx * near_edge.inward[0] + vy * near_edge.inward[1];
                    let outside = -inward_signed;
                    if outside <= 0.0 || outside > reach || cheb + 1.0 < outside {
                        continue;
                    }
                    if outside >= best_dist[idx] {
                        continue;
                    }

                    let far_bx = far_edge.start[0] + (far_edge.end[0] - far_edge.start[0]) * along;
                    let far_by = far_edge.start[1] + (far_edge.end[1] - far_edge.start[1]) * along;
                    let start_pt = [
                        far_bx + far_edge.inward[0] * 0.5,
                        far_by + far_edge.inward[1] * 0.5,
                    ];
                    let step = outside.max(0.5);
                    let target_pt = [
                        far_bx + far_edge.inward[0] * step,
                        far_by + far_edge.inward[1] * step,
                    ];
                    if follows_island(start_pt, target_pt, far_island, w, h, gbuf, islands) {
                        let tx = (target_pt[0].floor() as usize).min(w - 1);
                        let ty = (target_pt[1].floor() as usize).min(h - 1);
                        best_dist[idx] = outside;
                        best_src[idx] = ty * w + tx;
                    }
                }
            }
        }
    }

    let mut pairs = Vec::new();
    for (idx, &src) in best_src.iter().enumerate() {
        if src != usize::MAX {
            pairs.push((idx, src));
        }
    }
    SeamPadMap {
        width: gbuf.width,
        height: gbuf.height,
        pairs,
    }
}
