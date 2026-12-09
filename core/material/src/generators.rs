//! Procedural wear/weathering generators, 5 projection modes, 3-pass separable box blur,
//! and Felzenszwalb-Huttenlocher Euclidean UV border distance transform (`generators.rs`).
//!
//! Adapted from TextureCraft `crates/compose/src/{wear.rs, sections.rs, uv_border_distance.rs, dripping_rust.rs}`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors).
//! Pure CPU, deterministic, WASM-safe, domain-agnostic.

use crate::image_buf::smoothstep;
use crate::noise3d::{fbm_3d, worley_3d};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// 17 domain-agnostic procedural & geometry-driven mask generators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneratorKind {
    Curvature,
    AmbientOcclusion,
    Position,
    WorldNormal,
    Cavity,
    EdgeWear,
    Dirt,
    Dust,
    Grime,
    Rust,
    Moss,
    Scratches,
    Streaks,
    Drip,
    UvBorderDistance,
    Noise,
    ThinAreas,
}

impl GeneratorKind {
    pub const ALL: [GeneratorKind; 17] = [
        GeneratorKind::Curvature,
        GeneratorKind::AmbientOcclusion,
        GeneratorKind::Position,
        GeneratorKind::WorldNormal,
        GeneratorKind::Cavity,
        GeneratorKind::EdgeWear,
        GeneratorKind::Dirt,
        GeneratorKind::Dust,
        GeneratorKind::Grime,
        GeneratorKind::Rust,
        GeneratorKind::Moss,
        GeneratorKind::Scratches,
        GeneratorKind::Streaks,
        GeneratorKind::Drip,
        GeneratorKind::UvBorderDistance,
        GeneratorKind::Noise,
        GeneratorKind::ThinAreas,
    ];
}

/// 5 spatial coordinate projection modes for procedural generators and fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionKind {
    Uv,
    #[default]
    Triplanar,
    Planar,
    Spherical,
    Cylindrical,
}

impl ProjectionKind {
    pub const ALL: [ProjectionKind; 5] = [
        ProjectionKind::Uv,
        ProjectionKind::Triplanar,
        ProjectionKind::Planar,
        ProjectionKind::Spherical,
        ProjectionKind::Cylindrical,
    ];
}

/// Evaluates a scalar 2D/3D procedural `sampler(x, y, z)` through any of the 5 projection modes.
pub fn sample_projection(
    kind: ProjectionKind,
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    scale: f32,
    sharpness: f32,
    sampler: impl Fn([f32; 3]) -> f32,
) -> f32 {
    let s = scale.max(1e-4);
    match kind {
        ProjectionKind::Uv => sampler([uv[0] * s, uv[1] * s, 0.0]),
        ProjectionKind::Planar => sampler([pos[0] * s, pos[2] * s, pos[1] * s * 0.25]),
        ProjectionKind::Triplanar => {
            let mut wx = normal[0].abs().powf(sharpness.max(0.5));
            let mut wy = normal[1].abs().powf(sharpness.max(0.5));
            let mut wz = normal[2].abs().powf(sharpness.max(0.5));
            let sum = (wx + wy + wz).max(1e-6);
            wx /= sum;
            wy /= sum;
            wz /= sum;
            let px = sampler([pos[2] * s, pos[1] * s, 0.13]);
            let py = sampler([pos[0] * s, pos[2] * s, 0.47]);
            let pz = sampler([pos[0] * s, pos[1] * s, 0.89]);
            px * wx + py * wy + pz * wz
        }
        ProjectionKind::Spherical => {
            let r = (pos[0] * pos[0] + pos[1] * pos[1] + pos[2] * pos[2])
                .sqrt()
                .max(1e-6);
            let u = 0.5 + pos[2].atan2(pos[0]) / (2.0 * PI);
            let v = (pos[1] / r).clamp(-1.0, 1.0).acos() / PI;
            sampler([u * s, v * s, r * 0.1])
        }
        ProjectionKind::Cylindrical => {
            let u = 0.5 + pos[2].atan2(pos[0]) / (2.0 * PI);
            sampler([u * s, pos[1] * s, 0.0])
        }
    }
}

