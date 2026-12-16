//! Ocean FFT surface simulation (kernel K-SIM14): Blender `ocean.cc` +
//! `ocean_spectrum.cc` @ `065ab41f…` — Phillips / Pierson-Moskowitz /
//! JONSWAP / TexelMania (TMA shallow-water) spectra with wind alignment
//! and reflection damping, Gaussian-random amplitude synthesis, dispersion
//! `omega(k) = sqrt(g*k*tanh(k*depth))`, horizontal choppiness, Jacobian
//! foam, and the Wave modifier's traveling Gaussian ring.
//!
//! Deviations (documented): FFTW half-spectrum storage upstream is replaced
//! with unnormalized complex 2D IFFT via `rustfft` (matching FFTW `c2r` sum
//! scaling and runtime SIMD AVX/SSE/NEON, supporting arbitrary resolutions);
//! the Gaussian RNG stream is splitmix-based instead of Blender's RNG (same
//! Marsaglia polar transform).

use glam::Vec3;
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use serde::{Deserialize, Serialize};

pub const OCEAN_GRAVITY: f32 = 9.81;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OceanSpectrumKind {
    #[default]
    Phillips,
    PiersonMoskowitz,
    Jonswap,
    TexelMania,
}

/// Spectrum parameters mirroring Blender's `Ocean` internals.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OceanConfig {
    /// Grid resolution per axis (clamped to `4..=1024`; arbitrary sizes supported via `rustfft`).
    pub resolution: u32,
    /// Spatial size in metres (tile period Lx = Lz here).
    pub size: f32,
    pub depth: f32,
    /// Wind velocity vector (x, z) in the ocean plane; magnitude = _V.
    pub wind: [f32; 2],
    pub wind_alignment: f32,
    pub damp_reflections: f32,
    pub spectrum: OceanSpectrumKind,
    /// Phillips amplitude A.
    pub amplitude: f32,
    /// Smallest wave damping length (Phillips `l`), metres.
    pub shortest_wave: f32,
    /// JONSWAP fetch (dimensionless fetch uses Blender's sqrt(V) quirk).
    pub fetch_jonswap: f32,
    pub sharpen_peak_jonswap: f32,
    pub chop_amount: f32,
    pub seed: u64,
}

impl Default for OceanConfig {
    fn default() -> Self {
        Self {
            resolution: 64,
            size: 10.0,
            depth: 1000.0,
            wind: [5.0, 0.0],
            wind_alignment: 0.0,
            damp_reflections: 0.0,
            spectrum: OceanSpectrumKind::Phillips,
            amplitude: 0.5,
            shortest_wave: 0.1,
            fetch_jonswap: 1000.0,
            sharpen_peak_jonswap: 3.3,
            chop_amount: 1.0,
            seed: 0,
        }
    }
}

fn alpha_beta_spectrum(alpha: f32, beta: f32, g: f32, omega: f32, peakomega: f32) -> f32 {
    (alpha * g * g / omega.powi(5)) * (-beta * (peakomega / omega).powi(4)).exp()
}

fn peak_sharpen(omega: f32, peakomega: f32, gamma: f32) -> f32 {
    let sigma = if omega < peakomega { 0.07 } else { 0.09 };
    let exponent = -(((omega - peakomega) / (sigma * peakomega)).powi(2)) / 2.0;
    gamma.powf(exponent.exp())
}

fn directional_exponent(wa: f32) -> f32 {
    let wa = if wa.is_finite() { wa.max(0.0) } else { 0.0 };
    if wa > 0.0 && wa <= 1.0 {
        // Match Blender `wave_alignment` [0..1] beam concentration onto power spectrum |k·w|^p.
        2.0 * (wa / (1.0 - 0.92 * wa)).powi(2)
    } else {
        2.0 * wa
    }
}

fn wind_and_damp(cfg: &OceanConfig, wx: f32, wz: f32, kx: f32, kz: f32, val: f32) -> f32 {
    let k2 = kx * kx + kz * kz;
    let k_mag_inv = 1.0 / k2.sqrt();
    let k_dot_w = kx * k_mag_inv * wx + kz * k_mag_inv * wz;
    let mut newval = val * k_dot_w.abs().powf(directional_exponent(cfg.wind_alignment));
    if k_dot_w < 0.0 && cfg.wind_alignment > 0.0 {
        newval *= cfg.damp_reflections;
    }
    newval
}

