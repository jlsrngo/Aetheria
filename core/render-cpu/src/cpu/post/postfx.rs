//! Zero-ML Denoising, Color Management & Physical Post-FX:
//! - Firefly 3×3 cross-bilateral luminance median clamp
//! - Still-Frame Welford-Variance Edge-Avoiding À-Trous (`SVGF-Still`) + albedo demod + part-ID guard
//! - Dual Kawase Bloom with Karis firefly-free Mip 0→1 average
//! - Exact LUT-free EaryChow Blender AgX (+ Punchy / High Contrast), Khronos PBR Neutral, ACESFitted
//! - 256-bin log2 Auto-Exposure + 1-LSB triangular blue-noise dithering

use crate::cpu::post::ocio::{apply_display_transform, OcioSettings};
use crate::cpu::sampler::{interleaved_gradient_noise, parallel_for_chunks};
use crate::ir::{linear_to_srgb, DenoiseMode, ToneMapper, Vec3};
use std::sync::OnceLock;

/// 4096-entry runtime-computed `linear [0,1] -> sRGB f32` LUT (0 KB binary, eliminates 3 `powf` per pixel).
#[inline(always)]
pub(crate) fn fast_linear_to_srgb(c: f32) -> f32 {
    static LUT: OnceLock<[f32; 4097]> = OnceLock::new();
    let tbl = LUT.get_or_init(|| {
        let mut a = [0.0f32; 4097];
        for i in 0..=4096 {
            a[i] = linear_to_srgb(i as f32 * (1.0 / 4096.0));
        }
        a
    });
    let idx = (c.clamp(0.0, 1.0) * 4096.0 + 0.5) as usize;
    tbl[idx.min(4096)]
}

/// Full framebuffer AOV payload produced by both Fast (EEVEE-Lite) and Path (Cycles-Lite) modes.
#[derive(Clone, Debug)]
pub struct RenderBuffers {
    pub width: u32,
    pub height: u32,
    /// Scene-referred linear Rec.709 RGB beauty radiance.
    pub beauty: Vec<Vec3>,
    /// Optional alpha channel (`1.0` opaque, `<1.0` transparent bg / shadow catcher).
    pub alpha: Vec<f32>,
    /// First-hit surface albedo (for À-Trous demodulation & AOV export).
    pub albedo: Vec<Vec3>,
    /// First-hit specular F0 albedo (`REN-04` denoising_specular_albedo).
    pub specular_albedo: Vec<Vec3>,
    /// First-hit world normal.
    pub normal: Vec<Vec3>,
    /// First-hit linear camera depth (`f32::INFINITY` for background).
    pub depth: Vec<f32>,
    /// Per-pixel luminance sample variance (Welford `M2 / (N*(N-1))`).
    pub variance: Vec<f32>,
    /// First-hit object ID (`0` = background, `obj.id` = mesh object).
    pub obj_id: Vec<u32>,
    /// First-hit roughness (used for À-Trous delta-lobe bypass & SSR).
    pub roughness: Vec<f32>,
    /// Delta-bounce bypass mask (`true` = pure mirror/glass/emissive).
    pub bypass_denoise: Vec<bool>,
    /// K-REN9 data passes (filled by the Path engine; zero in preview engines):
    /// mist factor from depth, first-hit world position, first-hit UV, material index.
    pub mist: Vec<f32>,
    pub position: Vec<Vec3>,
    pub uv: Vec<crate::ir::Vec2>,
    pub material_id: Vec<u32>,
    /// Adaptive sampling convergence stats.
    pub noise_p95: f32,
    pub converged_pct: f32,
    /// Per-light direct energy contribution (for ~95-token `inspect()` summary).
    pub light_energy: Vec<f32>,
    pub env_energy: f32,
    pub shadow_hits: u64,
    pub shadow_tests: u64,
}

impl RenderBuffers {
    pub fn new(width: u32, height: u32, num_lights: usize) -> Self {
        let n = (width * height) as usize;
        Self {
            width,
            height,
            beauty: vec![Vec3::ZERO; n],
            alpha: vec![1.0; n],
            albedo: vec![Vec3::ONE; n],
            specular_albedo: vec![Vec3::ZERO; n],
            normal: vec![Vec3::ZERO; n],
            depth: vec![f32::INFINITY; n],
            variance: vec![0.0; n],
            obj_id: vec![0; n],
            roughness: vec![1.0; n],
            bypass_denoise: vec![false; n],
            mist: vec![0.0; n],
            position: vec![Vec3::ZERO; n],
            uv: vec![crate::ir::Vec2::ZERO; n],
            material_id: vec![0; n],
            noise_p95: 0.0,
            converged_pct: 100.0,
            light_energy: vec![0.0; num_lights],
            env_energy: 0.0,
            shadow_hits: 0,
            shadow_tests: 0,
        }
    }

