//! Pure-CPU Deterministic 3D Eulerian Smoke, Fire & Fluid Voxel Simulator (`motion::volume_sim`).
//!
//! Mirrors Blender's `intern/mantaflow` core incompressible fluid pipeline strictly inside `motion-core`:
//! - Emitter injection (`density`, `temperature`, `fuel`, `velocity`)
//! - Fuel combustion (`fuel -> heat + soot smoke`)
//! - Thermal buoyancy + vorticity confinement
//! - Divergence-free MIC(0)-PCG Poisson pressure projection
//! - Clamped MacCormack (BFECC) advection + exponential dissipation/cooling.

use serde::{Deserialize, Serialize};

/// Simulation configuration for a bounded 3D voxel fluid domain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeSimConfig {
    pub dims: [usize; 3],
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    #[serde(default = "default_buoyancy_alpha")]
    pub buoyancy_alpha: f32,
    #[serde(default = "default_buoyancy_beta")]
    pub buoyancy_beta: f32,
    #[serde(default = "default_vorticity")]
    pub vorticity_eps: f32,
    #[serde(default = "default_dissipation")]
    pub dissipation: f32,
    #[serde(default = "default_cooling")]
    pub cooling: f32,
    #[serde(default = "default_burn_rate")]
    pub burn_rate: f32,
    #[serde(default = "default_pressure_iters")]
    pub pressure_iters: usize,
    // --- K-SIM7 Mantaflow expansions (serde-defaulted, backward compatible) ---
    /// CFL condition number; substeps = ceil(max_vel*dt/(dx*cfl)) clamped
    /// to `[timesteps_min, timesteps_max]`.
    #[serde(default = "default_cfl")]
    pub cfl_condition: f32,
    #[serde(default = "default_ts_min")]
    pub timesteps_min: u32,
    #[serde(default = "default_ts_max")]
    pub timesteps_max: u32,
    /// Dissolve Slow: logarithmic density decay `d /= (1 + speed*dt)` per step.
    #[serde(default)]
    pub dissolve_slow: bool,
    #[serde(default = "default_dissolve_speed")]
    pub dissolve_speed: f32,
    /// Wavelet turbulence noise up-resolution factor (1 = off, 2/3/4 = Blender res_noise).
    #[serde(default = "default_res_noise")]
    pub res_noise: u32,
    #[serde(default = "default_noise_strength")]
    pub noise_strength: f32,
    #[serde(default)]
    pub wavelet_seed: u32,
    /// Extra vorticity confinement scaled by local temperature (flames).
    #[serde(default)]
    pub flame_vorticity: f32,
    #[serde(default)]
    pub open_top: bool,
    #[serde(default)]
    pub open_bottom: bool,
    #[serde(default)]
    pub open_sides: bool,
}

fn default_buoyancy_alpha() -> f32 {
    -3.5
}
fn default_buoyancy_beta() -> f32 {
    13.5
}
fn default_vorticity() -> f32 {
    1.2
}
fn default_dissipation() -> f32 {
    0.12
}
fn default_cooling() -> f32 {
    0.85
}
fn default_burn_rate() -> f32 {
    1.8
}
fn default_pressure_iters() -> usize {
    16
}
fn default_cfl() -> f32 {
    1.0
}
fn default_ts_min() -> u32 {
    1
}
fn default_ts_max() -> u32 {
    4
}
fn default_dissolve_speed() -> f32 {
    0.5
}
fn default_res_noise() -> u32 {
    1
}
fn default_noise_strength() -> f32 {
    0.5
}

impl Default for VolumeSimConfig {
    fn default() -> Self {
        Self {
            dims: [20, 28, 20],
            bounds_min: [-1.0, 0.0, -1.0],
            bounds_max: [1.0, 2.8, 1.0],
            buoyancy_alpha: default_buoyancy_alpha(),
            buoyancy_beta: default_buoyancy_beta(),
            vorticity_eps: default_vorticity(),
            dissipation: default_dissipation(),
            cooling: default_cooling(),
            burn_rate: default_burn_rate(),
            pressure_iters: default_pressure_iters(),
            cfl_condition: default_cfl(),
            timesteps_min: default_ts_min(),
            timesteps_max: default_ts_max(),
            dissolve_slow: false,
            dissolve_speed: default_dissolve_speed(),
            res_noise: default_res_noise(),
            noise_strength: default_noise_strength(),
            wavelet_seed: 0,
            flame_vorticity: 0.0,
            open_top: false,
            open_bottom: false,
            open_sides: false,
        }
    }
}

/// Spherical voxel fluid/smoke/fire emitter source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeEmitter {
    pub center: [f32; 3],
    pub radius: f32,
    pub density_rate: f32,
    pub temperature_target: f32,
    pub fuel_rate: f32,
    pub velocity: [f32; 3],
    /// RGB smoke color mixed conservatively with resident density (K-SIM7).
    #[serde(default)]
    pub color: [f32; 3],
}

/// Deterministic 3D voxel fluid simulation grid (`Y-up` meters in Studio space).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeGrid3D {
    pub config: VolumeSimConfig,
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub density: Vec<f32>,
    pub temperature: Vec<f32>,
    pub fuel: Vec<f32>,
    pub vel_x: Vec<f32>,
    pub vel_y: Vec<f32>,
    pub vel_z: Vec<f32>,
    /// K-SIM7 RGB colored-smoke fields (empty in legacy payloads; lazily sized).
    #[serde(default)]
    pub color_r: Vec<f32>,
    #[serde(default)]
    pub color_g: Vec<f32>,
    #[serde(default)]
    pub color_b: Vec<f32>,
    pressure: Vec<f32>,
    divergence: Vec<f32>,
    scratch: Vec<f32>,
}

#[inline]
fn grid_idx(nx: usize, ny: usize, x: usize, y: usize, z: usize) -> usize {
    (z * ny + y) * nx + x
}