/// Configurable parameters for procedural wear and mask generators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WearParams {
    #[serde(default = "def_half")]
    pub level: f32,
    #[serde(default = "def_softness")]
    pub softness: f32,
    #[serde(default = "def_half")]
    pub balance: f32,
    #[serde(default = "def_contrast")]
    pub contrast: f32,
    #[serde(default = "def_noise_amt")]
    pub noise_amount: f32,
    #[serde(default = "def_noise_scale")]
    pub noise_scale: f32,
    #[serde(default = "def_half")]
    pub ao_occlude: f32,
    #[serde(default = "def_one")]
    pub curvature_weight: f32,
    #[serde(default = "def_half")]
    pub edges_occlude: f32,
    #[serde(default = "def_up")]
    pub direction: [f32; 3],
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "def_seed")]
    pub seed: u32,
    #[serde(default)]
    pub projection: ProjectionKind,
}

fn def_half() -> f32 {
    0.5
}
fn def_softness() -> f32 {
    0.2
}
fn def_contrast() -> f32 {
    0.5
}
fn def_noise_amt() -> f32 {
    0.35
}
fn def_noise_scale() -> f32 {
    6.0
}
fn def_one() -> f32 {
    1.0
}
fn def_up() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}
fn def_seed() -> u32 {
    17
}

impl Default for WearParams {
    fn default() -> Self {
        Self {
            level: 0.5,
            softness: 0.2,
            balance: 0.5,
            contrast: 0.5,
            noise_amount: 0.35,
            noise_scale: 6.0,
            ao_occlude: 0.5,
            curvature_weight: 1.0,
            edges_occlude: 0.5,
            direction: [0.0, 0.0, 1.0],
            invert: false,
            seed: 17,
            projection: ProjectionKind::Triplanar,
        }
    }
}

/// Per-texel geometry inputs passed to [`evaluate_generator`].
#[derive(Debug, Clone, Copy)]
pub struct WearInputs {
    pub curvature: f32,
    pub blurred_curvature: f32,
    pub ao: f32,
    pub thickness: f32,
    pub position: [f32; 3],
    pub world_normal: [f32; 3],
    pub uv: [f32; 2],
    pub uv_border_dist: f32,
    pub drip_field: f32,
}

impl Default for WearInputs {
    fn default() -> Self {
        Self {
            curvature: 0.5,
            blurred_curvature: 0.5,
            ao: 1.0,
            thickness: 1.0,
            position: [0.5, 0.5, 0.5],
            world_normal: [0.0, 0.0, 1.0],
            uv: [0.5, 0.5],
            uv_border_dist: 0.0,
            drip_field: 0.0,
        }
    }
}

#[inline]
fn contrast_balance(v: f32, balance: f32, contrast: f32) -> f32 {
    let p = 25.0f32.powf(2.0 * (1.0 - balance.clamp(0.0, 1.0)) - 1.0);
    let b = v.clamp(0.0, 1.0).powf(p);
    let slope = 1.0 + contrast.clamp(0.0, 1.0) * 6.0;
    ((b - 0.5) * slope + 0.5).clamp(0.0, 1.0)
}

#[inline]
fn open_area(occlusion: f32, occlude_weight: f32, (offset, gain, width): (f32, f32, f32)) -> f32 {
    let default_occlude = 0.5;
    let fully_open = -width * 0.5;
    let cut_off = if occlude_weight < default_occlude && offset < fully_open {
        fully_open + (offset + gain * default_occlude - fully_open) * occlude_weight / default_occlude
    } else {
        offset + gain * occlude_weight
    };
    ((occlusion - cut_off) / width + 0.5).clamp(0.0, 1.0)
}