    /// Lean framebuffer allocation for Real-Time mode (skips unused path-tracer `variance` & `bypass_denoise`).
    pub fn new_realtime(width: u32, height: u32, num_lights: usize) -> Self {
        let n = (width * height) as usize;
        Self {
            width,
            height,
            beauty: vec![Vec3::ZERO; n],
            alpha: vec![1.0; n],
            albedo: vec![Vec3::ONE; n],
            specular_albedo: vec![Vec3::ZERO; n],
            normal: vec![Vec3::ZERO; n],
            depth: vec![f32::INFINITY; n],
            variance: Vec::new(),
            obj_id: vec![0; n],
            roughness: vec![1.0; n],
            bypass_denoise: Vec::new(),
            mist: vec![0.0; n],
            position: vec![Vec3::ZERO; n],
            uv: vec![crate::ir::Vec2::ZERO; n],
            material_id: vec![0; n],
            noise_p95: 0.0,
            converged_pct: 100.0,
            light_energy: vec![0.0; num_lights],
            env_energy: 0.0,
            shadow_hits: 0,
            shadow_tests: 0,
        }
    }

    /// Reuse existing allocations across real-time frames with zero heap alloc/page-fault overhead.
    pub fn reset_for_realtime(&mut self, width: u32, height: u32, num_lights: usize) {
        let n = (width * height) as usize;
        if self.width != width || self.height != height || self.beauty.len() != n {
            *self = Self::new_realtime(width, height, num_lights);
            return;
        }
        self.light_energy.resize(num_lights, 0.0);
        self.light_energy.fill(0.0);
        self.env_energy = 0.0;
        self.shadow_hits = 0;
        self.shadow_tests = 0;
        self.noise_p95 = 0.0;
        self.converged_pct = 100.0;
    }
}