#[inline]
fn sample_grid_trilinear(
    nx: usize,
    ny: usize,
    nz: usize,
    field: &[f32],
    gx: f32,
    gy: f32,
    gz: f32,
) -> f32 {
    let fx = gx.clamp(0.0, (nx - 1) as f32);
    let fy = gy.clamp(0.0, (ny - 1) as f32);
    let fz = gz.clamp(0.0, (nz - 1) as f32);
    let x0 = (fx.floor() as usize).min(nx - 1);
    let y0 = (fy.floor() as usize).min(ny - 1);
    let z0 = (fz.floor() as usize).min(nz - 1);
    let x1 = (x0 + 1).min(nx - 1);
    let y1 = (y0 + 1).min(ny - 1);
    let z1 = (z0 + 1).min(nz - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let tz = fz - z0 as f32;

    let c000 = field[grid_idx(nx, ny, x0, y0, z0)];
    let c100 = field[grid_idx(nx, ny, x1, y0, z0)];
    let c010 = field[grid_idx(nx, ny, x0, y1, z0)];
    let c110 = field[grid_idx(nx, ny, x1, y1, z0)];
    let c001 = field[grid_idx(nx, ny, x0, y0, z1)];
    let c101 = field[grid_idx(nx, ny, x1, y0, z1)];
    let c011 = field[grid_idx(nx, ny, x0, y1, z1)];
    let c111 = field[grid_idx(nx, ny, x1, y1, z1)];

    let x00 = c000 + (c100 - c000) * tx;
    let x10 = c010 + (c110 - c010) * tx;
    let x01 = c001 + (c101 - c001) * tx;
    let x11 = c011 + (c111 - c011) * tx;
    let y0v = x00 + (x10 - x00) * ty;
    let y1v = x01 + (x11 - x01) * ty;
    y0v + (y1v - y0v) * tz
}

impl VolumeGrid3D {
    pub fn new(mut config: VolumeSimConfig) -> Self {
        let nx = config.dims[0].clamp(4, 256);
        let ny = config.dims[1].clamp(4, 256);
        let nz = config.dims[2].clamp(4, 256);
        config.dims = [nx, ny, nz];
        let n = nx * ny * nz;
        Self {
            config,
            nx,
            ny,
            nz,
            density: vec![0.0; n],
            temperature: vec![0.0; n],
            fuel: vec![0.0; n],
            vel_x: vec![0.0; n],
            vel_y: vec![0.0; n],
            vel_z: vec![0.0; n],
            color_r: vec![0.0; n],
            color_g: vec![0.0; n],
            color_b: vec![0.0; n],
            pressure: vec![0.0; n],
            divergence: vec![0.0; n],
            scratch: vec![0.0; n],
        }
    }

    #[inline]
    fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }

    #[inline]
    fn sample_field(&self, field: &[f32], gx: f32, gy: f32, gz: f32) -> f32 {
        let fx = gx.clamp(0.0, (self.nx - 1) as f32);
        let fy = gy.clamp(0.0, (self.ny - 1) as f32);
        let fz = gz.clamp(0.0, (self.nz - 1) as f32);
        let x0 = (fx.floor() as usize).min(self.nx - 1);
        let y0 = (fy.floor() as usize).min(self.ny - 1);
        let z0 = (fz.floor() as usize).min(self.nz - 1);
        let x1 = (x0 + 1).min(self.nx - 1);
        let y1 = (y0 + 1).min(self.ny - 1);
        let z1 = (z0 + 1).min(self.nz - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let tz = fz - z0 as f32;

        let c000 = field[self.idx(x0, y0, z0)];
        let c100 = field[self.idx(x1, y0, z0)];
        let c010 = field[self.idx(x0, y1, z0)];
        let c110 = field[self.idx(x1, y1, z0)];
        let c001 = field[self.idx(x0, y0, z1)];
        let c101 = field[self.idx(x1, y0, z1)];
        let c011 = field[self.idx(x0, y1, z1)];
        let c111 = field[self.idx(x1, y1, z1)];

        let x00 = c000 + (c100 - c000) * tx;
        let x10 = c010 + (c110 - c010) * tx;
        let x01 = c001 + (c101 - c001) * tx;
        let x11 = c011 + (c111 - c011) * tx;
        let y0v = x00 + (x10 - x00) * ty;
        let y1v = x01 + (x11 - x01) * ty;
        y0v + (y1v - y0v) * tz
    }

    /// Samples `(density, temperature)` at world-space Y-up coordinates via trilinear interpolation.
    pub fn sample_trilinear(&self, world_pos: [f32; 3]) -> (f32, f32) {
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let ext = [
            (bmax[0] - bmin[0]).max(1e-4),
            (bmax[1] - bmin[1]).max(1e-4),
            (bmax[2] - bmin[2]).max(1e-4),
        ];
        let u = (world_pos[0] - bmin[0]) / ext[0];
        let v = (world_pos[1] - bmin[1]) / ext[1];
        let w = (world_pos[2] - bmin[2]) / ext[2];
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&w) {
            return (0.0, 0.0);
        }
        let gx = u * (self.nx - 1) as f32;
        let gy = v * (self.ny - 1) as f32;
        let gz = w * (self.nz - 1) as f32;
        (
            self.sample_field(&self.density, gx, gy, gz),
            self.sample_field(&self.temperature, gx, gy, gz),
        )
    }

    fn ensure_color_fields(&mut self) {
        let n = self.nx * self.ny * self.nz;
        if self.color_r.len() != n {
            self.color_r.resize(n, 0.0);
        }
        if self.color_g.len() != n {
            self.color_g.resize(n, 0.0);
        }
        if self.color_b.len() != n {
            self.color_b.resize(n, 0.0);
        }
    }

    /// K-SIM7 adaptive time stepping: `ceil(max_vel*dt/(h*cfl))` clamped
    /// to `[timesteps_min, timesteps_max]` (at least 1).
    pub fn cfl_timesteps(&self, dt: f32) -> u32 {
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let h = ((bmax[0] - bmin[0]) / self.nx as f32)
            .min((bmax[1] - bmin[1]) / self.ny as f32)
            .min((bmax[2] - bmin[2]) / self.nz as f32)
            .max(1e-6);
        let mut vmax = 0.0f32;
        for i in 0..self.vel_x.len() {
            let s = self.vel_x[i].powi(2) + self.vel_y[i].powi(2) + self.vel_z[i].powi(2);
            if s > vmax {
                vmax = s;
            }
        }
        let vmax = vmax.sqrt();
        let num = vmax * dt / h / self.config.cfl_condition.max(1e-3);
        let lo = self.config.timesteps_min.max(1);
        let hi = self.config.timesteps_max.max(lo);
        (num.ceil() as u32).clamp(lo, hi).max(1)
    }

    /// Advances the fluid grid by `dt` seconds with CFL adaptive substeps
    /// (K-SIM7). Each substep injects emitters with the substep dt so
    /// total injected mass matches the outer step.
    pub fn step(&mut self, dt_raw: f32, emitters: &[VolumeEmitter]) {
        let dt = dt_raw.clamp(1e-4, 0.05);
        let n = self.cfl_timesteps(dt);
        let sub = dt / n as f32;
        for _ in 0..n {
            self.step_once(sub, emitters);
        }
    }

    fn step_once(&mut self, dt: f32, emitters: &[VolumeEmitter]) {
        self.ensure_color_fields();
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let dx = ((bmax[0] - bmin[0]) / self.nx as f32).max(1e-3);
        let dy = ((bmax[1] - bmin[1]) / self.ny as f32).max(1e-3);
        let dz = ((bmax[2] - bmin[2]) / self.nz as f32).max(1e-3);

        // 1. Source injection + combustion
        for em in emitters {
            let r = em.radius.max(0.02);
            let r2 = r * r;
            for z in 0..self.nz {
                let wz = bmin[2] + (z as f32 + 0.5) * dz;
                for y in 0..self.ny {
                    let wy = bmin[1] + (y as f32 + 0.5) * dy;
                    for x in 0..self.nx {
                        let wx = bmin[0] + (x as f32 + 0.5) * dx;
                        let dist2 = (wx - em.center[0]).powi(2)
                            + (wy - em.center[1]).powi(2)
                            + (wz - em.center[2]).powi(2);
                        if dist2 <= r2 {
                            let falloff = (1.0 - (dist2 / r2)).max(0.0);
                            let i = self.idx(x, y, z);
                            let old_d = self.density[i];
                            let add = em.density_rate * dt * falloff;
                            // Conservative RGB mixing (K-SIM7 colored smoke).
                            let denom = old_d + add;
                            if denom > 1e-9 {
                                self.color_r[i] = (self.color_r[i] * old_d + em.color[0] * add) / denom;
                                self.color_g[i] = (self.color_g[i] * old_d + em.color[1] * add) / denom;
                                self.color_b[i] = (self.color_b[i] * old_d + em.color[2] * add) / denom;
                            }
                            self.density[i] = (old_d + add).clamp(0.0, 12.0);
                            self.fuel[i] =
                                (self.fuel[i] + em.fuel_rate * dt * falloff).clamp(0.0, 10.0);
                            let t_target = em.temperature_target.max(0.0);
                            if t_target > self.temperature[i] {
                                self.temperature[i] +=
                                    (t_target - self.temperature[i]) * (24.0 * dt * falloff).clamp(0.0, 1.0);
                            }
                            self.vel_x[i] += em.velocity[0] * dt * falloff * 4.0;
                            self.vel_y[i] += em.velocity[1] * dt * falloff * 4.0;
                            self.vel_z[i] += em.velocity[2] * dt * falloff * 4.0;
                        }
                    }
                }
            }
        }

        // Fuel combustion -> temperature + soot
        let burn = (self.config.burn_rate * dt).clamp(0.0, 1.0);
        for i in 0..self.density.len() {
            if self.fuel[i] > 1e-4 {
                let consumed = self.fuel[i] * burn;
                self.fuel[i] -= consumed;
                self.temperature[i] = (self.temperature[i] + consumed * 2.2).clamp(0.0, 15.0);
                self.density[i] = (self.density[i] + consumed * 0.65).clamp(0.0, 12.0);
            }
        }

        // K-SIM7 Dissolve Slow (logarithmic): d /= (1 + speed*dt) per step.
        if self.config.dissolve_slow {
            let f = 1.0 / (1.0 + self.config.dissolve_speed * dt);
            for d in self.density.iter_mut() {
                *d *= f;
            }
        }

        // 2. Thermal buoyancy & vorticity confinement
        let alpha = self.config.buoyancy_alpha;
        let beta = self.config.buoyancy_beta;
        for i in 0..self.density.len() {
            let fy = -alpha * self.density[i] + beta * self.temperature[i];
            self.vel_y[i] += fy * dt;
        }

        if self.config.vorticity_eps > 1e-4 && self.nx > 2 && self.ny > 2 && self.nz > 2 {
            let eps = self.config.vorticity_eps;
            // Store vorticity magnitude in divergence temporarily
            self.divergence.fill(0.0);
            for z in 1..(self.nz - 1) {
                for y in 1..(self.ny - 1) {
                    for x in 1..(self.nx - 1) {
                        let i = self.idx(x, y, z);
                        let dwz_dy = (self.vel_z[self.idx(x, y + 1, z)]
                            - self.vel_z[self.idx(x, y - 1, z)])
                            / (2.0 * dy);
                        let dwy_dz = (self.vel_y[self.idx(x, y, z + 1)]
                            - self.vel_y[self.idx(x, y, z - 1)])
                            / (2.0 * dz);
                        let dwx_dz = (self.vel_x[self.idx(x, y, z + 1)]
                            - self.vel_x[self.idx(x, y, z - 1)])
                            / (2.0 * dz);
                        let dwz_dx = (self.vel_z[self.idx(x + 1, y, z)]
                            - self.vel_z[self.idx(x - 1, y, z)])
                            / (2.0 * dx);
                        let dwy_dx = (self.vel_y[self.idx(x + 1, y, z)]
                            - self.vel_y[self.idx(x - 1, y, z)])
                            / (2.0 * dx);
                        let dwx_dy = (self.vel_x[self.idx(x, y + 1, z)]
                            - self.vel_x[self.idx(x, y - 1, z)])
                            / (2.0 * dy);
                        let cx = dwz_dy - dwy_dz;
                        let cy = dwx_dz - dwz_dx;
                        let cz = dwy_dx - dwx_dy;
                        self.divergence[i] = (cx * cx + cy * cy + cz * cz).sqrt();
                    }
                }
            }
            for z in 1..(self.nz - 1) {
                for y in 1..(self.ny - 1) {
                    for x in 1..(self.nx - 1) {
                        let i = self.idx(x, y, z);
                        let gx = (self.divergence[self.idx(x + 1, y, z)]
                            - self.divergence[self.idx(x - 1, y, z)])
                            / (2.0 * dx);
                        let gy = (self.divergence[self.idx(x, y + 1, z)]
                            - self.divergence[self.idx(x, y - 1, z)])
                            / (2.0 * dy);
                        let gz = (self.divergence[self.idx(x, y, z + 1)]
                            - self.divergence[self.idx(x, y, z - 1)])
                            / (2.0 * dz);
                        let gl = (gx * gx + gy * gy + gz * gz).sqrt();
                        if gl > 1e-5 {
                            let nx_v = gx / gl;
                            let ny_v = gy / gl;
                            let nz_v = gz / gl;
                            let w_mag = self.divergence[i];
                            // K-SIM7 flame vorticity: confinement boosted where hot.
                            let flame_boost = 1.0
                                + self.config.flame_vorticity
                                    * (self.temperature[i] / 3.0).clamp(0.0, 2.0);
                            let scale = eps * flame_boost * dx * w_mag * dt;
                            self.vel_x[i] += nx_v * scale * 0.2;
                            self.vel_y[i] += ny_v * scale * 0.2;
                            self.vel_z[i] += nz_v * scale * 0.2;
                        }
                    }
                }
            }
        }

        // 3. Divergence + MIC(0)-PCG Poisson pressure projection
        self.project_velocity(dx, dy, dz);

        // 4. Clamped MacCormack / BFECC advection for velocities & scalars
        let inv_dx = 1.0 / dx;
        let inv_dy = 1.0 / dy;
        let inv_dz = 1.0 / dz;
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);

        let vx_cur = self.vel_x.clone();
        let vy_cur = self.vel_y.clone();
        let vz_cur = self.vel_z.clone();
        let mut phi_hat = vec![0.0f32; nx * ny * nz];
        let mut advect_maccormack =
            |src: &[f32], dst: &mut [f32], vx: &[f32], vy: &[f32], vz: &[f32], decay: f32, non_neg: bool| {
                // RK2 midpoint backtrace for forward semi-Lagrangian estimate phi_hat.
                let rk2_offset = |x: usize, y: usize, z: usize, i: usize| -> (f32, f32, f32) {
                    let mx = (x as f32 - 0.5 * dt * vx[i] * inv_dx).clamp(0.0, (nx - 1) as f32);
                    let my = (y as f32 - 0.5 * dt * vy[i] * inv_dy).clamp(0.0, (ny - 1) as f32);
                    let mz = (z as f32 - 0.5 * dt * vz[i] * inv_dz).clamp(0.0, (nz - 1) as f32);
                    let vmx = sample_grid_trilinear(nx, ny, nz, vx, mx, my, mz);
                    let vmy = sample_grid_trilinear(nx, ny, nz, vy, mx, my, mz);
                    let vmz = sample_grid_trilinear(nx, ny, nz, vz, mx, my, mz);
                    (dt * vmx * inv_dx, dt * vmy * inv_dy, dt * vmz * inv_dz)
                };
                for z in 0..nz {
                    for y in 0..ny {
                        for x in 0..nx {
                            let i = grid_idx(nx, ny, x, y, z);
                            let (ox, oy, oz) = rk2_offset(x, y, z, i);
                            let bx = x as f32 - ox;
                            let by = y as f32 - oy;
                            let bz = z as f32 - oz;
                            phi_hat[i] = sample_grid_trilinear(nx, ny, nz, src, bx, by, bz);
                        }
                    }
                }
                // Backward trace + BFECC error correction, clamped to donor cell extrema.
                for z in 0..nz {
                    for y in 0..ny {
                        for x in 0..nx {
                            let i = grid_idx(nx, ny, x, y, z);
                            let (ox, oy, oz) = rk2_offset(x, y, z, i);
                            let bx = (x as f32 - ox).clamp(0.0, (nx - 1) as f32);
                            let by = (y as f32 - oy).clamp(0.0, (ny - 1) as f32);
                            let bz = (z as f32 - oz).clamp(0.0, (nz - 1) as f32);
                            let rx = x as f32 + ox;
                            let ry = y as f32 + oy;
                            let rz = z as f32 + oz;
                            let phi_rev = sample_grid_trilinear(nx, ny, nz, &phi_hat, rx, ry, rz);
                            let corr = phi_hat[i] + 0.5 * (src[i] - phi_rev);

                            let x0 = (bx.floor() as usize).min(nx - 1);
                            let y0 = (by.floor() as usize).min(ny - 1);
                            let z0 = (bz.floor() as usize).min(nz - 1);
                            let x1 = (x0 + 1).min(nx - 1);
                            let y1 = (y0 + 1).min(ny - 1);
                            let z1 = (z0 + 1).min(nz - 1);
                            let mut vmin = f32::INFINITY;
                            let mut vmax = f32::NEG_INFINITY;
                            for zz in [z0, z1] {
                                for yy in [y0, y1] {
                                    for xx in [x0, x1] {
                                        let v = src[grid_idx(nx, ny, xx, yy, zz)];
                                        vmin = vmin.min(v);
                                        vmax = vmax.max(v);
                                    }
                                }
                            }
                            let val = corr.clamp(vmin, vmax) * decay;
                            dst[i] = if non_neg { val.max(0.0) } else { val };
                        }
                    }
                }
            };

        advect_maccormack(&vx_cur, &mut self.vel_x, &vx_cur, &vy_cur, &vz_cur, 0.995, false);
        advect_maccormack(&vy_cur, &mut self.vel_y, &vx_cur, &vy_cur, &vz_cur, 0.995, false);
        advect_maccormack(&vz_cur, &mut self.vel_z, &vx_cur, &vy_cur, &vz_cur, 0.995, false);

        self.project_velocity(dx, dy, dz);

        let d_decay = (-self.config.dissipation * dt).exp();
        let t_decay = (-self.config.cooling * dt).exp();
        let vx_f = self.vel_x.clone();
        let vy_f = self.vel_y.clone();
        let vz_f = self.vel_z.clone();

        advect_maccormack(&self.density, &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay, true);
        self.density.copy_from_slice(&self.scratch);

        advect_maccormack(&self.temperature, &mut self.scratch, &vx_f, &vy_f, &vz_f, t_decay, true);
        self.temperature.copy_from_slice(&self.scratch);

        advect_maccormack(&self.fuel, &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay, true);
        self.fuel.copy_from_slice(&self.scratch);

        // K-SIM7 RGB color advection (same decay as density).
        advect_maccormack(&self.color_r.clone(), &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay, true);
        self.color_r.copy_from_slice(&self.scratch);
        advect_maccormack(&self.color_g.clone(), &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay, true);
        self.color_g.copy_from_slice(&self.scratch);
        advect_maccormack(&self.color_b.clone(), &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay, true);
        self.color_b.copy_from_slice(&self.scratch);

        self.apply_boundary_conditions();
    }

    /// K-SIM7 open borders: closed faces zero the normal velocity;
    /// open top/bottom/sides preserve outflow there.
    fn apply_boundary_conditions(&mut self) {
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        if !self.config.open_bottom {
            for z in 0..nz {
                for x in 0..nx {
                    self.vel_y[grid_idx(nx, ny, x, 0, z)] = 0.0;
                }
            }
        }
        if !self.config.open_top {
            for z in 0..nz {
                for x in 0..nx {
                    self.vel_y[grid_idx(nx, ny, x, ny - 1, z)] = 0.0;
                }
            }
        }
        if !self.config.open_sides {
            for z in 0..nz {
                for y in 0..ny {
                    self.vel_x[grid_idx(nx, ny, 0, y, z)] = 0.0;
                    self.vel_x[grid_idx(nx, ny, nx - 1, y, z)] = 0.0;
                }
            }
            for y in 0..ny {
                for x in 0..nx {
                    self.vel_z[grid_idx(nx, ny, x, y, 0)] = 0.0;
                    self.vel_z[grid_idx(nx, ny, x, y, nz - 1)] = 0.0;
                }
            }
        }
    }

    /// K-SIM7 adaptive domain: crops the grid (dims + all fields) to the
    /// active density AABB expanded by `margin_cells`, preserving the
    /// world-space mapping of retained cells exactly. `orig_min/max`
    /// clamp the result to the original domain. Empty grid: no-op.
    /// Returns true if the grid was cropped.
    pub fn adapt_bounds(
        &mut self,
        orig_min: [f32; 3],
        orig_max: [f32; 3],
        margin_cells: f32,
        threshold: f32,
    ) -> bool {
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let dims = [self.nx, self.ny, self.nz];
        let cell = [
            ((bmax[0] - bmin[0]) / dims[0] as f32).max(1e-6),
            ((bmax[1] - bmin[1]) / dims[1] as f32).max(1e-6),
            ((bmax[2] - bmin[2]) / dims[2] as f32).max(1e-6),
        ];
        let (mut lo, mut hi) = ([usize::MAX; 3], [0usize; 3]);
        let mut any = false;
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    if self.density[self.idx(x, y, z)] > threshold {
                        any = true;
                        lo[0] = lo[0].min(x);
                        lo[1] = lo[1].min(y);
                        lo[2] = lo[2].min(z);
                        hi[0] = hi[0].max(x);
                        hi[1] = hi[1].max(y);
                        hi[2] = hi[2].max(z);
                    }
                }
            }
        }
        if !any {
            return false;
        }
        let m = margin_cells.ceil().max(0.0) as usize;
        let mut wlo = [0usize; 3];
        let mut whi = [0usize; 3];
        for a in 0..3 {
            wlo[a] = lo[a].saturating_sub(m);
            whi[a] = (hi[a] + m).min(dims[a] - 1);
            // Clamp window corners inside the original domain (world space).
            while wlo[a] < dims[a] - 1 && bmin[a] + wlo[a] as f32 * cell[a] < orig_min[a] {
                wlo[a] += 1;
            }
            while whi[a] > 0 && bmin[a] + (whi[a] as f32 + 1.0) * cell[a] > orig_max[a] {
                whi[a] -= 1;
            }
            if whi[a] < wlo[a] {
                whi[a] = wlo[a];
            }
        }
        let ndims = [whi[0] - wlo[0] + 1, whi[1] - wlo[1] + 1, whi[2] - wlo[2] + 1];
        if ndims == dims && wlo == [0, 0, 0] {
            return false;
        }
        let crop = |src: &[f32]| -> Vec<f32> {
            let mut out = vec![0.0f32; ndims[0] * ndims[1] * ndims[2]];
            for z in 0..ndims[2] {
                for y in 0..ndims[1] {
                    for x in 0..ndims[0] {
                        out[grid_idx(ndims[0], ndims[1], x, y, z)] =
                            src[grid_idx(dims[0], dims[1], wlo[0] + x, wlo[1] + y, wlo[2] + z)];
                    }
                }
            }
            out
        };
        self.ensure_color_fields();
        self.density = crop(&self.density.clone());
        self.temperature = crop(&self.temperature.clone());
        self.fuel = crop(&self.fuel.clone());
        self.vel_x = crop(&self.vel_x.clone());
        self.vel_y = crop(&self.vel_y.clone());
        self.vel_z = crop(&self.vel_z.clone());
        self.color_r = crop(&self.color_r.clone());
        self.color_g = crop(&self.color_g.clone());
        self.color_b = crop(&self.color_b.clone());
        self.pressure = crop(&self.pressure.clone());
        self.divergence = crop(&self.divergence.clone());
        self.scratch = crop(&self.scratch.clone());
        self.nx = ndims[0];
        self.ny = ndims[1];
        self.nz = ndims[2];
        self.config.dims = ndims;
        for a in 0..3 {
            self.config.bounds_min[a] = bmin[a] + wlo[a] as f32 * cell[a];
            self.config.bounds_max[a] = bmin[a] + (whi[a] as f32 + 1.0) * cell[a];
        }
        true
    }

    fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x8da6b343)
            ^ (y as u32).wrapping_mul(0xd8163841)
            ^ (z as u32).wrapping_mul(0xcb1ab31f)
            ^ seed.wrapping_mul(0x9e3779b1);
        h ^= h >> 16;
        h = h.wrapping_mul(0x85ebca6b);
        h ^= h >> 13;
        h = h.wrapping_mul(0xc2b2ae35);
        h ^= h >> 16;
        ((h >> 8) as f32) / 16777216.0
    }

    fn value_noise(&self, px: f32, py: f32, pz: f32, freq: f32, salt: u32) -> f32 {
        let x = px * freq;
        let y = py * freq;
        let z = pz * freq;
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let z0 = z.floor() as i32;
        let tx = (x - x0 as f32).clamp(0.0, 1.0);
        let ty = (y - y0 as f32).clamp(0.0, 1.0);
        let tz = (z - z0 as f32).clamp(0.0, 1.0);
        let sx = tx * tx * (3.0 - 2.0 * tx);
        let sy = ty * ty * (3.0 - 2.0 * ty);
        let sz = tz * tz * (3.0 - 2.0 * tz);
        let seed = self.config.wavelet_seed ^ salt;
        let mut acc = 0.0f32;
        for (dx, wx) in [(0i32, 1.0 - sx), (1i32, sx)] {
            for (dy, wy) in [(0i32, 1.0 - sy), (1i32, sy)] {
                for (dz, wz) in [(0i32, 1.0 - sz), (1i32, sz)] {
                    acc += Self::hash3(x0 + dx, y0 + dy, z0 + dz, seed) * wx * wy * wz;
                }
            }
        }
        acc
    }

    /// K-SIM7 wavelet detail in ~[-1, 1]: 3-octave value noise at
    /// `res_noise`× base grid frequency (deterministic per seed).
    /// Returns 0 when `res_noise <= 1`.
    pub fn wavelet_detail(&self, world_pos: [f32; 3]) -> f32 {
        if self.config.res_noise <= 1 {
            return 0.0;
        }
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let cell = ((bmax[0] - bmin[0]) / self.nx as f32
            + (bmax[1] - bmin[1]) / self.ny as f32
            + (bmax[2] - bmin[2]) / self.nz as f32)
            / 3.0;
        let base_freq = self.config.res_noise as f32 / cell.max(1e-6);
        let n = self.value_noise(world_pos[0], world_pos[1], world_pos[2], base_freq, 1) * 0.55
            + self.value_noise(world_pos[0], world_pos[1], world_pos[2], base_freq * 2.0, 2) * 0.30
            + self.value_noise(world_pos[0], world_pos[1], world_pos[2], base_freq * 4.0, 3) * 0.15;
        n * 2.0 - 1.0
    }

    /// Density with wavelet up-resolution modulation (base trilinear when off).
    pub fn sample_density_upres(&self, world_pos: [f32; 3]) -> f32 {
        let (base, _) = self.sample_trilinear(world_pos);
        if self.config.res_noise <= 1 || self.config.noise_strength == 0.0 {
            return base;
        }
        let f = (1.0 + self.config.noise_strength * self.wavelet_detail(world_pos)).max(0.0);
        base * f
    }

    /// Velocity with wavelet perturbation (base trilinear grid coords).
    pub fn sample_velocity_upres(&self, world_pos: [f32; 3]) -> [f32; 3] {
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let ext = [
            (bmax[0] - bmin[0]).max(1e-4),
            (bmax[1] - bmin[1]).max(1e-4),
            (bmax[2] - bmin[2]).max(1e-4),
        ];
        let u = (world_pos[0] - bmin[0]) / ext[0];
        let v = (world_pos[1] - bmin[1]) / ext[1];
        let w = (world_pos[2] - bmin[2]) / ext[2];
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&w) {
            return [0.0; 3];
        }
        let gx = u * (self.nx - 1) as f32;
        let gy = v * (self.ny - 1) as f32;
        let gz = w * (self.nz - 1) as f32;
        let mut vel = [
            self.sample_field(&self.vel_x, gx, gy, gz),
            self.sample_field(&self.vel_y, gx, gy, gz),
            self.sample_field(&self.vel_z, gx, gy, gz),
        ];
        if self.config.res_noise > 1 && self.config.noise_strength != 0.0 {
            let s = self.config.noise_strength;
            vel[0] += self.wavelet_detail(world_pos) * s;
            vel[1] += self.wavelet_detail([world_pos[1], world_pos[2], world_pos[0]]) * s;
            vel[2] += self.wavelet_detail([world_pos[2], world_pos[0], world_pos[1]]) * s;
        }
        vel
    }

    /// K-SIM7 RGB smoke color at world position (trilinear; zeros if legacy).
    pub fn sample_color_trilinear(&self, world_pos: [f32; 3]) -> [f32; 3] {
        if self.color_r.len() != self.nx * self.ny * self.nz {
            return [0.0; 3];
        }
        let bmin = self.config.bounds_min;
        let bmax = self.config.bounds_max;
        let ext = [
            (bmax[0] - bmin[0]).max(1e-4),
            (bmax[1] - bmin[1]).max(1e-4),
            (bmax[2] - bmin[2]).max(1e-4),
        ];
        let u = (world_pos[0] - bmin[0]) / ext[0];
        let v = (world_pos[1] - bmin[1]) / ext[1];
        let w = (world_pos[2] - bmin[2]) / ext[2];
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&w) {
            return [0.0; 3];
        }
        let gx = u * (self.nx - 1) as f32;
        let gy = v * (self.ny - 1) as f32;
        let gz = w * (self.nz - 1) as f32;
        [
            self.sample_field(&self.color_r, gx, gy, gz).max(0.0),
            self.sample_field(&self.color_g, gx, gy, gz).max(0.0),
            self.sample_field(&self.color_b, gx, gy, gz).max(0.0),
        ]
    }

    fn project_velocity(&mut self, dx: f32, dy: f32, dz: f32) {
        self.divergence.fill(0.0);
        self.pressure.fill(0.0);
        // MAC staggered face velocities (nx+1, ny, nz), (nx, ny+1, nz), (nx, ny, nz+1)
        // to eliminate collocated checkerboard pressure decoupling.
        let mut mac_u = vec![0.0f32; (self.nx + 1) * self.ny * self.nz];
        let mut mac_v = vec![0.0f32; self.nx * (self.ny + 1) * self.nz];
        let mut mac_w = vec![0.0f32; self.nx * self.ny * (self.nz + 1)];
        let u_idx = |x: usize, y: usize, z: usize| (z * self.ny + y) * (self.nx + 1) + x;
        let v_idx = |x: usize, y: usize, z: usize| (z * (self.ny + 1) + y) * self.nx + x;
        let w_idx = |x: usize, y: usize, z: usize| (z * self.ny + y) * self.nx + x;

        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 1..self.nx {
                    mac_u[u_idx(x, y, z)] =
                        0.5 * (self.vel_x[self.idx(x - 1, y, z)] + self.vel_x[self.idx(x, y, z)]);
                }
            }
        }
        for z in 0..self.nz {
            for y in 1..self.ny {
                for x in 0..self.nx {
                    mac_v[v_idx(x, y, z)] =
                        0.5 * (self.vel_y[self.idx(x, y - 1, z)] + self.vel_y[self.idx(x, y, z)]);
                }
            }
        }
        for z in 1..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    mac_w[w_idx(x, y, z)] =
                        0.5 * (self.vel_z[self.idx(x, y, z - 1)] + self.vel_z[self.idx(x, y, z)]);
                }
            }
        }

        let inv_dx = 1.0 / dx.max(1e-6);
        let inv_dy = 1.0 / dy.max(1e-6);
        let inv_dz = 1.0 / dz.max(1e-6);
        for z in 1..(self.nz - 1) {
            for y in 1..(self.ny - 1) {
                for x in 1..(self.nx - 1) {
                    let i = self.idx(x, y, z);
                    let dvx = (mac_u[u_idx(x + 1, y, z)] - mac_u[u_idx(x, y, z)]) * inv_dx;
                    let dvy = (mac_v[v_idx(x, y + 1, z)] - mac_v[v_idx(x, y, z)]) * inv_dy;
                    let dvz = (mac_w[w_idx(x, y, z + 1)] - mac_w[w_idx(x, y, z)]) * inv_dz;
                    self.divergence[i] = dvx + dvy + dvz;
                }
            }
        }

        // MIC(0)-PCG anisotropic Poisson pressure solver with Neumann/Dirichlet BC.
        let ax = inv_dx * inv_dx;
        let ay = inv_dy * inv_dy;
        let az = inv_dz * inv_dz;
        let iters = self.config.pressure_iters.clamp(16, 256);
        let n = self.nx * self.ny * self.nz;
        let mut grid = super::pcg::PoissonGrid3D::new([self.nx, self.ny, self.nz]);
        let mut rhs = vec![0.0f32; n];
        let has_dirichlet =
            self.config.open_sides || self.config.open_bottom || self.config.open_top;
        for z in 1..(self.nz - 1) {
            for y in 1..(self.ny - 1) {
                for x in 1..(self.nx - 1) {
                    let i = self.idx(x, y, z);
                    grid.active[i] = true;
                    rhs[i] = -self.divergence[i];
                    let mut diag = 0.0f32;
                    // -X / +X
                    if x > 1 {
                        diag += ax;
                    } else if self.config.open_sides {
                        diag += ax;
                    }
                    if x + 1 < self.nx - 1 {
                        diag += ax;
                        grid.a_px[i] = ax;
                    } else if self.config.open_sides {
                        diag += ax;
                    }
                    // -Y / +Y
                    if y > 1 {
                        diag += ay;
                    } else if self.config.open_bottom {
                        diag += ay;
                    }
                    if y + 1 < self.ny - 1 {
                        diag += ay;
                        grid.a_py[i] = ay;
                    } else if self.config.open_top {
                        diag += ay;
                    }
                    // -Z / +Z
                    if z > 1 {
                        diag += az;
                    } else if self.config.open_sides {
                        diag += az;
                    }
                    if z + 1 < self.nz - 1 {
                        diag += az;
                        grid.a_pz[i] = az;
                    } else if self.config.open_sides {
                        diag += az;
                    }
                    grid.adiag[i] = diag;
                }
            }
        }
        if !has_dirichlet {
            let mut sum = 0.0f64;
            let mut cnt = 0usize;
            for i in 0..n {
                if grid.active[i] {
                    sum += rhs[i] as f64;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                let mean = (sum / cnt as f64) as f32;
                for i in 0..n {
                    if grid.active[i] {
                        rhs[i] -= mean;
                    }
                }
            }
        }
        grid.solve_pcg(&rhs, &mut self.pressure, iters, 1e-5);
        // Populate outer boundary ghost pressure for MAC face gradient subtraction.
        for z in 0..self.nz {
            for y in 0..self.ny {
                let p_lo = if self.config.open_sides { 0.0 } else { self.pressure[self.idx(1, y, z)] };
                let p_hi = if self.config.open_sides { 0.0 } else { self.pressure[self.idx(self.nx - 2, y, z)] };
                let i0 = self.idx(0, y, z);
                let i1 = self.idx(self.nx - 1, y, z);
                self.pressure[i0] = p_lo;
                self.pressure[i1] = p_hi;
            }
        }
        for z in 0..self.nz {
            for x in 0..self.nx {
                let p_lo = if self.config.open_bottom { 0.0 } else { self.pressure[self.idx(x, 1, z)] };
                let p_hi = if self.config.open_top { 0.0 } else { self.pressure[self.idx(x, self.ny - 2, z)] };
                let i0 = self.idx(x, 0, z);
                let i1 = self.idx(x, self.ny - 1, z);
                self.pressure[i0] = p_lo;
                self.pressure[i1] = p_hi;
            }
        }
        for y in 0..self.ny {
            for x in 0..self.nx {
                let p_lo = if self.config.open_sides { 0.0 } else { self.pressure[self.idx(x, y, 1)] };
                let p_hi = if self.config.open_sides { 0.0 } else { self.pressure[self.idx(x, y, self.nz - 2)] };
                let i0 = self.idx(x, y, 0);
                let i1 = self.idx(x, y, self.nz - 1);
                self.pressure[i0] = p_lo;
                self.pressure[i1] = p_hi;
            }
        }

        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 1..self.nx {
                    let gp = (self.pressure[self.idx(x, y, z)] - self.pressure[self.idx(x - 1, y, z)]) * inv_dx;
                    mac_u[u_idx(x, y, z)] -= gp;
                }
            }
        }
        for z in 0..self.nz {
            for y in 1..self.ny {
                for x in 0..self.nx {
                    let gp = (self.pressure[self.idx(x, y, z)] - self.pressure[self.idx(x, y - 1, z)]) * inv_dy;
                    mac_v[v_idx(x, y, z)] -= gp;
                }
            }
        }
        for z in 1..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    let gp = (self.pressure[self.idx(x, y, z)] - self.pressure[self.idx(x, y, z - 1)]) * inv_dz;
                    mac_w[w_idx(x, y, z)] -= gp;
                }
            }
        }

        for z in 1..(self.nz - 1) {
            for y in 1..(self.ny - 1) {
                for x in 1..(self.nx - 1) {
                    let i = self.idx(x, y, z);
                    // Subtract centered MAC face gradient average without smoothing cell velocities.
                    let gp_x = 0.5
                        * (self.pressure[self.idx(x + 1, y, z)]
                            - self.pressure[self.idx(x - 1, y, z)])
                        * inv_dx;
                    let gp_y = 0.5
                        * (self.pressure[self.idx(x, y + 1, z)]
                            - self.pressure[self.idx(x, y - 1, z)])
                        * inv_dy;
                    let gp_z = 0.5
                        * (self.pressure[self.idx(x, y, z + 1)]
                            - self.pressure[self.idx(x, y, z - 1)])
                        * inv_dz;
                    self.vel_x[i] -= gp_x;
                    self.vel_y[i] -= gp_y;
                    self.vel_z[i] -= gp_z;
                }
            }
        }
    }

    /// Exports `(dims, bounds_min, bounds_max, density, temperature)` for CPU/GPU volumetric renderers.
    pub fn export_voxel_data(&self) -> ([usize; 3], [f32; 3], [f32; 3], Vec<f32>, Vec<f32>) {
        (
            [self.nx, self.ny, self.nz],
            self.config.bounds_min,
            self.config.bounds_max,
            self.density.clone(),
            self.temperature.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_grid_buoyant_plume_rises_and_combusts_fuel() {
        let mut grid = VolumeGrid3D::new(VolumeSimConfig {
            dims: [12, 18, 12],
            bounds_min: [-0.6, 0.0, -0.6],
            bounds_max: [0.6, 1.8, 0.6],
            ..Default::default()
        });
        let emitter = VolumeEmitter {
            center: [0.0, 0.25, 0.0],
            radius: 0.22,
            density_rate: 4.0,
            temperature_target: 3.5,
            fuel_rate: 2.5,
            velocity: [0.0, 0.8, 0.0],
            color: [0.8, 0.3, 0.1],
        };
        for _ in 0..24 {
            grid.step(1.0 / 30.0, &[emitter.clone()]);
        }
        let (d_low, t_low) = grid.sample_trilinear([0.0, 0.28, 0.0]);
        let (d_mid, t_mid) = grid.sample_trilinear([0.0, 0.95, 0.0]);
        assert!(d_low > 0.2 && t_low > 0.5);
        assert!(d_mid > 0.05 && t_mid > 0.1, "smoke+heat plume must rise: d_mid={d_mid}, t_mid={t_mid}");
        assert!(grid.density.iter().all(|v| v.is_finite() && *v >= 0.0));
    }

    fn small_grid(extra: VolumeSimConfig) -> VolumeGrid3D {
        let _ = extra;
        VolumeGrid3D::new(VolumeSimConfig {
            dims: [10, 14, 10],
            bounds_min: [-0.5, 0.0, -0.5],
            bounds_max: [0.5, 1.4, 0.5],
            ..Default::default()
        })
    }

    #[test]
    fn kmot_sim7_cfl_and_dissolve_slow() {
        let mut grid = small_grid(VolumeSimConfig::default());
        // Zero velocity -> timesteps_min.
        assert_eq!(grid.cfl_timesteps(1.0 / 30.0), 1);
        // Strong velocity -> clamped to timesteps_max (default 4).
        for v in grid.vel_x.iter_mut() {
            *v = 30.0;
        }
        let n = grid.cfl_timesteps(0.05);
        assert_eq!(n, grid.config.timesteps_max, "CFL must clamp to timesteps_max");
        for v in grid.vel_x.iter_mut() {
            *v = 0.0;
        }
        // Dissolve slow decays density monotonically (no emitters, no flow).
        let mut slow = small_grid(VolumeSimConfig::default());
        slow.config.dissolve_slow = true;
        slow.config.dissolve_speed = 2.0;
        slow.config.dissipation = 0.0;
        for d in slow.density.iter_mut() {
            *d = 1.0;
        }
        let d0 = slow.density.iter().sum::<f32>();
        slow.step(1.0 / 30.0, &[]);
        let d1 = slow.density.iter().sum::<f32>();
        // Per-substep factor 1/(1+2*dt_sub): strictly less, still positive.
        assert!(d1 < d0 && d1 > 0.0, "dissolve slow must decay: {d0} -> {d1}");
        // Dissolve off + dissipation off: density unchanged by decay (advection of uniform field).
        let mut plain = small_grid(VolumeSimConfig::default());
        plain.config.dissipation = 0.0;
        for d in plain.density.iter_mut() {
            *d = 1.0;
        }
        plain.step(1.0 / 30.0, &[]);
        let p1 = plain.density.iter().sum::<f32>();
        assert!((p1 - d0).abs() < 1e-3, "without dissolve/dissipation uniform density persists: {p1}");
        assert!(d1 < p1 - 1e-3);
    }

    #[test]
    fn kmot_sim7_wavelet_upres_and_color() {
        let mut cfg = VolumeSimConfig {
            dims: [10, 14, 10],
            bounds_min: [-0.5, 0.0, -0.5],
            bounds_max: [0.5, 1.4, 0.5],
            res_noise: 2,
            noise_strength: 0.8,
            ..Default::default()
        };
        let mut grid = VolumeGrid3D::new(cfg.clone());
        // Wavelet off returns base exactly.
        cfg.res_noise = 1;
        let plain = VolumeGrid3D::new(cfg);
        let pos = [0.03, 0.35, -0.02];
        assert_eq!(grid.sample_density_upres(pos), grid.sample_density_upres(pos));
        assert_eq!(plain.sample_density_upres(pos), plain.sample_trilinear(pos).0);
        // Detail varies sub-grid and is deterministic.
        let d1 = grid.wavelet_detail(pos);
        let d2 = grid.wavelet_detail([pos[0] + 0.01, pos[1], pos[2]]);
        assert!((d1 - d2).abs() > 1e-4, "wavelet detail must vary sub-grid: {d1} vs {d2}");
        assert_eq!(d1, grid.wavelet_detail(pos), "wavelet must be deterministic");
        // Colored smoke: emitter color appears near the source.
        let emitter = VolumeEmitter {
            center: [0.0, 0.2, 0.0],
            radius: 0.2,
            density_rate: 5.0,
            temperature_target: 0.0,
            fuel_rate: 0.0,
            velocity: [0.0, 0.0, 0.0],
            color: [0.9, 0.2, 0.05],
        };
        for _ in 0..10 {
            grid.step(1.0 / 30.0, &[emitter.clone()]);
        }
        let col = grid.sample_color_trilinear([0.0, 0.2, 0.0]);
        assert!(col[0] > 0.5 && col[1] < 0.45 && col[2] < 0.2, "red smoke color must dominate: {col:?}");
        let up = grid.sample_density_upres([0.0, 0.2, 0.0]);
        let base = grid.sample_trilinear([0.0, 0.2, 0.0]).0;
        assert!(base > 0.1);
        assert!(up > 0.0 && (up - base).abs() > 1e-6, "upres must modulate density: base={base} up={up}");
        assert!(grid.sample_velocity_upres(pos).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn kmot_sim7_adaptive_domain_and_open_borders() {
        let orig_min = [-0.5, 0.0, -0.5];
        let orig_max = [0.5, 1.4, 0.5];
        let mut grid = VolumeGrid3D::new(VolumeSimConfig {
            dims: [10, 14, 10],
            bounds_min: orig_min,
            bounds_max: orig_max,
            ..Default::default()
        });
        // Dense blob only in lower-center region.
        let emitter = VolumeEmitter {
            center: [0.0, 0.25, 0.0],
            radius: 0.15,
            density_rate: 6.0,
            temperature_target: 0.0,
            fuel_rate: 0.0,
            velocity: [0.0, 0.0, 0.0],
            color: [0.0; 3],
        };
        for _ in 0..8 {
            grid.step(1.0 / 30.0, &[emitter.clone()]);
        }
        let changed = grid.adapt_bounds(orig_min, orig_max, 2.0, 1e-3);
        assert!(changed, "bounds must shrink around blob");
        assert!(grid.config.bounds_max[1] < 1.0, "top must shrink: {:?}", grid.config.bounds_max);
        assert!(grid.config.bounds_min[1] >= 0.0);
        let (d, _) = grid.sample_trilinear([0.0, 0.25, 0.0]);
        assert!(d > 0.05, "blob must remain sampleable after adapt: {d}");
        // Empty grid: adapt is a no-op (bounds preserved).
        let mut empty = VolumeGrid3D::new(VolumeSimConfig {
            dims: [10, 14, 10],
            bounds_min: orig_min,
            bounds_max: orig_max,
            ..Default::default()
        });
        let changed2 = empty.adapt_bounds(orig_min, orig_max, 2.0, 1e-3);
        assert!(!changed2, "empty grid must not be cropped");
        assert_eq!(empty.config.bounds_min, orig_min);
        assert_eq!(empty.config.bounds_max, orig_max);

        // Open borders: closed top zeroes top-layer vel_y; open preserves it.
        let mut closed = small_grid(VolumeSimConfig::default());
        for v in closed.vel_y.iter_mut() {
            *v = 5.0;
        }
        closed.step(1.0 / 30.0, &[]);
        let top_closed = (0..closed.nx).all(|x| closed.vel_y[closed.idx(x, closed.ny - 1, 0)] == 0.0)
            && (0..closed.nz).all(|z| closed.vel_y[closed.idx(0, closed.ny - 1, z)] == 0.0);
        assert!(top_closed, "closed top must zero normal velocity after step");
        let mut open_cfg = VolumeSimConfig::default();
        open_cfg.open_top = true;
        let mut open = VolumeGrid3D::new(VolumeSimConfig {
            dims: [10, 14, 10],
            bounds_min: [-0.5, 0.0, -0.5],
            bounds_max: [0.5, 1.4, 0.5],
            open_top: true,
            ..Default::default()
        });
        let _ = open_cfg;
        for v in open.vel_y.iter_mut() {
            *v = 5.0;
        }
        open.step(1.0 / 30.0, &[]);
        let top_open_any = (0..open.nx).any(|x| open.vel_y[open.idx(x, open.ny - 1, 0)] != 0.0);
        assert!(top_open_any, "open top must preserve outflow velocity");
    }

    #[test]
    fn kmot_sim7_flame_vorticity_changes_flow() {
        let emitter = VolumeEmitter {
            center: [0.0, 0.3, 0.0],
            radius: 0.25,
            density_rate: 3.0,
            temperature_target: 4.0,
            fuel_rate: 1.0,
            velocity: [1.5, 0.5, 0.0],
            color: [0.0; 3],
        };
        let mk = |fv: f32| {
            let mut g = VolumeGrid3D::new(VolumeSimConfig {
                dims: [10, 14, 10],
                bounds_min: [-0.5, 0.0, -0.5],
                bounds_max: [0.5, 1.4, 0.5],
                flame_vorticity: fv,
                vorticity_eps: 1.2,
                ..Default::default()
            });
            for _ in 0..10 {
                g.step(1.0 / 30.0, &[emitter.clone()]);
            }
            g
        };
        let a = mk(0.0);
        let b = mk(3.0);
        assert_ne!(a.vel_x, b.vel_x, "flame vorticity must alter the flow field");
        assert!(b.vel_x.iter().all(|v| v.is_finite()) && b.density.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn maccormack_preserves_smoke_plume_peak_and_pcg_projects_divergence() {
        let mut grid = VolumeGrid3D::new(VolumeSimConfig {
            dims: [12, 16, 12],
            bounds_min: [-0.6, 0.0, -0.6],
            bounds_max: [0.6, 1.6, 0.6],
            dissipation: 0.0,
            cooling: 0.0,
            open_top: true,
            ..Default::default()
        });
        // Check MAC divergence reduction after PCG projection and staggered->collocated sync.
        for z in 0..grid.nz {
            for y in 0..grid.ny {
                for x in 0..grid.nx {
                    let i = grid.idx(x, y, z);
                    let px = (x as f32 / (grid.nx - 1) as f32) * std::f32::consts::PI;
                    let py = (y as f32 / (grid.ny - 1) as f32) * std::f32::consts::PI;
                    let pz = (z as f32 / (grid.nz - 1) as f32) * std::f32::consts::PI;
                    grid.vel_x[i] = (px.sin() * py.sin() * pz.sin()) * 2.0;
                    grid.vel_y[i] = 0.8;
                    grid.vel_z[i] = 0.0;
                }
            }
        }
        let (dx, dy, dz) = (0.1f32, 0.1f32, 0.1f32);
        grid.project_velocity(dx, dy, dz);
        let div0 = grid.divergence.iter().map(|d| d.abs()).fold(0.0f32, f32::max);
        grid.project_velocity(dx, dy, dz);
        let mut div1 = 0.0f32;
        for z in 2..(grid.nz - 2) {
            for y in 2..(grid.ny - 2) {
                for x in 2..(grid.nx - 2) {
                    div1 = div1.max(grid.divergence[grid.idx(x, y, z)].abs());
                }
            }
        }
        assert!(
            div0 > 1.0 && div1 < div0 * 0.06,
            "MIC(0)-PCG must strongly project interior MAC divergence: {div0} -> {div1}"
        );

        // Clamped MacCormack transport of a Gaussian puff preserves peak amplitude sharply.
        let mut adv = VolumeGrid3D::new(VolumeSimConfig {
            dims: [12, 16, 12],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [1.2, 1.6, 1.2],
            dissipation: 0.0,
            cooling: 0.0,
            buoyancy_alpha: 0.0,
            buoyancy_beta: 0.0,
            vorticity_eps: 0.0,
            open_top: true,
            open_bottom: true,
            open_sides: true,
            ..Default::default()
        });
        for z in 0..adv.nz {
            for y in 0..adv.ny {
                for x in 0..adv.nx {
                    let i = adv.idx(x, y, z);
                    adv.vel_y[i] = 0.6;
                    let dxp = x as f32 - 5.5;
                    let dyp = y as f32 - 4.0;
                    let dzp = z as f32 - 5.5;
                    adv.density[i] = (-0.5 * (dxp * dxp + dyp * dyp + dzp * dzp)).exp();
                }
            }
        }
        let peak0 = adv.density.iter().copied().fold(0.0f32, f32::max);
        for _ in 0..6 {
            adv.step(1.0 / 60.0, &[]);
        }
        let peak1 = adv.density.iter().copied().fold(0.0f32, f32::max);
        assert!(peak1 > peak0 * 0.72, "clamped MacCormack must retain puff peak ({peak0} -> {peak1})");
    }
}