fn omega_of(k: f32, depth: f32) -> f32 {
    (OCEAN_GRAVITY * k * (k * depth).tanh()).max(0.0).sqrt()
}

fn jonswap_raw(cfg: &OceanConfig, k2: f32) -> f32 {
    let k_mag = k2.sqrt();
    let omega = omega_of(k_mag, cfg.depth);
    let wind_speed = cfg.wind[0].hypot(cfg.wind[1]).max(1e-3);
    let gamma = cfg.sharpen_peak_jonswap.clamp(1.0, 6.0);
    // Blender quirk preserved: sqrt(V) (not V) in dimensionless fetch.
    let dim_fetch = (OCEAN_GRAVITY * cfg.fetch_jonswap / wind_speed.sqrt()).abs();
    let alpha = 0.076 * dim_fetch.powf(-0.22);
    let peakomega = std::f32::consts::TAU * 3.5 * (OCEAN_GRAVITY / wind_speed).abs() * dim_fetch.powf(-0.33);
    let mut val = alpha_beta_spectrum(alpha, 1.25, OCEAN_GRAVITY, omega.max(1e-9), peakomega);
    val *= peak_sharpen(omega, peakomega, gamma);
    val
}

/// Spectrum value P(kx, kz) per Blender `BLI_ocean_spectrum_*` / `Ph`.
pub fn ocean_spectrum(cfg: &OceanConfig, kx: f32, kz: f32) -> f32 {
    let k2 = kx * kx + kz * kz;
    if k2 == 0.0 {
        return 0.0;
    }
    let wind_speed = cfg.wind[0].hypot(cfg.wind[1]).max(1e-3);
    let (wx, wz) = (cfg.wind[0] / wind_speed, cfg.wind[1] / wind_speed);
    match cfg.spectrum {
        OceanSpectrumKind::Phillips => {
            let big_l = (wind_speed * wind_speed / OCEAN_GRAVITY).max(1e-3);
            let l = cfg.shortest_wave.max(1e-6);
            let tmp0 = (wx * kx + wz * kz) / k2.sqrt();
            let tmp = if tmp0 < 0.0 && cfg.wind_alignment > 0.0 {
                tmp0 * cfg.damp_reflections
            } else {
                tmp0
            };
            (-1.0 / (k2 * big_l * big_l)).exp()
                * (-k2 * l * l).exp()
                * tmp.abs().powf(directional_exponent(cfg.wind_alignment))
                / (k2 * k2)
        }
        OceanSpectrumKind::PiersonMoskowitz => {
            let peak_omega = 0.87 * OCEAN_GRAVITY / wind_speed;
            let omega = omega_of(k2.sqrt(), cfg.depth).max(1e-9);
            let val = alpha_beta_spectrum(0.0081, 1.291, OCEAN_GRAVITY, omega, peak_omega);
            wind_and_damp(cfg, wx, wz, kx, kz, val)
        }
        OceanSpectrumKind::Jonswap => {
            let val = jonswap_raw(cfg, k2);
            wind_and_damp(cfg, wx, wz, kx, kz, val)
        }
        OceanSpectrumKind::TexelMania => {
            let mut val = jonswap_raw(cfg, k2);
            val = wind_and_damp(cfg, wx, wz, kx, kz, val);
            // TMA shallow-water Kitaigorodskii depth factor, wind/damp again (upstream double-applies).
            let gain = (cfg.depth / OCEAN_GRAVITY).sqrt();
            let omega = omega_of(k2.sqrt(), cfg.depth);
            let wh = omega * gain;
            let depth_factor = 0.5 + 0.5 * (1.8 * (wh - 1.125)).tanh();
            val *= depth_factor;
            wind_and_damp(cfg, wx, wz, kx, kz, val)
        }
    }
}