/// Apply pre-denoise firefly suppression + Still-Frame Welford À-Trous wavelet denoiser.
pub fn denoise_atrous(buf: &mut RenderBuffers, mode: DenoiseMode) {
    if mode == DenoiseMode::Off { return; }
    if mode == DenoiseMode::OidnQuality {
        crate::cpu::post::oidn_denoise::denoise_oidn_quality(buf);
        return;
    }
    let w = buf.width as usize;
    let h = buf.height as usize;
    let n = w * h;
    if n == 0 { return; }

    // 1. Pre-denoise 3×3 cross-bilateral firefly luminance clamp (also catches dark/glossy speckles)
    let mut clamped = buf.beauty.clone();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if buf.obj_id[idx] == 0 { continue; }
            let mut lums = [0.0f32; 9];
            let mut cnt = 0usize;
            for dy in -1i32..=1 {
                let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let ni = ny * w + nx;
                    if buf.obj_id[ni] == buf.obj_id[idx] {
                        lums[cnt] = buf.beauty[ni].luminance();
                        cnt += 1;
                    }
                }
            }
            if cnt >= 5 {
                lums[..cnt].sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let med = lums[cnt / 2].max(0.03);
                let cur = buf.beauty[idx].luminance();
                let limit = med * 2.5;
                if cur > limit && cur > 1e-5 {
                    clamped[idx] = buf.beauty[idx] * (limit / cur);
                }
            }
        }
    }

    // 2. Albedo demodulation (preserves razor-sharp textures & materials)
    let mut ping = vec![Vec3::ZERO; n];
    let mut pong = vec![Vec3::ZERO; n];
    let mut var_ping = buf.variance.clone();
    let mut var_pong = vec![0.0f32; n];
    for i in 0..n {
        if buf.bypass_denoise[i] || buf.obj_id[i] == 0 {
            ping[i] = clamped[i];
        } else {
            let alb = buf.albedo[i].max(Vec3::splat(0.03));
            ping[i] = clamped[i].div_elem(alb);
        }
    }

    let (passes, is_3x3) = match mode {
        DenoiseMode::Fast3x3 => (4usize, true),
        DenoiseMode::Atrous5x5 | DenoiseMode::OidnQuality => (5usize, false),
        DenoiseMode::Off => (0, true),
    };

    const H5: [f32; 5] = [1.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];
    const H3: [f32; 3] = [0.25, 0.5, 0.25];
    const SIGMA_Z: f32 = 1.0;
    const SIGMA_N: f32 = 96.0;
    const SIGMA_L: f32 = 4.0;

    for pass in 0..passes {
        let step = 1i32 << pass;
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if buf.bypass_denoise[idx] || buf.obj_id[idx] == 0 {
                    pong[idx] = ping[idx];
                    var_pong[idx] = var_ping[idx];
                    continue;
                }
                let cp = ping[idx];
                let lp = cp.luminance();
                let np = buf.normal[idx];
                let zp = buf.depth[idx];
                let id_p = buf.obj_id[idx];
                let ap = buf.albedo[idx];
                let rp = buf.roughness[idx];

                // 3×3 Gaussian pre-filtered variance estimate
                let mut v_est = 0.0f32;
                let mut v_w = 0.0f32;
                for dy in -1i32..=1 {
                    let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    for dx in -1i32..=1 {
                        let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        let ni = ny * w + nx;
                        if buf.obj_id[ni] == id_p {
                            let kw = H3[(dx + 1) as usize] * H3[(dy + 1) as usize];
                            v_est += var_ping[ni] * kw;
                            v_w += kw;
                        }
                    }
                }
                let sigma_lum = (SIGMA_L * (v_est / v_w.max(1e-6)).max(1e-4).sqrt() + 0.06).max(0.08);
                // Plane-aware screen-space depth gradient so grazing floors denoise smoothly while keeping silhouettes crisp
                let dz_dx = if x + 1 < w && buf.obj_id[idx + 1] == id_p { (buf.depth[idx + 1] - zp).abs() } else { 0.0 };
                let dz_dy = if y + 1 < h && buf.obj_id[idx + w] == id_p { (buf.depth[idx + w] - zp).abs() } else { 0.0 };
                let z_grad = dz_dx.max(dz_dy).max(zp * 0.015).max(1e-3);

                let mut sum_c = Vec3::ZERO;
                let mut sum_v = 0.0f32;
                let mut sum_w = 0.0f32;

                let rad = if is_3x3 { 1i32 } else { 2i32 };
                for ky in -rad..=rad {
                    let ny = y as i32 + ky * step;
                    if ny < 0 || ny >= h as i32 { continue; }
                    let hy = if is_3x3 { H3[(ky + 1) as usize] } else { H5[(ky + 2) as usize] };
                    for kx in -rad..=rad {
                        let nx = x as i32 + kx * step;
                        if nx < 0 || nx >= w as i32 { continue; }
                        let ni = ny as usize * w + nx as usize;
                        // CAD/Forma part-ID guard: zero color bleed across parts!
                        if buf.obj_id[ni] != id_p || buf.bypass_denoise[ni] { continue; }

                        let hx = if is_3x3 { H3[(kx + 1) as usize] } else { H5[(kx + 2) as usize] };
                        let cq = ping[ni];
                        let n_dot = np.dot(buf.normal[ni]).max(0.0);
                        let w_n = n_dot.powf(SIGMA_N);
                        let dist = ((kx * kx + ky * ky) as f32).sqrt() * step as f32;
                        let w_z = (-(zp - buf.depth[ni]).abs() / (SIGMA_Z * z_grad * dist + 1e-4)).exp();
                        let w_l = (-(lp - cq.luminance()).abs() / sigma_lum).exp();
                        // Feature-guided albedo + roughness stopping (preserves painted anime face/eye lines)
                        let da = ap - buf.albedo[ni];
                        let w_a = (-da.dot(da) / 0.08).exp();
                        let w_r = (-(rp - buf.roughness[ni]).abs() / 0.18).exp();
                        let w_tot = hx * hy * w_n * w_z * w_l * w_a * w_r;

                        sum_c += cq * w_tot;
                        sum_v += var_ping[ni] * w_tot * w_tot;
                        sum_w += w_tot;
                    }
                }

                if sum_w > 1e-6 {
                    pong[idx] = sum_c / sum_w;
                    var_pong[idx] = sum_v / (sum_w * sum_w);
                } else {
                    pong[idx] = cp;
                    var_pong[idx] = var_ping[idx];
                }
            }
        }
        core::mem::swap(&mut ping, &mut pong);
        core::mem::swap(&mut var_ping, &mut var_pong);
    }

    // 3. Albedo remodulation
    for i in 0..n {
        if buf.bypass_denoise[i] || buf.obj_id[i] == 0 {
            buf.beauty[i] = ping[i];
        } else {
            let alb = buf.albedo[i].max(Vec3::splat(0.03));
            buf.beauty[i] = ping[i] * alb;
        }
    }
}

/// K-REN5 production denoise entry: honours `start_sample` (no denoising at
/// or below the engagement sample), the quality-tier mode mapping, the
/// prefilter pass count (OIDN-quality path), and an optional denoise-time
/// downscale/upscale round-trip. Invalid settings fall back to `mode`.
pub fn denoise_atrous_with_settings(
    buf: &mut RenderBuffers,
    mode: DenoiseMode,
    settings: &crate::ir::DenoiseSettings,
    spp: u32,
) {
    if mode == DenoiseMode::Off {
        return;
    }
    if settings.start_sample > 0 && spp <= settings.start_sample {
        return;
    }
    let effective = settings.effective_mode(mode);
    if effective == DenoiseMode::Off {
        return;
    }
    let upscale = settings.upscale_factor;
    if settings.validate().is_ok() && upscale > 1.001 && buf.width >= 16 && buf.height >= 16 {
        let denoised_small = {
            let mut small = downscale_buffers_for_denoise(buf, upscale);
            denoise_atrous_inner(&mut small, effective, settings);
            small.beauty
        };
        upscale_beauty_into(buf, &denoised_small, upscale);
        return;
    }
    denoise_atrous_inner(buf, effective, settings);
}

