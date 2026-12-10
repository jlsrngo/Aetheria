//! Pure-CPU Deterministic 3D Eulerian Smoke, Fire & Fluid Voxel Simulator (`motion::volume_sim`).
//!
//! Mirrors Blender's `intern/mantaflow` core incompressible fluid pipeline strictly inside `motion-core`:
//! - Emitter injection (`density`, `temperature`, `fuel`, `velocity`)
//! - Fuel combustion (`fuel -> heat + soot smoke`)
//! - Thermal buoyancy + vorticity confinement
//! - Divergence-free Jacobi Poisson pressure projection
//! - Semi-Lagrangian trilinear backtrace advection + exponential dissipation/cooling.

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
}

fn default_buoyancy_alpha() -> f32 {
    0.15
}
fn default_buoyancy_beta() -> f32 {
    2.4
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
        let nx = config.dims[0].clamp(4, 64);
        let ny = config.dims[1].clamp(4, 64);
        let nz = config.dims[2].clamp(4, 64);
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

    /// Advances the fluid grid forward by `dt` seconds deterministically.
    pub fn step(&mut self, dt_raw: f32, emitters: &[VolumeEmitter]) {
        let dt = dt_raw.clamp(1e-4, 0.05);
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
                            self.density[i] =
                                (self.density[i] + em.density_rate * dt * falloff).clamp(0.0, 12.0);
                            self.fuel[i] =
                                (self.fuel[i] + em.fuel_rate * dt * falloff).clamp(0.0, 10.0);
                            let t_target = em.temperature_target.max(0.0);
                            if t_target > self.temperature[i] {
                                self.temperature[i] +=
                                    (t_target - self.temperature[i]) * (6.0 * dt * falloff).clamp(0.0, 1.0);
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
                            let scale = eps * dx * w_mag * dt;
                            self.vel_x[i] += nx_v * scale * 0.2;
                            self.vel_y[i] += ny_v * scale * 0.2;
                            self.vel_z[i] += nz_v * scale * 0.2;
                        }
                    }
                }
            }
        }

        // 3. Divergence + Jacobi Poisson pressure projection
        self.project_velocity(dx, dy, dz);

        // 4. Semi-Lagrangian backtrace advection for velocities & scalars
        let inv_dx = 1.0 / dx;
        let inv_dy = 1.0 / dy;
        let inv_dz = 1.0 / dz;
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);

        let advect_scalar =
            |src: &[f32], dst: &mut [f32], vx: &[f32], vy: &[f32], vz: &[f32], decay: f32| {
                for z in 0..nz {
                    for y in 0..ny {
                        for x in 0..nx {
                            let i = grid_idx(nx, ny, x, y, z);
                            let bx = x as f32 - dt * vx[i] * inv_dx;
                            let by = y as f32 - dt * vy[i] * inv_dy;
                            let bz = z as f32 - dt * vz[i] * inv_dz;
                            dst[i] = (sample_grid_trilinear(nx, ny, nz, src, bx, by, bz) * decay)
                                .max(0.0);
                        }
                    }
                }
            };

        let vx_cur = self.vel_x.clone();
        let vy_cur = self.vel_y.clone();
        let vz_cur = self.vel_z.clone();
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = grid_idx(nx, ny, x, y, z);
                    let bx = x as f32 - dt * vx_cur[i] * inv_dx;
                    let by = y as f32 - dt * vy_cur[i] * inv_dy;
                    let bz = z as f32 - dt * vz_cur[i] * inv_dz;
                    self.vel_x[i] =
                        sample_grid_trilinear(nx, ny, nz, &vx_cur, bx, by, bz) * 0.995;
                    self.vel_y[i] =
                        sample_grid_trilinear(nx, ny, nz, &vy_cur, bx, by, bz) * 0.995;
                    self.vel_z[i] =
                        sample_grid_trilinear(nx, ny, nz, &vz_cur, bx, by, bz) * 0.995;
                }
            }
        }

        self.project_velocity(dx, dy, dz);

        let d_decay = (-self.config.dissipation * dt).exp();
        let t_decay = (-self.config.cooling * dt).exp();
        let vx_f = self.vel_x.clone();
        let vy_f = self.vel_y.clone();
        let vz_f = self.vel_z.clone();

        advect_scalar(
            &self.density,
            &mut self.scratch,
            &vx_f,
            &vy_f,
            &vz_f,
            d_decay,
        );
        self.density.copy_from_slice(&self.scratch);

        advect_scalar(
            &self.temperature,
            &mut self.scratch,
            &vx_f,
            &vy_f,
            &vz_f,
            t_decay,
        );
        self.temperature.copy_from_slice(&self.scratch);

        advect_scalar(&self.fuel, &mut self.scratch, &vx_f, &vy_f, &vz_f, d_decay);
        self.fuel.copy_from_slice(&self.scratch);
    }

    fn project_velocity(&mut self, dx: f32, dy: f32, dz: f32) {
        self.divergence.fill(0.0);
        self.pressure.fill(0.0);
        let h2 = (dx * dx + dy * dy + dz * dz) / 3.0;
        for z in 1..(self.nz - 1) {
            for y in 1..(self.ny - 1) {
                for x in 1..(self.nx - 1) {
                    let i = self.idx(x, y, z);
                    let dvx = (self.vel_x[self.idx(x + 1, y, z)]
                        - self.vel_x[self.idx(x - 1, y, z)])
                        / (2.0 * dx);
                    let dvy = (self.vel_y[self.idx(x, y + 1, z)]
                        - self.vel_y[self.idx(x, y - 1, z)])
                        / (2.0 * dy);
                    let dvz = (self.vel_z[self.idx(x, y, z + 1)]
                        - self.vel_z[self.idx(x, y, z - 1)])
                        / (2.0 * dz);
                    self.divergence[i] = dvx + dvy + dvz;
                }
            }
        }
        let iters = self.config.pressure_iters.clamp(4, 48);
        for _ in 0..iters {
            for z in 1..(self.nz - 1) {
                for y in 1..(self.ny - 1) {
                    for x in 1..(self.nx - 1) {
                        let i = self.idx(x, y, z);
                        let sum = self.pressure[self.idx(x + 1, y, z)]
                            + self.pressure[self.idx(x - 1, y, z)]
                            + self.pressure[self.idx(x, y + 1, z)]
                            + self.pressure[self.idx(x, y - 1, z)]
                            + self.pressure[self.idx(x, y, z + 1)]
                            + self.pressure[self.idx(x, y, z - 1)];
                        self.scratch[i] = (sum - h2 * self.divergence[i]) / 6.0;
                    }
                }
            }
            self.pressure.copy_from_slice(&self.scratch);
        }
        for z in 1..(self.nz - 1) {
            for y in 1..(self.ny - 1) {
                for x in 1..(self.nx - 1) {
                    let i = self.idx(x, y, z);
                    let px = (self.pressure[self.idx(x + 1, y, z)]
                        - self.pressure[self.idx(x - 1, y, z)])
                        / (2.0 * dx);
                    let py = (self.pressure[self.idx(x, y + 1, z)]
                        - self.pressure[self.idx(x, y - 1, z)])
                        / (2.0 * dy);
                    let pz = (self.pressure[self.idx(x, y, z + 1)]
                        - self.pressure[self.idx(x, y, z - 1)])
                        / (2.0 * dz);
                    self.vel_x[i] -= px;
                    self.vel_y[i] -= py;
                    self.vel_z[i] -= pz;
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
}