/// Evaluates one of the 16 procedural generators into `[0.0, 1.0]`.
pub fn evaluate_generator(kind: GeneratorKind, params: &WearParams, inputs: &WearInputs) -> f32 {
    let dir_len = (params.direction[0] * params.direction[0]
        + params.direction[1] * params.direction[1]
        + params.direction[2] * params.direction[2])
        .sqrt()
        .max(1e-6);
    let dir = [
        params.direction[0] / dir_len,
        params.direction[1] / dir_len,
        params.direction[2] / dir_len,
    ];
    let wn = inputs.world_normal;
    let pos = inputs.position;
    let grunge = sample_projection(
        params.projection,
        pos,
        wn,
        inputs.uv,
        params.noise_scale,
        4.0,
        |p| fbm_3d(1, p[0], p[1], p[2], 4, params.seed),
    ) * 2.0
        - 1.0;
    let signed_c = (inputs.curvature - 0.5) * 2.0;
    let signed_bc = (inputs.blurred_curvature - 0.5) * 2.0;

    let raw = match kind {
        GeneratorKind::Curvature => contrast_balance(inputs.curvature, params.balance, params.contrast),
        GeneratorKind::AmbientOcclusion => {
            let val = (inputs.ao + params.noise_amount * 0.25 * grunge).clamp(0.0, 1.0);
            let leveled = smoothstep(
                (params.level - params.softness).clamp(0.0, 0.99),
                (params.level + params.softness).clamp(0.01, 1.0),
                val,
            );
            contrast_balance(leveled, params.balance, params.contrast)
        }
        GeneratorKind::Position => {
            let proj = (((pos[0] - 0.5) * dir[0]
                + (pos[1] - 0.5) * dir[1]
                + (pos[2] - 0.5) * dir[2])
                + 0.5
                + params.noise_amount * 0.25 * grunge)
                .clamp(0.0, 1.0);
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness).clamp(0.01, 1.0),
                proj,
            )
        }
        GeneratorKind::WorldNormal => {
            let d = (wn[0] * dir[0] + wn[1] * dir[1] + wn[2] * dir[2]) * 0.5 + 0.5;
            let val = (d + params.noise_amount * 0.25 * grunge).clamp(0.0, 1.0);
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness).clamp(0.01, 1.0),
                val,
            )
        }
        GeneratorKind::Cavity => {
            let conc = ((-signed_c).max(0.0) * 0.65 + (1.0 - inputs.ao) * 0.65).clamp(0.0, 1.0);
            smoothstep(
                (params.level - params.softness).clamp(0.0, 0.99),
                (params.level + params.softness).clamp(0.01, 1.0),
                conc,
            )
        }
        GeneratorKind::EdgeWear => {
            let edges = 0.5 * (signed_c + signed_bc) * params.curvature_weight;
            let open = open_area(inputs.ao, params.ao_occlude, (-0.779, 2.244, 0.935));
            let g = params.noise_amount.clamp(0.0, 1.0);
            let sig = edges * open * (1.0 + 0.031 * g) - 0.009 * g
                + 0.057 * g.powf(0.731) * grunge;
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.02).clamp(0.01, 1.0),
                (sig * 1.4).clamp(0.0, 1.0),
            )
        }
        GeneratorKind::Dirt => {
            let g = params.noise_amount.clamp(0.0, 1.0);
            let sig = 0.486 * (0.869 - inputs.ao)
                - params.edges_occlude * 0.817 * signed_bc.max(0.0)
                + 0.203 * (-signed_bc).max(0.0)
                + 0.241 * g
                + 0.0895 * g * grunge;
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.05).clamp(0.01, 1.0),
                sig.clamp(0.0, 1.0),
            )
        }
        GeneratorKind::Dust => {
            let top = (wn[0] * dir[0] + wn[1] * dir[1] + wn[2] * dir[2]).clamp(0.0, 1.0);
            let clouds = sample_projection(
                params.projection,
                pos,
                wn,
                inputs.uv,
                params.noise_scale * 0.8,
                3.0,
                |p| fbm_3d(1, p[0], p[1], p[2], 4, params.seed.wrapping_add(31)),
            );
            let base = top * (1.0 - params.noise_amount * (1.0 - clouds));
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.02).clamp(0.01, 1.0),
                base,
            )
        }
        GeneratorKind::Grime => {
            let n0 = 0.5 + 0.5 * grunge;
            let mix_g = n0 * 0.65 + (1.0 - inputs.ao) * 0.35;
            contrast_balance(mix_g, params.balance, params.contrast)
        }
        GeneratorKind::Rust => {
            let base = 0.315
                + 3.19 * (0.849 - inputs.ao).max(0.0).powf(2.38)
                + 0.19 * params.noise_amount * grunge;
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.05).clamp(0.01, 1.0),
                base.clamp(0.0, 1.0),
            )
        }
        GeneratorKind::Moss => {
            let top = ((wn[0] * dir[0] + wn[1] * dir[1] + wn[2] * dir[2]) * 0.5 + 0.5)
                .clamp(0.0, 1.0);
            let cells = sample_projection(
                params.projection,
                pos,
                wn,
                inputs.uv,
                params.noise_scale * 1.6,
                4.0,
                |p| {
                    let (f1, f2_f1, _) =
                        worley_3d(p[0], p[1], p[2], 1.0, params.seed.wrapping_add(73));
                    (1.0 - f1 * 0.7 - f2_f1 * 0.3).clamp(0.0, 1.0)
                },
            );
            let sig = top * (0.35 + 0.65 * cells) * (0.65 + 0.35 * (1.0 - inputs.ao));
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.05).clamp(0.01, 1.0),
                sig.clamp(0.0, 1.0),
            )
        }
        GeneratorKind::Scratches => {
            let s = params.noise_scale.max(1.0);
            let mut acc = 0.0f32;
            for band in 0..3u32 {
                let ang = (band as f32) * 1.047 + (params.seed % 19) as f32 * 0.21;
                let (sn, cs) = ang.sin_cos();
                let rx = pos[0] * cs - pos[2] * sn + inputs.uv[0] * 0.5;
                let ry = pos[0] * sn + pos[2] * cs + pos[1] * 0.7;
                let f = fbm_3d(
                    1,
                    rx * s * 3.5,
                    ry * s * 0.45,
                    band as f32 * 3.1,
                    3,
                    params.seed.wrapping_add(band * 101),
                );
                let line = smoothstep(0.68, 0.82, f);
                acc = acc.max(line);
            }
            (acc * (0.6 + 0.4 * params.noise_amount)).clamp(0.0, 1.0)
        }
        GeneratorKind::Streaks => {
            let s = params.noise_scale.max(1.0);
            let f = sample_projection(
                params.projection,
                [pos[0] * 2.5, pos[1] * 2.5, pos[2] * 0.22],
                wn,
                [inputs.uv[0] * 2.5, inputs.uv[1] * 0.22],
                s,
                4.0,
                |p| fbm_3d(1, p[0], p[1], p[2], 4, params.seed.wrapping_add(211)),
            );
            let combined = (f * 0.7 + inputs.drip_field * 0.3 + params.noise_amount * 0.15 * grunge)
                .clamp(0.0, 1.0);
            let leveled = smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.04).clamp(0.01, 1.0),
                combined,
            );
            contrast_balance(leveled, params.balance, params.contrast)
        }
        GeneratorKind::Drip => {
            let combined = (inputs.drip_field + params.noise_amount * 0.2 * grunge).clamp(0.0, 1.0);
            smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.04).clamp(0.01, 1.0),
                combined,
            )
        }
        GeneratorKind::UvBorderDistance => {
            contrast_balance(inputs.uv_border_dist, params.balance, params.contrast)
        }
        GeneratorKind::Noise => contrast_balance(0.5 + 0.5 * grunge, params.balance, params.contrast),
        GeneratorKind::ThinAreas => {
            let thin = ((1.0 - inputs.thickness) + params.noise_amount * 0.2 * grunge).clamp(0.0, 1.0);
            let leveled = smoothstep(
                (1.0 - params.level - params.softness).clamp(0.0, 0.99),
                (1.0 - params.level + params.softness + 0.04).clamp(0.01, 1.0),
                thin,
            );
            contrast_balance(leveled, params.balance, params.contrast)
        }
    };

    if params.invert {
        1.0 - raw
    } else {
        raw
    }
}