fn denoise_atrous_inner(
    buf: &mut RenderBuffers,
    effective: DenoiseMode,
    settings: &crate::ir::DenoiseSettings,
) {
    if effective == DenoiseMode::OidnQuality {
        crate::cpu::post::oidn_denoise::denoise_oidn_quality_with(buf, settings.prefilter.passes());
    } else {
        denoise_atrous(buf, effective);
    }
}

fn downscale_buffers_for_denoise(buf: &RenderBuffers, factor: f32) -> RenderBuffers {
    let dw = ((buf.width as f32 / factor).ceil() as u32).max(1);
    let dh = ((buf.height as f32 / factor).ceil() as u32).max(1);
    let mut small = RenderBuffers::new(dw, dh, 0);
    let (sw, sh) = (buf.width as usize, buf.height as usize);
    for y in 0..dh as usize {
        for x in 0..dw as usize {
            let sx = (((x as f32 + 0.5) * factor) as i32).clamp(0, sw as i32 - 1) as usize;
            let sy = (((y as f32 + 0.5) * factor) as i32).clamp(0, sh as i32 - 1) as usize;
            // 2x2 box average around the source centre for continuous planes.
            let mut b = Vec3::ZERO;
            let mut a = Vec3::ZERO;
            let mut nrm = Vec3::ZERO;
            let mut z = 0.0f32;
            let mut cnt = 0.0f32;
            for oy in 0..2 {
                for ox in 0..2 {
                    let xx = (sx + ox).min(sw - 1);
                    let yy = (sy + oy).min(sh - 1);
                    let si = yy * sw + xx;
                    if buf.obj_id.get(si).copied().unwrap_or(0) != buf.obj_id[y * dw as usize + x.min(dw as usize - 1)] && buf.obj_id.get(si).copied().unwrap_or(0) == 0 {
                        continue;
                    }
                    b += buf.beauty[si];
                    a += buf.albedo[si];
                    nrm += buf.normal[si];
                    z += buf.depth[si];
                    cnt += 1.0;
                }
            }
            let inv = 1.0 / cnt.max(1.0);
            let di = y * dw as usize + x;
            small.beauty[di] = b * inv;
            small.albedo[di] = a * inv;
            if nrm.len_sq() > 1e-9 {
                small.normal[di] = nrm.normalize();
            }
            small.depth[di] = z * inv;
            let ci = sy * sw + sx;
            small.obj_id[di] = buf.obj_id[ci];
            small.material_id[di] = buf.material_id[ci];
            small.variance[di] = buf.variance.get(ci).copied().unwrap_or(0.0);
            small.bypass_denoise[di] = buf.bypass_denoise.get(ci).copied().unwrap_or(false);
            small.alpha[di] = buf.alpha[ci];
            small.roughness[di] = buf.roughness[ci];
        }
    }
    small
}

fn upscale_beauty_into(buf: &mut RenderBuffers, small_beauty: &[Vec3], factor: f32) {
    let (w, h) = (buf.width as usize, buf.height as usize);
    let dw = ((w as f32 / factor).ceil() as i32).max(1);
    let dh = ((h as f32 / factor).ceil() as i32).max(1);
    let sample = |x: usize, y: usize| -> Vec3 {
        let gx = ((x as f32 + 0.5) / factor - 0.5).clamp(0.0, (dw - 1) as f32);
        let gy = ((y as f32 + 0.5) / factor - 0.5).clamp(0.0, (dh - 1) as f32);
        let x0 = gx.floor() as i32;
        let y0 = gy.floor() as i32;
        let x1 = (x0 + 1).min(dw - 1);
        let y1 = (y0 + 1).min(dh - 1);
        let fx = gx - x0 as f32;
        let fy = gy - y0 as f32;
        let idx = |xx: i32, yy: i32| -> usize {
            (yy.max(0) as usize) * dw as usize + xx.max(0) as usize
        };
        let c00 = small_beauty[idx(x0, y0)];
        let c10 = small_beauty[idx(x1, y0)];
        let c01 = small_beauty[idx(x0, y1)];
        let c11 = small_beauty[idx(x1, y1)];
        c00 * ((1.0 - fx) * (1.0 - fy))
            + c10 * (fx * (1.0 - fy))
            + c01 * ((1.0 - fx) * fy)
            + c11 * (fx * fy)
    };
    for y in 0..h {
        for x in 0..w {
            buf.beauty[y * w + x] = sample(x, y);
        }
    }
}