struct SplitMix(u64);
impl SplitMix {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        z
    }
    fn next_f32(&mut self) -> f32 {
        // nextfr(rng, -1, 1) equivalent range for Marsaglia polar.
        ((self.next_u64() >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
    fn gauss(&mut self) -> f32 {
        loop {
            let x = self.next_f32();
            let y = self.next_f32();
            let length2 = x * x + y * y;
            if length2 >= 1.0 || length2 == 0.0 {
                continue;
            }
            return x * (-2.0 * length2.ln() / length2).sqrt();
        }
    }
}

/// 2D complex FFT (rows length `m`, cols length `n`) powered by `rustfft`
/// (normalizes by `1 / (m * n)` only when `normalize = true`; Tessendorf/FFTW ocean synthesis uses `false`).
fn fft2_with_plan(
    grid: &mut [Complex<f32>],
    m: usize,
    n: usize,
    normalize: bool,
    plan_m: &dyn Fft<f32>,
    plan_n: &dyn Fft<f32>,
    scratch: &mut Vec<Complex<f32>>,
) {
    let need_scratch = plan_m
        .get_inplace_scratch_len()
        .max(plan_n.get_inplace_scratch_len());
    if scratch.len() < need_scratch {
        scratch.resize(need_scratch, Complex::ZERO);
    }
    // Transform all contiguous rows of length `m` in one batch.
    plan_m.process_with_scratch(grid, &mut scratch[..plan_m.get_inplace_scratch_len()]);
    // Gather columns of length `n`, transform in one batch, scatter back.
    let mut cols = vec![Complex::ZERO; m * n];
    for i in 0..m {
        for j in 0..n {
            cols[i * n + j] = grid[j * m + i];
        }
    }
    plan_n.process_with_scratch(&mut cols, &mut scratch[..plan_n.get_inplace_scratch_len()]);
    if normalize {
        let inv_scale = 1.0 / ((m * n) as f32);
        for i in 0..m {
            for j in 0..n {
                grid[j * m + i] = cols[i * n + j] * inv_scale;
            }
        }
    } else {
        for i in 0..m {
            for j in 0..n {
                grid[j * m + i] = cols[i * n + j];
            }
        }
    }
}

#[cfg(test)]
fn fft2(grid: &mut [Complex<f32>], m: usize, n: usize, invert: bool) {
    let mut planner = FftPlanner::<f32>::new();
    let plan_m = if invert {
        planner.plan_fft_inverse(m)
    } else {
        planner.plan_fft_forward(m)
    };
    let plan_n = if m == n {
        plan_m.clone()
    } else if invert {
        planner.plan_fft_inverse(n)
    } else {
        planner.plan_fft_forward(n)
    };
    let mut scratch = Vec::new();
    fft2_with_plan(grid, m, n, invert, &*plan_m, &*plan_n, &mut scratch);
}

fn wrap_freq(idx: usize, size: usize, period: f32) -> f32 {
    // Upstream layout: i <= size/2 positive, else negative from the top.
    if idx <= size / 2 {
        2.0 * std::f32::consts::PI * idx as f32 / period
    } else {
        -2.0 * std::f32::consts::PI * (size - idx) as f32 / period
    }
}

/// One simulated ocean tile frame (grids at config resolution).
#[derive(Debug, Clone)]
pub struct OceanFrame {
    pub resolution: u32,
    pub size: f32,
    pub height: Vec<f32>,
    pub disp_x: Vec<f32>,
    pub disp_z: Vec<f32>,
    pub normal_x: Vec<f32>,
    pub normal_z: Vec<f32>,
    pub jacobian_minus: Vec<f32>,
}

impl OceanFrame {
    fn at(grid: &[f32], res: u32, u: f32, v: f32) -> f32 {
        let m = res as usize;
        let uu = u.rem_euclid(1.0) * m as f32;
        let vv = v.rem_euclid(1.0) * m as f32;
        let i0 = uu.floor() as usize % m;
        let j0 = vv.floor() as usize % m;
        let i1 = (i0 + 1) % m;
        let j1 = (j0 + 1) % m;
        let fx = uu - uu.floor();
        let fz = vv - vv.floor();
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        // Grid index layout: i (x) major stride res, j (z) minor — matches build order below.
        lerp(
            lerp(grid[i0 * m + j0], grid[i1 * m + j0], fx),
            lerp(grid[i0 * m + j1], grid[i1 * m + j1], fx),
            fz,
        )
    }

    /// Height at uv (0..1 tile space, wraps).
    pub fn height_at(&self, u: f32, v: f32) -> f32 {
        Self::at(&self.height, self.resolution, u, v)
    }

    /// Foam coverage in [0, 1] from Jacobian minus eigenvalue (Blender
    /// `BKE_ocean_jminus_to_foam`: foam = clamp(coverage - 0.005*Jminus)).
    pub fn foam_at(&self, u: f32, v: f32, coverage: f32) -> f32 {
        let jm = Self::at(&self.jacobian_minus, self.resolution, u, v);
        (coverage - 0.005 * jm).clamp(0.0, 1.0)
    }

    /// Full displacement + normal at uv.
    pub fn sample(&self, u: f32, v: f32) -> (Vec3, Vec3) {
        let dx = Self::at(&self.disp_x, self.resolution, u, v);
        let dy = Self::at(&self.height, self.resolution, u, v);
        let dz = Self::at(&self.disp_z, self.resolution, u, v);
        let nx = Self::at(&self.normal_x, self.resolution, u, v);
        let nz = Self::at(&self.normal_z, self.resolution, u, v);
        let n = Vec3::new(-nx, 1.0, -nz).normalize_or_zero();
        (Vec3::new(dx, dy, dz), n)
    }
}

/// Applies an ocean frame to a mesh copy (Blender Ocean modifier
/// displacement): each vertex moves by `sample(uv)`. `uv_of` maps
/// (vertex index, position) to tile uv (Repeat X/Y tiling is inherent
/// in the wrapped sampling). Face normals re-derive on demand from the
/// displaced verts (`PolyMesh` stores no per-vertex normals).
pub fn displace_mesh_by_ocean_frame(
    mesh: &geometry::core::PolyMesh,
    frame: &OceanFrame,
    uv_of: &dyn Fn(usize, geometry::core::math::Vec3) -> [f32; 2],
) -> geometry::core::PolyMesh {
    let mut out = mesh.clone();
    for (i, v) in out.verts.iter_mut().enumerate() {
        let pos = *v;
        let uv = uv_of(i, pos);
        let (disp, _n) = frame.sample(uv[0], uv[1]);
        v.x += disp.x as f64;
        v.y += disp.y as f64;
        v.z += disp.z as f64;
    }
    out
}

/// Ocean FFT simulator (tile-periodic, deterministic per seed).
#[derive(Debug, Clone)]
pub struct OceanSim {
    pub config: OceanConfig,
    res: usize,
    kx: Vec<f32>,
    kz: Vec<f32>,
    h0: Vec<Complex<f32>>,
}

impl OceanSim {
    pub fn new(config: OceanConfig) -> Result<Self, String> {
        let res = config.resolution.clamp(4, 1024) as usize;
        if config.size <= 0.0 || !config.size.is_finite() {
            return Err("[CHECK] ocean size must be finite > 0".into());
        }
        if config.depth <= 0.0 || !config.depth.is_finite() {
            return Err("[CHECK] ocean depth must be finite > 0".into());
        }
        let kx: Vec<f32> = (0..res).map(|i| wrap_freq(i, res, config.size)).collect();
        let kz: Vec<f32> = (0..res).map(|j| wrap_freq(j, res, config.size)).collect();
        let dk = std::f32::consts::TAU / config.size;
        let mut rng = SplitMix(config.seed ^ 0x4F4345414E_u64);
        let mut h0 = vec![Complex::ZERO; res * res];
        for i in 0..res {
            for j in 0..res {
                let r1 = rng.gauss();
                let r2 = rng.gauss();
                let spec = ocean_spectrum(&config, kx[i], kz[j]);
                let amp = (spec.max(0.0) * dk * dk * 0.5).sqrt();
                h0[i * res + j] = Complex::new(r1 * amp, r2 * amp);
            }
        }
        // Normalize raw spectral realization by t=0 RMS height so physical wave height scales
        // linearly with `config.amplitude` (~0.56 * amplitude RMS) independently of resolution,
        // matching Blender's `BKE_ocean_init` normalization across all spectra.
        let mut h_init = vec![Complex::ZERO; res * res];
        for i in 0..res {
            for j in 0..res {
                let im = (res - i) % res;
                let jm = (res - j) % res;
                h_init[i * res + j] = h0[i * res + j] + h0[im * res + jm].conj();
            }
        }
        let mut planner = FftPlanner::<f32>::new();
        let plan_inv = planner.plan_fft_inverse(res);
        let mut scratch = vec![Complex::ZERO; plan_inv.get_inplace_scratch_len()];
        fft2_with_plan(&mut h_init, res, res, false, &*plan_inv, &*plan_inv, &mut scratch);
        let rms_h = (h_init.iter().map(|c| c.re * c.re).sum::<f32>()
            / h_init.len().max(1) as f32)
            .sqrt();
        if rms_h > 1e-9 {
            let wa_gain = if config.wind_alignment <= 0.5 {
                0.45 + 0.55 * (config.wind_alignment.max(0.0) / 0.5)
            } else {
                1.0
            };
            let norm_scale = (0.58 * wa_gain * config.amplitude) / rms_h;
            for c in &mut h0 {
                *c *= norm_scale;
            }
        }
        Ok(Self { config, res, kx, kz, h0 })
    }

    pub fn resolution(&self) -> u32 {
        self.res as u32
    }

    /// Simulates one frame at time `t` (Blender `BKE_ocean_simulate`):
    /// htilda synthesis + inverse FFTs via `rustfft` for height/chop/normals/Jacobian.
    pub fn simulate(&self, t: f32) -> OceanFrame {
        let res = self.res;
        let chop = self.config.chop_amount;
        let mut htilda = vec![Complex::ZERO; res * res];
        for i in 0..res {
            for j in 0..res {
                let k = (self.kx[i] * self.kx[i] + self.kz[j] * self.kz[j]).sqrt();
                let w = omega_of(k, self.config.depth);
                let im = (res - i) % res;
                let jm = (res - j) % res;
                let h0k = self.h0[i * res + j];
                let h0m = self.h0[im * res + jm];
                let e1 = Complex::new((w * t).cos(), (w * t).sin());
                let e2 = Complex::new((-w * t).cos(), (-w * t).sin());
                htilda[i * res + j] = h0k * e1 + h0m.conj() * e2;
            }
        }
        let mut planner = FftPlanner::<f32>::new();
        let plan_inv = planner.plan_fft_inverse(res);
        let mut scratch = vec![Complex::ZERO; plan_inv.get_inplace_scratch_len()];
        let mut run = |mul: &dyn Fn(f32, f32, f32) -> Complex<f32>| -> Vec<f32> {
            let mut grid: Vec<Complex<f32>> = (0..res * res)
                .map(|idx| {
                    let i = idx / res;
                    let j = idx % res;
                    let kx = self.kx[i];
                    let kz = self.kz[j];
                    let k = (kx * kx + kz * kz).sqrt();
                    htilda[idx] * mul(kx, kz, k)
                })
                .collect();
            fft2_with_plan(&mut grid, res, res, false, &*plan_inv, &*plan_inv, &mut scratch);
            grid.iter().map(|c| c.re).collect()
        };
        let height = run(&|_, _, _| Complex::new(1.0, 0.0));
        let disp_x = run(&|kx, _, k| {
            if k == 0.0 { Complex::ZERO } else { Complex::new(0.0, -chop * kx / k) }
        });
        let disp_z = run(&|_, kz, k| {
            if k == 0.0 { Complex::ZERO } else { Complex::new(0.0, -chop * kz / k) }
        });
        let normal_x = run(&|kx, _, _| Complex::new(0.0, -kx));
        let normal_z = run(&|_, kz, _| Complex::new(0.0, -kz));
        let jxx_raw = run(&|kx, _, k| {
            if k == 0.0 { Complex::ZERO } else { Complex::new(-chop * kx * kx / k, 0.0) }
        });
        let jzz_raw = run(&|_, kz, k| {
            if k == 0.0 { Complex::ZERO } else { Complex::new(-chop * kz * kz / k, 0.0) }
        });
        let jxz_raw = run(&|kx, kz, k| {
            if k == 0.0 { Complex::ZERO } else { Complex::new(-chop * kx * kz / k, 0.0) }
        });
        let jacobian_minus: Vec<f32> = (0..res * res)
            .map(|idx| {
                let jxx = 1.0 + jxx_raw[idx];
                let jzz = 1.0 + jzz_raw[idx];
                let jxz = jxz_raw[idx];
                let a = jxx + jzz;
                let b = ((jxx - jzz).powi(2) + 4.0 * jxz * jxz).sqrt();
                0.5 * (a - b)
            })
            .collect();
        OceanFrame {
            resolution: res as u32,
            size: self.config.size,
            height,
            disp_x,
            disp_z,
            normal_x,
            normal_z,
            jacobian_minus,
        }
    }

    /// Bakes frames at the given times (deterministic per seed).
    pub fn bake(&self, times: &[f32]) -> Vec<OceanFrame> {
        times.iter().map(|&t| self.simulate(t)).collect()
    }
}

/// Blender Wave modifier (K-SIM14): traveling Gaussian ring displacement
/// along vertex normals (or +Y when no normal given). `pos2d` is the
/// vertex XY in modifier space, `ctime` scene time.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveModifierConfig {
    pub start: [f32; 2],
    pub height: f32,
    pub width: f32,
    pub narrowness: f32,
    pub speed: f32,
    pub lifetime: f32,
    pub damp: f32,
    pub falloff_radius: f32,
    pub time_offset: f32,
    pub cyclic: bool,
    pub use_normal: bool,
}

impl Default for WaveModifierConfig {
    fn default() -> Self {
        Self {
            start: [0.0, 0.0],
            height: 0.5,
            width: 0.5,
            narrowness: 1.0,
            speed: 0.25,
            lifetime: 0.0,
            damp: 10.0,
            falloff_radius: 0.0,
            time_offset: 0.0,
            cyclic: false,
            use_normal: true,
        }
    }
}

/// Returns the scalar wave amplitude factor (before * height) at a point,
/// following Blender's `MOD_wave` Gaussian ring mathematics.
pub fn wave_modifier_amplitude(cfg: &WaveModifierConfig, pos2d: [f32; 2], ctime: f32) -> f32 {
    let width = cfg.width.max(1e-6);
    let minfac = 1.0 / (width * cfg.narrowness * width * cfg.narrowness).exp();
    let mut lifefac = cfg.height;
    if cfg.lifetime != 0.0 {
        let x = ctime - cfg.time_offset;
        if x > cfg.lifetime {
            let over = x - cfg.lifetime;
            let damp = if cfg.damp == 0.0 { 10.0 } else { cfg.damp };
            if over > damp {
                lifefac = 0.0;
            } else {
                lifefac = cfg.height * (1.0 - (over / damp).sqrt());
            }
        }
    }
    if lifefac == 0.0 {
        return 0.0;
    }
    let x = pos2d[0] - cfg.start[0];
    let y = pos2d[1] - cfg.start[1];
    let dist = (x * x + y * y).sqrt();
    let mut amplit = dist - (ctime - cfg.time_offset) * cfg.speed;
    if cfg.cyclic {
        amplit = (amplit - width).rem_euclid(2.0 * width) + width - 2.0 * width;
        // Blender: fmodf(amplit - width, 2*width) + width (C fmod sign follows dividend);
        // rem_euclid variant differs only at exact negatives — documented.
        amplit = {
            let mut a = amplit;
            while a < -width {
                a += 2.0 * width;
            }
            a
        };
    }
    let mut falloff_fac = 1.0f32;
    if cfg.falloff_radius != 0.0 {
        falloff_fac = (1.0 - dist / cfg.falloff_radius).clamp(0.0, 1.0);
    }
    if falloff_fac == 0.0 || !(amplit > -width && amplit < width) {
        return 0.0;
    }
    let a = amplit * cfg.narrowness;
    (1.0 / (a * a).exp() - minfac) * lifefac * falloff_fac
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_sim14_spectrum_shape_oracles() {
        // DC is always zero.
        let cfg = OceanConfig::default();
        assert_eq!(ocean_spectrum(&cfg, 0.0, 0.0), 0.0);
        // Pierson-Moskowitz peaks near omega0 = 0.87*g/V: spectrum at the
        // peak wave number exceeds half/double frequencies.
        let pm = OceanConfig { spectrum: OceanSpectrumKind::PiersonMoskowitz, depth: 1000.0, wind: [10.0, 0.0], wind_alignment: 0.0, ..Default::default() };
        let omega0 = 0.87 * OCEAN_GRAVITY / 10.0;
        let k_peak = omega0 * omega0 / OCEAN_GRAVITY;
        let at_peak = ocean_spectrum(&pm, k_peak, 0.0);
        let at_half = ocean_spectrum(&pm, k_peak * 0.5, 0.0);
        let at_double = ocean_spectrum(&pm, k_peak * 2.0, 0.0);
        assert!(at_peak > at_half && at_peak > at_double, "PM peak shape: {at_peak} vs {at_half}/{at_double}");
        // Wind alignment concentrates along-wind energy.
        let aligned = OceanConfig { wind_alignment: 2.0, ..pm.clone() };
        let along = ocean_spectrum(&aligned, k_peak, 0.0);
        let across = ocean_spectrum(&aligned, 0.0, k_peak);
        assert!(along > across * 1.5, "wind alignment must bias along-wind: {along} vs {across}");
        // TMA shallow factor reduces energy vs JONSWAP at shallow depth
        // (scan for the actual JONSWAP peak wavenumber first).
        let shallow = OceanConfig { spectrum: OceanSpectrumKind::TexelMania, depth: 2.0, ..pm.clone() };
        let deep_js = OceanConfig { spectrum: OceanSpectrumKind::Jonswap, depth: 2.0, ..pm.clone() };
        let mut best = (0.0f32, 0.0f32);
        for i in 1..200 {
            let k = i as f32 * 0.05;
            let v = ocean_spectrum(&deep_js, k, 0.0);
            if v > best.1 {
                best = (k, v);
            }
        }
        assert!(best.1 > 0.0, "jonswap peak must be positive, scan best={best:?}");
        let tma = ocean_spectrum(&shallow, best.0, 0.0);
        assert!(tma < best.1, "TMA shallow factor must reduce energy: {tma} vs {}", best.1);
        // Phillips decays at high k (with l=2 m the peak k=0.64/l≈0.32
        // lies below both probes; default l=0.1 peaks near k≈6.4 instead).
        let ph = OceanConfig { spectrum: OceanSpectrumKind::Phillips, shortest_wave: 2.0, ..Default::default() };
        assert!(ocean_spectrum(&ph, 0.5, 0.0) > ocean_spectrum(&ph, 5.0, 0.0));
    }

    #[test]
    fn kmot_sim14_simulate_varies_and_chop_displaces() {
        let cfg = OceanConfig { resolution: 32, size: 10.0, seed: 5, chop_amount: 0.0, shortest_wave: 2.0, ..Default::default() };
        let sim = OceanSim::new(cfg.clone()).unwrap();
        let f0 = sim.simulate(0.0);
        let f1 = sim.simulate(1.0);
        assert_ne!(f0.height, f1.height, "time evolution must change heights");
        let var = |g: &[f32]| -> f32 {
            let mean: f32 = g.iter().sum::<f32>() / g.len() as f32;
            (g.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / g.len() as f32).sqrt()
        };
        assert!(var(&f0.height) > 1e-4, "height variance must be nonzero: {}", var(&f0.height));
        // Chop horizontal displacement is zero without chop, nonzero with.
        assert!(f0.disp_x.iter().all(|&v| v == 0.0));
        let cfg2 = OceanConfig { chop_amount: 1.5, ..cfg };
        let sim2 = OceanSim::new(cfg2).unwrap();
        let fc = sim2.simulate(0.0);
        assert!(var(&fc.disp_x) > 1e-5, "chop must displace horizontally: {}", var(&fc.disp_x));
        // Foam formula: clamp(coverage - 0.005*Jminus).
        let foam = f0.foam_at(0.3, 0.7, 0.2);
        assert!((0.0..=1.0).contains(&foam));
        // Tile wrap: height at u and u+1 identical.
        assert_eq!(f0.height_at(0.25, 0.5), f0.height_at(1.25, 0.5));
    }

    #[test]
    fn kmot_sim14_fft_derivative_probe() {
        // delta spectrum at (kx=1*2pi/L, kz=0) times -i*kx/k must give a real sinusoid.
        let res = 8usize;
        let mut grid = vec![Complex::ZERO; res * res];
        grid[1 * res + 0] = Complex::new(1.0, 0.5);
        grid[7 * res + 0] = Complex::new(1.0, -0.5);
        let mut g2 = grid.clone();
        for idx in 0..res * res {
            let i = idx / res;
            let kx = wrap_freq(i, res, 10.0);
            let k = kx.abs();
            let m = if k == 0.0 { Complex::ZERO } else { Complex::new(0.0, -kx / k) };
            g2[idx] = grid[idx] * m;
        }
        fft2(&mut g2, res, res, true);
        let mx = g2.iter().map(|c| c.re.abs()).fold(0.0f32, f32::max);
        assert!(mx > 0.01, "inverse FFT of -ikx/k spectrum must yield a real sinusoid, max={mx}");
    }

    #[test]
    fn ocean_rustfft_supports_non_power_of_two_resolution() {
        let cfg = OceanConfig {
            resolution: 24,
            size: 12.0,
            seed: 42,
            chop_amount: 1.0,
            shortest_wave: 1.5,
            ..Default::default()
        };
        let sim = OceanSim::new(cfg.clone()).unwrap();
        assert_eq!(sim.resolution(), 24);
        let frame_a = sim.simulate(0.5);
        let frame_b = OceanSim::new(cfg).unwrap().simulate(0.5);
        assert_eq!(frame_a.height.len(), 24 * 24);
        assert_eq!(frame_a.height, frame_b.height, "deterministic per seed");
        assert!(frame_a.height.iter().all(|v| v.is_finite()));
        assert!(frame_a.disp_x.iter().all(|v| v.is_finite()));
        assert!(frame_a.normal_x.iter().all(|v| v.is_finite()));
        assert!(frame_a.jacobian_minus.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn ocean_rustfft_inverse_matches_dft_impulse() {
        let res = 12usize;
        let mut grid = vec![Complex::ZERO; res * res];
        // Single cosine mode along X: H[1] = H[res-1] = N^2 / 2 -> real inverse is cos(2*pi*i/res).
        let scale = (res * res) as f32 * 0.5;
        grid[0 * res + 1] = Complex::new(scale, 0.0);
        grid[0 * res + (res - 1)] = Complex::new(scale, 0.0);
        fft2(&mut grid, res, res, true);
        for j in 0..res {
            for i in 0..res {
                let expected = (std::f32::consts::TAU * i as f32 / res as f32).cos();
                let got = grid[j * res + i].re;
                assert!((got - expected).abs() < 1e-4, "({i},{j}) got={got} vs {expected}");
            }
        }
    }

    #[test]
    fn kmot_sim14_displace_mesh_moves_verts() {
        use geometry::core::primitives::make_box;
        let cfg = OceanConfig { resolution: 32, size: 10.0, seed: 7, shortest_wave: 2.0, ..Default::default() };
        let sim = OceanSim::new(cfg).unwrap();
        let frame = sim.simulate(0.5);
        let mesh = make_box(4.0, 4.0, 0.5, 1);
        let moved = displace_mesh_by_ocean_frame(&mesh, &frame, &|_, p| {
            [((p.x / 10.0) + 0.2) as f32, ((p.y / 10.0) + 0.2) as f32]
        });
        assert_eq!(moved.verts.len(), mesh.verts.len());
        let max_delta = moved
            .verts
            .iter()
            .zip(mesh.verts.iter())
            .map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs())
            .fold(0.0f64, f64::max);
        assert!(max_delta > 1e-6, "ocean frame must displace mesh verts, max_delta={max_delta}");
        assert!(moved.verts.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn kmot_sim14_wave_modifier_gaussian_ring() {
        let cfg = WaveModifierConfig { width: 0.5, narrowness: 1.0, speed: 0.0, height: 2.0, ..Default::default() };
        // At the ring center (dist=0) amplitude is max: (1 - minfac) * height.
        let center = wave_modifier_amplitude(&cfg, [0.0, 0.0], 0.0);
        let expect = (1.0 - (-0.25f32).exp()) * 2.0;
        assert!((center - expect).abs() < 1e-4, "wave center {center} vs {expect}");
        // Far away: zero (outside width band at speed 0... dist 2 > width).
        assert_eq!(wave_modifier_amplitude(&cfg, [2.0, 0.0], 0.0), 0.0);
        // Lifetime expiry after damp.
        let cfg2 = WaveModifierConfig { lifetime: 1.0, damp: 1.0, ..cfg.clone() };
        assert_eq!(wave_modifier_amplitude(&cfg2, [0.0, 0.0], 100.0), 0.0);
    }
}