/// 1D squared Euclidean distance transform in-place (Felzenszwalb & Huttenlocher lower parabola envelope).
/// `line` must start with `0.0` at covered/background border seeds and `f32::INFINITY` elsewhere.
pub fn squared_distance_line(line: &mut [f32]) {
    let length = line.len();
    let input = line.to_vec();
    let finite: Vec<usize> = (0..length).filter(|&i| input[i].is_finite()).collect();
    if finite.is_empty() {
        return;
    }
    let intersection = |a: usize, b: usize| -> f32 {
        ((input[b] + (b * b) as f32) - (input[a] + (a * a) as f32)) / (2.0 * (b as f32 - a as f32))
    };
    let mut vertices: Vec<usize> = Vec::with_capacity(finite.len());
    let mut boundaries: Vec<f32> = Vec::with_capacity(finite.len() + 1);
    for &idx in &finite {
        while let (Some(&last), Some(&start)) = (vertices.last(), boundaries.last()) {
            if intersection(last, idx) <= start {
                vertices.pop();
                boundaries.pop();
            } else {
                break;
            }
        }
        let start = vertices
            .last()
            .map_or(f32::NEG_INFINITY, |&last| intersection(last, idx));
        vertices.push(idx);
        boundaries.push(start);
    }

    let mut current = 0usize;
    for (idx, value) in line.iter_mut().enumerate() {
        while boundaries
            .get(current + 1)
            .is_some_and(|next| *next < idx as f32)
        {
            current += 1;
        }
        let vertex = vertices[current];
        let offset = idx as f32 - vertex as f32;
        *value = offset * offset + input[vertex];
    }
}