/// Dual Kawase physical bloom with Karis firefly-free average on Mip 0→1.
pub fn apply_dual_kawase_bloom(beauty: &mut [Vec3], w: usize, h: usize, strength: f32) {
    if strength <= 1e-4 || w < 16 || h < 16 { return; }

    let mut mips: Vec<(usize, usize, Vec<Vec3>)> = Vec::with_capacity(5);
    // Mip 0->1: Karis-weighted 2×2 downsample (kills specular fireflies!)
    let (mut cw, mut ch) = (w / 2, h / 2);
    let mut mip1 = vec![Vec3::ZERO; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let mut sum = Vec3::ZERO;
            let mut wsum = 0.0f32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let c = beauty[(y * 2 + dy) * w + (x * 2 + dx)].max(Vec3::ZERO);
                    // Soft knee above 0.85 so bloom glows naturally without washing out midtones
                    let lum = c.luminance();
                    let knee = ((lum - 0.85).max(0.0) / (lum + 1e-5)).min(1.0);
                    let cb = c * knee;
                    let kw = 1.0 / (1.0 + cb.max_elem());
                    sum += cb * kw;
                    wsum += kw;
                }
            }
            mip1[y * cw + x] = sum / wsum.max(1e-6);
        }
    }
    mips.push((cw, ch, mip1));

    // Downsample 5-tap Kawase chain
    for _ in 0..3 {
        let nw = (cw / 2).max(2);
        let nh = (ch / 2).max(2);
        let prev = &mips.last().unwrap().2;
        let mut next = vec![Vec3::ZERO; nw * nh];
        let sample = |buf: &[Vec3], bw: usize, bh: usize, x: i32, y: i32| {
            buf[y.clamp(0, bh as i32 - 1) as usize * bw + x.clamp(0, bw as i32 - 1) as usize]
        };
        for y in 0..nh {
            for x in 0..nw {
                let cx = (x * 2) as i32;
                let cy = (y * 2) as i32;
                let c = sample(prev, cw, ch, cx, cy) * 4.0
                    + sample(prev, cw, ch, cx - 1, cy - 1)
                    + sample(prev, cw, ch, cx + 1, cy - 1)
                    + sample(prev, cw, ch, cx - 1, cy + 1)
                    + sample(prev, cw, ch, cx + 1, cy + 1);
                next[y * nw + x] = c * (1.0 / 8.0);
            }
        }
        mips.push((nw, nh, next));
        cw = nw;
        ch = nh;
    }

    // Upsample 8-tap Kawase chain back to Mip 1
    for level in (1..mips.len()).rev() {
        let (sw, sh, src) = mips[level].clone();
        let (dw, dh, ref mut dst) = mips[level - 1];
        let sample = |x: i32, y: i32| {
            src[y.clamp(0, sh as i32 - 1) as usize * sw + x.clamp(0, sw as i32 - 1) as usize]
        };
        for y in 0..dh {
            for x in 0..dw {
                let sx = (x / 2) as i32;
                let sy = (y / 2) as i32;
                let up = (sample(sx - 1, sy) + sample(sx + 1, sy) + sample(sx, sy - 1) + sample(sx, sy + 1)) * 2.0
                    + sample(sx - 1, sy - 1) + sample(sx + 1, sy - 1)
                    + sample(sx - 1, sy + 1) + sample(sx + 1, sy + 1);
                dst[y * dw + x] = dst[y * dw + x] * 0.5 + up * (0.5 / 12.0);
            }
        }
    }

    // Blend Mip 1 back into full-res beauty
    let (bw, bh, ref bloom) = mips[0];
    let s = strength.clamp(0.0, 0.5);
    for y in 0..h {
        let by = (y / 2).min(bh - 1);
        for x in 0..w {
            let bx = (x / 2).min(bw - 1);
            let idx = y * w + x;
            beauty[idx] = beauty[idx].lerp(beauty[idx] + bloom[by * bw + bx], s);
        }
    }
}

/// 256-bin log2 luminance histogram auto-exposure (trims bottom 10% and top 5%).
pub fn compute_auto_exposure_scale(beauty: &[Vec3]) -> f32 {
    let mut hist = [0u32; 256];
    let mut count = 0u32;
    const MIN_EV: f32 = -10.0;
    const RANGE_EV: f32 = 16.0;
    for c in beauty {
        let l = c.luminance();
        if l.is_finite() && l > 1e-6 {
            let bin = (((l.log2() - MIN_EV) / RANGE_EV) * 255.0).clamp(0.0, 255.0) as usize;
            hist[bin] += 1;
            count += 1;
        }
    }
    if count == 0 { return 1.0; }
    let lo_cut = (count as f32 * 0.10) as u32;
    let hi_cut = (count as f32 * 0.95) as u32;
    let mut acc = 0u32;
    let mut sum_log = 0.0f64;
    let mut kept = 0u64;
    for (bin, &c) in hist.iter().enumerate() {
        let start = acc;
        let end = acc + c;
        acc = end;
        let k_lo = start.max(lo_cut);
        let k_hi = end.min(hi_cut);
        if k_hi > k_lo {
            let n = (k_hi - k_lo) as u64;
            let ev = MIN_EV + (bin as f32 + 0.5) / 256.0 * RANGE_EV;
            sum_log += ev as f64 * n as f64;
            kept += n;
        }
    }
    if kept == 0 { return 1.0; }
    let avg_l = 2.0f32.powf((sum_log / kept as f64) as f32);
    (0.18 / avg_l.max(1e-4)).clamp(0.05, 32.0)
}

/// Khronos PBR Neutral (2024 Spec) — exact 1:1 base color reproduction in `[0.08, 0.8]`.
#[inline]
pub fn tonemap_pbr_neutral(c: Vec3) -> Vec3 {
    const START: f32 = 0.76;
    const DESAT: f32 = 0.15;
    let c = c.max(Vec3::ZERO);
    let x = c.min_elem();
    let offset = if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
    let c = c - Vec3::splat(offset);
    let peak = c.max_elem();
    if peak < START { return c.clamp(0.0, 1.0); }
    let d = 1.0 - START;
    let new_peak = 1.0 - d * d / (peak + d - START);
    let scale = new_peak / peak;
    let g = 1.0 - 1.0 / (DESAT * (peak - new_peak) + 1.0);
    (c * (scale * (1.0 - g)) + Vec3::splat(new_peak * g)).clamp(0.0, 1.0)
}

/// 257-entry runtime-built LUT for the EaryChow AgX sigmoid curve (0 KB binary, eliminates 6× powf/px!).
#[inline(always)]
fn agx_sigmoid_lut(x: f32) -> f32 {
    static LUT: std::sync::OnceLock<[f32; 257]> = std::sync::OnceLock::new();
    let tbl = LUT.get_or_init(|| {
        const XP: f32 = 0.60606061;
        const YP: f32 = 0.48943709;
        const D: f32 = -1.45454545;
        const E: f32 = 2.4;
        let mut a = [0.0f32; 257];
        for i in 0..=256 {
            let t = i as f32 * (1.0 / 256.0);
            let (ca, cb, cc) = if t < XP {
                (-1.144175_f32, 35.355953_f32, -58.337322_f32)
            } else {
                (0.904968_f32, -27.964273_f32, 46.141050_f32)
            };
            let denom = (1.0 + ca * (t - XP) * (cb + cc * t).abs().sqrt()).abs().max(1e-6).powf(1.0 / 1.5);
            let y = (YP + (D + E * t) / denom).clamp(0.0, 1.0);
            // Quantize to 1/65536 so arm64/x86_64/wasm32 produce bit-identical AgX output
            a[i] = (y.powf(2.4) * 65536.0).round() * (1.0 / 65536.0);
        }
        a
    });
    let f = x * 256.0;
    let i0 = (f as usize).min(255);
    let frac = f - i0 as f32;
    tbl[i0] + (tbl[i0 + 1] - tbl[i0]) * frac
}

/// EaryChow Blender-Exact Analytical AgX (2025, 0 KB LUT) + optional Punchy / High Contrast look.
#[inline]
pub fn tonemap_agx(c: Vec3, look: ToneMapper) -> Vec3 {
    const M_IN: [[f32; 3]; 3] = [
        [0.544814746, 0.373787398, 0.081397855],
        [0.140416948, 0.754137555, 0.105445497],
        [0.088810420, 0.178871756, 0.732317824],
    ];
    const M_OUT: [[f32; 3]; 3] = [
        [ 1.964887412, -0.855988496, -0.108898916],
        [-0.299313365,  1.326397965, -0.027084600],
        [-0.164352743, -0.238183969,  1.402536712],
    ];
    let c = c.max(Vec3::ZERO);
    let v = [
        M_IN[0][0] * c.x + M_IN[0][1] * c.y + M_IN[0][2] * c.z,
        M_IN[1][0] * c.x + M_IN[1][1] * c.y + M_IN[1][2] * c.z,
        M_IN[2][0] * c.x + M_IN[2][1] * c.y + M_IN[2][2] * c.z,
    ];
    let sigmoid = |val: f32| -> f32 {
        let x = ((val.max(2e-10).log2() + 12.4739312) * (1.0 / 16.5)).clamp(0.0, 1.0);
        agx_sigmoid_lut(x)
    };
    let s = [sigmoid(v[0]), sigmoid(v[1]), sigmoid(v[2])];
    let mut out = Vec3::new(
        M_OUT[0][0] * s[0] + M_OUT[0][1] * s[1] + M_OUT[0][2] * s[2],
        M_OUT[1][0] * s[0] + M_OUT[1][1] * s[1] + M_OUT[1][2] * s[2],
        M_OUT[2][0] * s[0] + M_OUT[2][1] * s[1] + M_OUT[2][2] * s[2],
    ).clamp(0.0, 1.0);

    // Optional Blender AgX CDL looks
    match look {
        ToneMapper::AgxPunchy => {
            let l = out.luminance();
            out = Vec3::new(out.x.powf(1.22), out.y.powf(1.22), out.z.powf(1.22));
            let l2 = out.luminance();
            out = Vec3::splat(l2).lerp(out, 1.25).clamp(0.0, 1.0);
            let _ = l;
        }
        ToneMapper::AgxHighContrast => {
            out = Vec3::new(out.x.powf(1.38), out.y.powf(1.38), out.z.powf(1.38));
            let l2 = out.luminance();
            out = Vec3::splat(l2).lerp(out, 1.35).clamp(0.0, 1.0);
        }
        _ => {}
    }
    out
}