/// Computes normalized `[0..1]` Euclidean distance inward from UV island borders using
/// Felzenszwalb-Huttenlocher exact EDT (`O(W * H)`). Returns `1.0` on island borders and `0.0` beyond `reach_uv`.
pub fn compute_uv_border_distance(
    covered: &[bool],
    width: u32,
    height: u32,
    reach_uv: f32,
) -> Vec<f32> {
    let w = width as usize;
    let h = height as usize;
    let total = w * h;
    if w == 0 || h == 0 || covered.len() < total {
        return vec![0.0; total];
    }
    let pw = w + 2;
    let ph = h + 2;
    let mut field = vec![0.0f32; pw * ph];
    for r in 0..h {
        for c in 0..w {
            if covered[r * w + c] {
                field[(r + 1) * pw + (c + 1)] = f32::INFINITY;
            }
        }
    }
    for r in 0..ph {
        squared_distance_line(&mut field[r * pw..(r + 1) * pw]);
    }
    let mut col = vec![0.0f32; ph];
    for c in 0..pw {
        for r in 0..ph {
            col[r] = field[r * pw + c];
        }
        squared_distance_line(&mut col);
        for r in 0..ph {
            field[r * pw + c] = col[r];
        }
    }
    let reach_px = (reach_uv.clamp(0.01, 1.0) * (w.min(h) as f32)).max(1.0);
    let mut out = vec![0.0f32; total];
    for r in 0..h {
        for c in 0..w {
            let idx = r * w + c;
            if covered[idx] {
                let d = field[(r + 1) * pw + (c + 1)].sqrt();
                out[idx] = (1.0 - d / reach_px).clamp(0.0, 1.0);
            }
        }
    }
    out
}

/// Separable `O(W * H)` 3-pass sliding-window box blur approximating a Gaussian filter of radius `radius`.
pub fn box_blur_scalar_3pass(values: &mut [f32], width: usize, height: usize, radius: usize) {
    if width == 0 || height == 0 || radius == 0 || values.len() < width * height {
        return;
    }
    let mut tmp = vec![0.0f32; width * height];
    let mut row_pref = vec![0.0f64; width + 1];
    let mut col_pref = vec![0.0f64; height + 1];
    for _ in 0..3 {
        // Horizontal O(W) pass via row prefix sum
        for y in 0..height {
            let row = y * width;
            row_pref[0] = 0.0;
            for x in 0..width {
                row_pref[x + 1] = row_pref[x] + values[row + x] as f64;
            }
            for x in 0..width {
                let x0 = x.saturating_sub(radius);
                let x1 = (x + radius).min(width - 1);
                let sum = row_pref[x1 + 1] - row_pref[x0];
                let cnt = (x1 - x0 + 1) as f64;
                tmp[row + x] = (sum / cnt) as f32;
            }
        }
        // Vertical O(H) pass via column prefix sum
        for x in 0..width {
            col_pref[0] = 0.0;
            for y in 0..height {
                col_pref[y + 1] = col_pref[y] + tmp[y * width + x] as f64;
            }
            for y in 0..height {
                let y0 = y.saturating_sub(radius);
                let y1 = (y + radius).min(height - 1);
                let sum = col_pref[y1 + 1] - col_pref[y0];
                let cnt = (y1 - y0 + 1) as f64;
                values[y * width + x] = (sum / cnt) as f32;
            }
        }
    }
}

/// Synthesizes a downward gravitational drip/streak field seeded from occluded/high texels along UV V+.
pub fn compute_dripping_field(
    ao: &[f32],
    covered: &[bool],
    width: usize,
    height: usize,
    length_frac: f32,
) -> Vec<f32> {
    let total = width * height;
    if width == 0 || height == 0 || ao.len() < total || covered.len() < total {
        return vec![0.0; total];
    }
    let steps = ((height as f32 * length_frac.clamp(0.02, 0.5)).round() as usize).clamp(2, height);
    let mut out = vec![0.0f32; total];
    for x in 0..width {
        let mut carry = 0.0f32;
        let decay = 1.0 - 1.0 / steps as f32;
        for y in 0..height {
            let idx = y * width + x;
            if !covered[idx] {
                carry = 0.0;
                continue;
            }
            let src = ((0.85 - ao[idx]) * 3.0).clamp(0.0, 1.0);
            carry = (carry * decay).max(src);
            out[idx] = carry;
        }
    }
    box_blur_scalar_3pass(&mut out, width, height, (width / 64).max(1));
    out
}