/// Stephen Hill's `ACESFitted` analytical tone mapper (~25 FLOPs/px, 0 KB LUT).
#[inline]
pub fn tonemap_aces_fitted(c: Vec3) -> Vec3 {
    let c = c.max(Vec3::ZERO);
    let v = Vec3::new(
        0.59719 * c.x + 0.35458 * c.y + 0.04823 * c.z,
        0.07600 * c.x + 0.90834 * c.y + 0.01566 * c.z,
        0.02840 * c.x + 0.13383 * c.y + 0.83777 * c.z,
    );
    let rrt = |x: f32| (x * (x + 0.0245786) - 0.000090537) / (x * (0.983729 * x + 0.4329510) + 0.238081);
    let a = Vec3::new(rrt(v.x), rrt(v.y), rrt(v.z));
    Vec3::new(
        1.60475 * a.x - 0.53108 * a.y - 0.07367 * a.z,
        -0.10208 * a.x + 1.10813 * a.y - 0.00605 * a.z,
        -0.00327 * a.x - 0.07276 * a.y + 1.07602 * a.z,
    ).clamp(0.0, 1.0)
}

#[inline]
pub fn apply_tonemap(c: Vec3, tm: ToneMapper) -> Vec3 {
    match tm {
        ToneMapper::Agx | ToneMapper::AgxPunchy | ToneMapper::AgxHighContrast => tonemap_agx(c, tm),
        ToneMapper::PbrNeutral => tonemap_pbr_neutral(c),
        ToneMapper::AcesFitted => tonemap_aces_fitted(c),
        ToneMapper::Filmic => tonemap_filmic(c),
        ToneMapper::Standard => c.clamp(0.0, 1.0),
    }
}

include!("filmic_lut.rs");

/// Neutral Filmic in Blender's log2 allocation. Its symmetric desaturation cube
/// depends only on the channel and the brightest channel. The two triangles in
/// each grid cell reproduce the cube's tetrahedral interpolation.
fn tonemap_filmic(c: Vec3) -> Vec3 {
    let log = |v: f32| ((v.max(1e-10).log2() + 12.473_931) * (32.0 / 25.0)).clamp(0.0, 32.0);
    let peak = log(c.max_elem());
    let row = (peak as usize).min(31);
    let fy = peak - row as f32;
    let channel = |v| {
        let x = log(v);
        let col = (x as usize).min(31);
        let fx = x - col as f32;
        let i = row * 33 + col;
        let at = |n: usize| FILMIC_LUT[n] as f32;
        let level = if fy >= fx {
            (1.0 - fy) * at(i) + (fy - fx) * at(i + 33) + fx * at(i + 34)
        } else {
            (1.0 - fx) * at(i) + (fx - fy) * at(i + 1) + fy * at(i + 34)
        };
        let t = (level * (512.0 / (65535.0 * 0.66))).clamp(0.0, 512.0);
        let j = (t as usize).min(511);
        let a = at(1089 + j);
        crate::ir::srgb_to_linear((a + (at(1090 + j) - a) * (t - j as f32)) / 65535.0)
    };
    Vec3::new(channel(c.x), channel(c.y), channel(c.z))
}

/// Convert scene-referred linear HDR buffer to display-referred 8-bit sRGB RGBA with 1-LSB dithering (parallel rows).
pub fn resolve_to_rgba8(
    buf: &RenderBuffers,
    tm: ToneMapper,
    exposure_ev: f32,
    auto_exposure: bool,
    transparent_bg: bool,
) -> Vec<u8> {
    let w = buf.width as usize;
    let h = buf.height as usize;
    let exp_scale = if auto_exposure {
        compute_auto_exposure_scale(&buf.beauty) * 2.0f32.powf(exposure_ev)
    } else {
        2.0f32.powf(exposure_ev)
    };
    let mut out = vec![0u8; w * h * 4];
    let out_ptr = out.as_mut_ptr() as usize;
    let beauty = &buf.beauty;
    let alpha = &buf.alpha;
    let obj_id = &buf.obj_id;

    parallel_for_chunks(h, |y| {
        let row = unsafe { std::slice::from_raw_parts_mut((out_ptr as *mut u8).add(y * w * 4), w * 4) };
        for x in 0..w {
            let idx = y * w + x;
            let raw = beauty[idx];
            let lin = if raw.is_finite() { raw * exp_scale } else { Vec3::ZERO };
            let mapped = apply_tonemap(lin, tm);
            let d1 = interleaved_gradient_noise(x as u32, y as u32);
            let d2 = interleaved_gradient_noise(x as u32 + 17, y as u32 + 31);
            let dither = (d1 - d2) * (0.5 / 255.0);
            let r = (fast_linear_to_srgb(mapped.x) + dither).clamp(0.0, 1.0);
            let g = (fast_linear_to_srgb(mapped.y) + dither).clamp(0.0, 1.0);
            let b = (fast_linear_to_srgb(mapped.z) + dither).clamp(0.0, 1.0);
            let a = if transparent_bg && obj_id[idx] == 0 {
                0.0
            } else {
                alpha[idx].clamp(0.0, 1.0)
            };
            let o = x * 4;
            row[o] = (r * 255.0 + 0.5) as u8;
            row[o + 1] = (g * 255.0 + 0.5) as u8;
            row[o + 2] = (b * 255.0 + 0.5) as u8;
            row[o + 3] = (a * 255.0 + 0.5) as u8;
        }
    });
    out
}

/// K-REN21 resolve through the unified OCIO settings pipeline. Identical
/// exposure/dither/alpha handling to [`resolve_to_rgba8`]; only the view
/// transform stage differs (white balance, false colour, curves, gamma).
/// Invalid settings yield the neutral tonemap result rather than failing the
/// frame (validation already happened at config time in the caller).
pub fn resolve_to_rgba8_with_ocio(
    buf: &RenderBuffers,
    settings: &OcioSettings,
    tm_fallback: ToneMapper,
    exposure_ev: f32,
    auto_exposure: bool,
    transparent_bg: bool,
) -> Vec<u8> {
    let w = buf.width as usize;
    let h = buf.height as usize;
    let exp_scale = if auto_exposure {
        compute_auto_exposure_scale(&buf.beauty) * 2.0f32.powf(exposure_ev)
    } else {
        2.0f32.powf(exposure_ev)
    };
    // Exposure is applied here (once), so the settings pipeline runs at EV 0.
    let mut settings = settings.clone();
    settings.exposure_ev = 0.0;
    let mut out = vec![0u8; w * h * 4];
    let out_ptr = out.as_mut_ptr() as usize;
    let beauty = &buf.beauty;
    let alpha = &buf.alpha;
    let obj_id = &buf.obj_id;
    parallel_for_chunks(h, |y| {
        let row = unsafe { std::slice::from_raw_parts_mut((out_ptr as *mut u8).add(y * w * 4), w * 4) };
        for x in 0..w {
            let idx = y * w + x;
            let raw = beauty[idx];
            let lin = if raw.is_finite() { raw * exp_scale } else { Vec3::ZERO };
            let mapped = apply_display_transform([lin.x as f64, lin.y as f64, lin.z as f64], &settings)
                .map(|m| Vec3::new(m[0] as f32, m[1] as f32, m[2] as f32))
                .unwrap_or_else(|_| apply_tonemap(lin, tm_fallback));
            let d1 = interleaved_gradient_noise(x as u32, y as u32);
            let d2 = interleaved_gradient_noise(x as u32 + 17, y as u32 + 31);
            let dither = (d1 - d2) * (0.5 / 255.0);
            let r = (fast_linear_to_srgb(mapped.x) + dither).clamp(0.0, 1.0);
            let g = (fast_linear_to_srgb(mapped.y) + dither).clamp(0.0, 1.0);
            let b = (fast_linear_to_srgb(mapped.z) + dither).clamp(0.0, 1.0);
            let a = if transparent_bg && obj_id[idx] == 0 {
                0.0
            } else {
                alpha[idx].clamp(0.0, 1.0)
            };
            let o = x * 4;
            row[o] = (r * 255.0 + 0.5) as u8;
            row[o + 1] = (g * 255.0 + 0.5) as u8;
            row[o + 2] = (b * 255.0 + 0.5) as u8;
            row[o + 3] = (a * 255.0 + 0.5) as u8;
        }
    });
    out
}
