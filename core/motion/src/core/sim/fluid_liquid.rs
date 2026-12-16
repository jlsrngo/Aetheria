//! Mantaflow-class liquid solver (kernel K-SIM5): MAC staggered grid +
//! FLIP/APIC particle transfer, fractional obstacles, pressure Poisson
//! (MIC(0)-preconditioned Conjugate Gradient), viscosity/diffusion,
//! surface tension, fluid guiding, inflow/outflow, narrow-band pressure
//! solve, particle→level-set meshing (canonical 256-case Marching Cubes
//! with welded edge vertices).
//!
//! Blender/Mantaflow semantics reproduced idiomatically (no code copied):
//! - MAC staggered faces; fractional solid fraction per cell → face apertures.
//! - Hybrid transfer: `v_p = pic + flip_ratio·(v_p_old + Δu − pic)`
//!   (ratio 1 = FLIP increment method, 0 = PIC); APIC affine `C` in P2G.
//! - Adaptive substeps from CFL (`ceil(vmax·dt/(h·cfl))`, clamped min/max).
//! - Viscosity coefficient `base·10^-exponent` (water/honey/lava presets).
//! - MIC(0)-PCG Poisson pressure solve on the narrow band (fluid cells dilated by 1).
//! - Level set `phi` from smoothed particle density; surface meshing at
//!   `mesh_upres`× sampling of phi via 256-case Marching Cubes oriented by ∇phi.
//! - Surface tension via mean-curvature force on near-surface particles.
//!
//! Deviations (documented): viscosity is explicit face diffusion;
//! guide field is a set of spherical guide volumes (cursor-curve guiding
//! is left to scene wiring); OpenVDB `.vdb` cache export deferred
//! (phi grid exportable via `phi_grid()`).

use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiquidTransferMode {
    /// PIC/FLIP blend via `flip_ratio`.
    #[default]
    Flip,
    /// APIC affine transfer.
    Apic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquidConfig {
    pub dims: [usize; 3],
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    #[serde(default = "d_cfl")]
    pub cfl_condition: f32,
    #[serde(default = "d_ts_min")]
    pub timesteps_min: u32,
    #[serde(default = "d_ts_max")]
    pub timesteps_max: u32,
    #[serde(default)]
    pub gravity: [f32; 3],
    /// FLIP↔PIC blend 0..1 (1 = pure FLIP).
    #[serde(default = "d_flip")]
    pub flip_ratio: f32,
    #[serde(default)]
    pub transfer_mode: LiquidTransferMode,
    #[serde(default = "d_pressure_iters")]
    pub pressure_iters: usize,
    /// Kinematic viscosity = viscosity_base * 10^-viscosity_exponent.
    #[serde(default = "d_visc_base")]
    pub viscosity_base: f32,
    #[serde(default)]
    pub viscosity_exponent: f32,
    #[serde(default)]
    pub surface_tension: f32,
    #[serde(default = "d_density")]
    pub density: f32,
    /// Target particles per cell inside liquid (for phi normalization).
    #[serde(default = "d_ppc")]
    pub particles_per_cell: f32,
    #[serde(default = "d_upres")]
    pub mesh_upres: u32,
    #[serde(default)]
    pub mesh_smoothen: u32,
    /// Level-set offset for concave/convex shrink/grow of the surface.
    #[serde(default)]
    pub mesh_concave: f32,
    #[serde(default = "d_guide_alpha")]
    pub guide_alpha: f32,
    #[serde(default)]
    pub allow_outflow: bool,
    #[serde(default = "d_true")]
    pub narrow_band: bool,
}

fn d_cfl() -> f32 { 1.0 }
fn d_ts_min() -> u32 { 1 }
fn d_ts_max() -> u32 { 4 }
fn d_flip() -> f32 { 0.95 }
fn d_pressure_iters() -> usize { 64 }
fn d_visc_base() -> f32 { 1e-6 }
fn d_density() -> f32 { 1000.0 }
fn d_ppc() -> f32 { 4.0 }
fn d_upres() -> u32 { 1 }
fn d_guide_alpha() -> f32 { 0.5 }
fn d_true() -> bool { true }

impl Default for LiquidConfig {
    fn default() -> Self {
        Self {
            dims: [16, 16, 16],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [1.0, 1.0, 1.0],
            cfl_condition: d_cfl(),
            timesteps_min: d_ts_min(),
            timesteps_max: d_ts_max(),
            gravity: [0.0, -9.81, 0.0],
            flip_ratio: d_flip(),
            transfer_mode: LiquidTransferMode::Flip,
            pressure_iters: d_pressure_iters(),
            viscosity_base: d_visc_base(),
            viscosity_exponent: 0.0,
            surface_tension: 0.0,
            density: d_density(),
            particles_per_cell: d_ppc(),
            mesh_upres: 1,
            mesh_smoothen: 2,
            mesh_concave: 0.0,
            guide_alpha: d_guide_alpha(),
            allow_outflow: false,
            narrow_band: true,
        }
    }
}

impl LiquidConfig {
    pub fn viscosity(&self) -> f32 {
        self.viscosity_base * 10f32.powf(-self.viscosity_exponent)
    }
    /// Presets matching spec examples (water, honey/syrup, lava).
    pub fn preset_water() -> Self {
        Self { viscosity_base: 1e-6, viscosity_exponent: 0.0, surface_tension: 0.072, ..Default::default() }
    }
    pub fn preset_honey() -> Self {
        Self { viscosity_base: 1e-2, viscosity_exponent: 0.0, ..Default::default() }
    }
    pub fn preset_lava() -> Self {
        Self { viscosity_base: 1e-1, viscosity_exponent: 0.0, ..Default::default() }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LiquidParticle {
    pub pos: Vec3,
    pub vel: Vec3,
    /// APIC affine matrix C (row-major 3x3), velocity gradient.
    pub affine: [f32; 9],
}

#[derive(Debug, Clone)]
pub enum SolidShape {
    Box { min: Vec3, max: Vec3, fraction: f32 },
    Sphere { center: Vec3, radius: f32, fraction: f32 },
}

#[derive(Debug, Clone)]
pub struct FlowSource {
    pub center: Vec3,
    pub radius: f32,
    /// Particles per second.
    pub rate: f32,
    pub velocity: Vec3,
}

#[derive(Debug, Clone)]
pub struct GuideVolume {
    pub center: Vec3,
    pub radius: f32,
    pub velocity: Vec3,
}

pub struct LiquidSim {
    pub config: LiquidConfig,
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    ///cell size per axis
    pub dx: Vec3,
    // MAC face velocities
    u: Vec<f32>, // (nx+1)*ny*nz
    v: Vec<f32>, // nx*(ny+1)*nz
    w: Vec<f32>, // nx*ny*(nz+1)
    // solid fraction per cell 0..1
    solid: Vec<f32>,
    pressure: Vec<f32>,
    phi: Vec<f32>,
    pub particles: Vec<LiquidParticle>,
    solids: Vec<SolidShape>,
    sources: Vec<FlowSource>,
    source_accum: Vec<f32>,
    guides: Vec<GuideVolume>,
}

impl std::fmt::Debug for LiquidSim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiquidSim")
            .field("config", &self.config)
            .field("particles", &self.particles.len())
            .finish()
    }
}

impl LiquidSim {
    pub fn new(mut config: LiquidConfig) -> Self {
        config.dims = [
            config.dims[0].clamp(4, 64),
            config.dims[1].clamp(4, 64),
            config.dims[2].clamp(4, 64),
        ];
        let (nx, ny, nz) = (config.dims[0], config.dims[1], config.dims[2]);
        let bmin = Vec3::from_array(config.bounds_min);
        let bmax = Vec3::from_array(config.bounds_max);
        let dx = Vec3::new(
            ((bmax.x - bmin.x) / nx as f32).max(1e-6),
            ((bmax.y - bmin.y) / ny as f32).max(1e-6),
            ((bmax.z - bmin.z) / nz as f32).max(1e-6),
        );
        Self {
            config,
            nx,
            ny,
            nz,
            dx,
            u: vec![0.0; (nx + 1) * ny * nz],
            v: vec![0.0; nx * (ny + 1) * nz],
            w: vec![0.0; nx * ny * (nz + 1)],
            solid: vec![0.0; nx * ny * nz],
            pressure: vec![0.0; nx * ny * nz],
            phi: vec![1.0; nx * ny * nz],
            particles: Vec::new(),
            solids: Vec::new(),
            sources: Vec::new(),
            source_accum: Vec::new(),
            guides: Vec::new(),
        }
    }

    fn cell_idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.ny + y) * self.nx + x
    }
    fn u_idx(&self, x: usize, y: usize, z: usize) -> usize {
        x + (self.nx + 1) * (y + self.ny * z)
    }
    fn v_idx(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.nx * (y + (self.ny + 1) * z)
    }
    fn w_idx(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.nx * (y + self.ny * z)
    }
    fn cell_center(&self, x: usize, y: usize, z: usize) -> Vec3 {
        Vec3::from_array(self.config.bounds_min)
            + Vec3::new(
                (x as f32 + 0.5) * self.dx.x,
                (y as f32 + 0.5) * self.dx.y,
                (z as f32 + 0.5) * self.dx.z,
            )
    }
    fn world_to_cell(&self, p: Vec3) -> (i32, i32, i32) {
        let b = Vec3::from_array(self.config.bounds_min);
        (
            ((p.x - b.x) / self.dx.x).floor() as i32,
            ((p.y - b.y) / self.dx.y).floor() as i32,
            ((p.z - b.z) / self.dx.z).floor() as i32,
        )
    }
    fn open_frac(&self, x: i32, y: i32, z: i32) -> f32 {
        if x < 0 || y < 0 || z < 0 || x >= self.nx as i32 || y >= self.ny as i32 || z >= self.nz as i32 {
            0.0
        } else {
            1.0 - self.solid[self.cell_idx(x as usize, y as usize, z as usize)]
        }
    }
    fn face_aperture_u(&self, x: usize, y: usize, z: usize) -> f32 {
        // face at x (0..nx): between cell x-1 and x
        let l = self.open_frac(x as i32 - 1, y as i32, z as i32);
        let r = self.open_frac(x as i32, y as i32, z as i32);
        if x == 0 || x == self.nx { 0.0 } else { 0.5 * (l + r) }
    }
    fn face_aperture_v(&self, x: usize, y: usize, z: usize) -> f32 {
        let d = self.open_frac(x as i32, y as i32 - 1, z as i32);
        let u = self.open_frac(x as i32, y as i32, z as i32);
        if y == 0 || y == self.ny { 0.0 } else { 0.5 * (d + u) }
    }
    fn face_aperture_w(&self, x: usize, y: usize, z: usize) -> f32 {
        let b = self.open_frac(x as i32, y as i32, z as i32 - 1);
        let f = self.open_frac(x as i32, y as i32, z as i32);
        if z == 0 || z == self.nz { 0.0 } else { 0.5 * (b + f) }
    }

    // ---------- setup API ----------
    pub fn add_particle(&mut self, pos: Vec3, vel: Vec3) {
        self.particles.push(LiquidParticle { pos, vel, affine: [0.0; 9] });
    }

    /// Seeds a jitter-free block of particles with interior spacing.
    pub fn add_block(&mut self, min: Vec3, max: Vec3, spacing: f32, vel: Vec3) {
        let mut p = min;
        while p.x <= max.x + 1e-6 {
            let mut q = p;
            while q.y <= max.y + 1e-6 {
                let mut r = q;
                while r.z <= max.z + 1e-6 {
                    self.add_particle(r, vel);
                    r.z += spacing;
                }
                q.y += spacing;
            }
            p.x += spacing;
        }
    }

    pub fn add_solid_box(&mut self, min: Vec3, max: Vec3, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        self.solids.push(SolidShape::Box { min, max, fraction });
        self.rasterize_solids();
    }

    pub fn add_solid_sphere(&mut self, center: Vec3, radius: f32, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        self.solids.push(SolidShape::Sphere { center, radius, fraction });
        self.rasterize_solids();
    }

    fn rasterize_solids(&mut self) {
        self.solid.iter_mut().for_each(|s| *s = 0.0);
        // 2x2x2 subcell sampling for fractional coverage.
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    let c = self.cell_center(x, y, z);
                    let sub = self.dx * 0.25;
                    let mut inside = 0.0f32;
                    let mut total = 0.0f32;
                    for sx in [-1.0, 1.0] {
                        for sy in [-1.0, 1.0] {
                            for sz in [-1.0, 1.0] {
                                let p = c + Vec3::new(sx * sub.x, sy * sub.y, sz * sub.z);
                                total += 1.0;
                                for s in &self.solids {
                                    let hit = match s {
                                        SolidShape::Box { min, max, .. } => (0..3).all(|a| {
                                            let (v, lo, hi) = ([p.x, p.y, p.z][a], [min.x, min.y, min.z][a], [max.x, max.y, max.z][a]);
                                            v >= lo && v <= hi
                                        }),
                                        SolidShape::Sphere { center, radius, .. } => p.distance(*center) <= *radius,
                                    };
                                    if hit {
                                        inside += 1.0;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let coverage = inside / total;
                    if coverage > 0.0 {
                        let frac = match self.solids.iter().find_map(|s| match s {
                            SolidShape::Box { min, max, fraction } => {
                                (0..3).all(|a| {
                                    let (v, lo, hi) = ([c.x, c.y, c.z][a], [min.x, min.y, min.z][a], [max.x, max.y, max.z][a]);
                                    v >= lo && v <= hi
                                }).then_some(*fraction)
                            }
                            SolidShape::Sphere { center, radius, fraction } => {
                                (c.distance(*center) <= *radius).then_some(*fraction)
                            }
                        }) {
                            Some(f) => coverage * f,
                            None => coverage,
                        };
                        let ci = (z * self.ny + y) * self.nx + x;
                        self.solid[ci] = frac.clamp(0.0, 1.0);
                    }
                }
            }
        }
    }

    pub fn solid_fraction_at(&self, p: Vec3) -> f32 {
        let (x, y, z) = self.world_to_cell(p);
        self.solid_at_cell(x, y, z)
    }
    fn solid_at_cell(&self, x: i32, y: i32, z: i32) -> f32 {
        if x < 0 || y < 0 || z < 0 || x >= self.nx as i32 || y >= self.ny as i32 || z >= self.nz as i32 {
            1.0
        } else {
            self.solid[self.cell_idx(x as usize, y as usize, z as usize)]
        }
    }

    pub fn add_flow_source(&mut self, src: FlowSource) {
        self.sources.push(src);
        self.source_accum.push(0.0);
    }

    pub fn add_guide(&mut self, g: GuideVolume) {
        self.guides.push(g);
    }

    // ---------- sampling ----------
    fn trilinear(grid: &[f32], dims: [usize; 3], gx: f32, gy: f32, gz: f32) -> f32 {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        let fx = gx.clamp(0.0, (nx - 1) as f32);
        let fy = gy.clamp(0.0, (ny - 1) as f32);
        let fz = gz.clamp(0.0, (nz - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let z0 = fz.floor() as usize;
        let x1 = (x0 + 1).min(nx - 1);
        let y1 = (y0 + 1).min(ny - 1);
        let z1 = (z0 + 1).min(nz - 1);
        let (tx, ty, tz) = (fx - x0 as f32, fy - y0 as f32, fz - z0 as f32);
        let g = |x: usize, y: usize, z: usize| grid[(z * ny + y) * nx + x];
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        lerp(
            lerp(lerp(g(x0, y0, z0), g(x1, y0, z0), tx), lerp(g(x0, y1, z0), g(x1, y1, z0), tx), ty),
            lerp(lerp(g(x0, y0, z1), g(x1, y0, z1), tx), lerp(g(x0, y1, z1), g(x1, y1, z1), tx), ty),
            tz,
        )
    }

    /// MAC velocity sampled at a world position (staggered trilinear).
    pub fn sample_velocity(&self, p: Vec3) -> Vec3 {
        Self::sample_vel_grid(&self.u, &self.v, &self.w, self.nx, self.ny, self.nz, self.dx,
            Vec3::from_array(self.config.bounds_min), p)
    }

    fn sample_vel_grid(u: &[f32], v: &[f32], w: &[f32], nx: usize, ny: usize, nz: usize, dx: Vec3, bmin: Vec3, p: Vec3) -> Vec3 {
        let rel = p - bmin;
        let uu = Self::trilinear(u, [nx + 1, ny, nz], rel.x / dx.x, rel.y / dx.y - 0.5, rel.z / dx.z - 0.5);
        let vv = Self::trilinear(v, [nx, ny + 1, nz], rel.x / dx.x - 0.5, rel.y / dx.y, rel.z / dx.z - 0.5);
        let ww = Self::trilinear(w, [nx, ny, nz + 1], rel.x / dx.x - 0.5, rel.y / dx.y - 0.5, rel.z / dx.z);
        Vec3::new(uu, vv, ww)
    }

    fn divergence_cell(&self, x: usize, y: usize, z: usize) -> f32 {
        let ur = self.u[self.u_idx(x + 1, y, z)] * self.face_aperture_u(x + 1, y, z);
        let ul = self.u[self.u_idx(x, y, z)] * self.face_aperture_u(x, y, z);
        let vt = self.v[self.v_idx(x, y + 1, z)] * self.face_aperture_v(x, y + 1, z);
        let vb = self.v[self.v_idx(x, y, z)] * self.face_aperture_v(x, y, z);
        let wf = self.w[self.w_idx(x, y, z + 1)] * self.face_aperture_w(x, y, z + 1);
        let wk = self.w[self.w_idx(x, y, z)] * self.face_aperture_w(x, y, z);
        (ur - ul) / self.dx.x + (vt - vb) / self.dx.y + (wf - wk) / self.dx.z
    }

    /// Max |divergence| over active non-solid fluid cells (projection quality metric).
    pub fn max_divergence(&self) -> f32 {
        let active = self.active_fluid_cells();
        let mut m = 0.0f32;
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    if active[self.cell_idx(x, y, z)] {
                        m = m.max(self.divergence_cell(x, y, z).abs());
                    }
                }
            }
        }
        m
    }

    pub fn cfl_timesteps(&self, dt: f32) -> u32 {
        let h = self.dx.x.min(self.dx.y).min(self.dx.z).max(1e-6);
        let mut vmax = 0.0f32;
        for p in &self.particles {
            vmax = vmax.max(p.vel.length());
        }
        let num = vmax * dt / h / self.config.cfl_condition.max(1e-3);
        let lo = self.config.timesteps_min.max(1);
        let hi = self.config.timesteps_max.max(lo);
        (num.ceil() as u32).clamp(lo, hi).max(1)
    }

    // ---------- transfer ----------
    fn cic_weights(g: f32, n: usize) -> [(usize, f32); 2] {
        let g = g.clamp(0.0, (n - 1) as f32);
        let i0 = g.floor() as usize;
        let t = g - i0 as f32;
        let i1 = (i0 + 1).min(n - 1);
        if i0 == i1 || t == 0.0 { [(i0, 1.0), (i0, 0.0)] } else { [(i0, 1.0 - t), (i1, t)] }
    }

    fn particle_to_grid(&mut self) {
        // u faces: dims (nx+1, ny, nz), face-node coords.
        let mut uw = vec![0.0f32; self.u.len()];
        let mut vw = vec![0.0f32; self.v.len()];
        let mut ww = vec![0.0f32; self.w.len()];
        let mut usum = vec![0.0f32; self.u.len()];
        let mut vsum = vec![0.0f32; self.v.len()];
        let mut wsum = vec![0.0f32; self.w.len()];
        let b = Vec3::from_array(self.config.bounds_min);
        let apic = self.config.transfer_mode == LiquidTransferMode::Apic;
        for p in &self.particles {
            let rel = p.pos - b;
            let vel = p.vel;
            let aff = |d: Vec3| -> Vec3 {
                if apic {
                    Vec3::new(
                        p.affine[0] * d.x + p.affine[1] * d.y + p.affine[2] * d.z,
                        p.affine[3] * d.x + p.affine[4] * d.y + p.affine[5] * d.z,
                        p.affine[6] * d.x + p.affine[7] * d.y + p.affine[8] * d.z,
                    )
                } else { Vec3::ZERO }
            };
            // u component at (fx, fy-.5, fz-.5)
            {
                let (xs, ys, zs) = (
                    Self::cic_weights(rel.x / self.dx.x, self.nx + 1),
                    Self::cic_weights(rel.y / self.dx.y - 0.5, self.ny),
                    Self::cic_weights(rel.z / self.dx.z - 0.5, self.nz),
                );
                for &(ix, wx) in &xs {
                    for &(iy, wy) in &ys {
                        for &(iz, wz) in &zs {
                            let wgt = wx * wy * wz;
                            if wgt == 0.0 { continue; }
                            let idx = self.u_idx(ix, iy, iz);
                            let face_pos = Vec3::new(b.x + ix as f32 * self.dx.x, b.y + (iy as f32 + 0.5) * self.dx.y, b.z + (iz as f32 + 0.5) * self.dx.z);
                            usum[idx] += wgt * (vel.x + aff(face_pos - p.pos).x);
                            uw[idx] += wgt;
                        }
                    }
                }
            }
            {
                let (xs, ys, zs) = (
                    Self::cic_weights(rel.x / self.dx.x - 0.5, self.nx),
                    Self::cic_weights(rel.y / self.dx.y, self.ny + 1),
                    Self::cic_weights(rel.z / self.dx.z - 0.5, self.nz),
                );
                for &(ix, wx) in &xs {
                    for &(iy, wy) in &ys {
                        for &(iz, wz) in &zs {
                            let wgt = wx * wy * wz;
                            if wgt == 0.0 { continue; }
                            let idx = self.v_idx(ix, iy, iz);
                            let face_pos = Vec3::new(b.x + (ix as f32 + 0.5) * self.dx.x, b.y + iy as f32 * self.dx.y, b.z + (iz as f32 + 0.5) * self.dx.z);
                            vsum[idx] += wgt * (vel.y + aff(face_pos - p.pos).y);
                            vw[idx] += wgt;
                        }
                    }
                }
            }
            {
                let (xs, ys, zs) = (
                    Self::cic_weights(rel.x / self.dx.x - 0.5, self.nx),
                    Self::cic_weights(rel.y / self.dx.y - 0.5, self.ny),
                    Self::cic_weights(rel.z / self.dx.z, self.nz + 1),
                );
                for &(ix, wx) in &xs {
                    for &(iy, wy) in &ys {
                        for &(iz, wz) in &zs {
                            let wgt = wx * wy * wz;
                            if wgt == 0.0 { continue; }
                            let idx = self.w_idx(ix, iy, iz);
                            let face_pos = Vec3::new(b.x + (ix as f32 + 0.5) * self.dx.x, b.y + (iy as f32 + 0.5) * self.dx.y, b.z + iz as f32 * self.dx.z);
                            wsum[idx] += wgt * (vel.z + aff(face_pos - p.pos).z);
                            ww[idx] += wgt;
                        }
                    }
                }
            }
        }
        for i in 0..self.u.len() {
            self.u[i] = if uw[i] > 1e-12 { usum[i] / uw[i] } else { 0.0 };
        }
        for i in 0..self.v.len() {
            self.v[i] = if vw[i] > 1e-12 { vsum[i] / vw[i] } else { 0.0 };
        }
        for i in 0..self.w.len() {
            self.w[i] = if ww[i] > 1e-12 { wsum[i] / ww[i] } else { 0.0 };
        }
        // Zero velocity on closed boundary faces & inside full solids.
        {
            let (nx, ny, nz) = (self.nx, self.ny, self.nz);
            for z in 0..nz {
                for y in 0..ny {
                    self.u[(nx + 1) * (y + ny * z)] = 0.0;
                    self.u[nx + (nx + 1) * (y + ny * z)] = 0.0;
                }
            }
            for z in 0..nz {
                for x in 0..nx {
                    self.v[x + nx * (0 + (ny + 1) * z)] = 0.0;
                    self.v[x + nx * (ny + (ny + 1) * z)] = 0.0;
                }
            }
            for y in 0..ny {
                for x in 0..nx {
                    self.w[x + nx * (y + ny * 0)] = 0.0;
                    self.w[x + nx * (y + ny * nz)] = 0.0;
                }
            }
        }
    }

    fn diffuse_viscosity(&mut self, dt: f32) {
        let nu = self.config.viscosity();
        if nu <= 0.0 {
            return;
        }
        let h = self.dx.x.min(self.dx.y).min(self.dx.z);
        let alpha = nu * dt / (h * h);
        let steps = (alpha / 0.2).ceil() as usize;
        let steps = steps.clamp(1, 20);
        let a = (alpha / steps as f32).min(0.2);
        for _ in 0..steps {
            self.diffuse_faces(&self.u.clone(), [self.nx + 1, self.ny, self.nz], a, 0);
            self.diffuse_faces(&self.v.clone(), [self.nx, self.ny + 1, self.nz], a, 1);
            self.diffuse_faces(&self.w.clone(), [self.nx, self.ny, self.nz + 1], a, 2);
        }
    }

    fn diffuse_faces(&mut self, src: &[f32], dims: [usize; 3], a: f32, comp: usize) {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        let dst = match comp {
            0 => &mut self.u,
            1 => &mut self.v,
            _ => &mut self.w,
        };
        let g = |x: usize, y: usize, z: usize| -> f32 {
            let cx = x.min(nx - 1);
            let cy = y.min(ny - 1);
            let cz = z.min(nz - 1);
            src[(cz * ny + cy) * nx + cx]
        };
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = (z * ny + y) * nx + x;
                    let lap = g(x + 1, y, z)
                        + if x > 0 { g(x - 1, y, z) } else { g(x, y, z) }
                        + if y > 0 { g(x, y - 1, z) } else { g(x, y, z) }
                        + g(x, y + 1, z)
                        + if z > 0 { g(x, y, z - 1) } else { g(x, y, z) }
                        + g(x, y, z + 1)
                        - 6.0 * src[i];
                    dst[i] = src[i] + a * lap;
                }
            }
        }
    }

    fn active_fluid_cells(&self) -> Vec<bool> {
        let mut active = vec![false; self.nx * self.ny * self.nz];
        if self.config.narrow_band {
            for p in &self.particles {
                let (cx, cy, cz) = self.world_to_cell(p.pos);
                if cx >= 0 && cy >= 0 && cz >= 0 && cx < self.nx as i32 && cy < self.ny as i32 && cz < self.nz as i32 {
                    let i = self.cell_idx(cx as usize, cy as usize, cz as usize);
                    if self.solid[i] < 0.99 {
                        active[i] = true;
                    }
                }
            }
        } else {
            for i in 0..active.len() {
                if self.solid[i] < 0.99 {
                    active[i] = true;
                }
            }
        }
        active
    }

    fn extrapolate_air_velocities(&mut self, active: &[bool], layers: usize) {
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        // u faces: (nx+1, ny, nz)
        {
            let mut valid = vec![false; self.u.len()];
            for z in 0..nz {
                for y in 0..ny {
                    for x in 1..nx {
                        if (active[self.cell_idx(x, y, z)] || active[self.cell_idx(x - 1, y, z)])
                            && self.face_aperture_u(x, y, z) > 0.5
                        {
                            valid[self.u_idx(x, y, z)] = true;
                        }
                    }
                }
            }
            for _ in 0..layers {
                let prev_u = self.u.clone();
                let prev_v = valid.clone();
                for z in 0..nz {
                    for y in 0..ny {
                        for x in 1..nx {
                            let i = self.u_idx(x, y, z);
                            if prev_v[i] || self.face_aperture_u(x, y, z) <= 0.5 {
                                continue;
                            }
                            let mut sum = 0.0f32;
                            let mut cnt = 0usize;
                            for (ox, oy, oz) in [(1i32, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                                let (qx, qy, qz) = (x as i32 + ox, y as i32 + oy, z as i32 + oz);
                                if qx >= 1 && qx < nx as i32 && qy >= 0 && qy < ny as i32 && qz >= 0 && qz < nz as i32 {
                                    let qi = self.u_idx(qx as usize, qy as usize, qz as usize);
                                    if prev_v[qi] {
                                        sum += prev_u[qi];
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                self.u[i] = sum / cnt as f32;
                                valid[i] = true;
                            }
                        }
                    }
                }
            }
        }
        // v faces: (nx, ny+1, nz)
        {
            let mut valid = vec![false; self.v.len()];
            for z in 0..nz {
                for x in 0..nx {
                    for y in 1..ny {
                        if (active[self.cell_idx(x, y, z)] || active[self.cell_idx(x, y - 1, z)])
                            && self.face_aperture_v(x, y, z) > 0.5
                        {
                            valid[self.v_idx(x, y, z)] = true;
                        }
                    }
                }
            }
            for _ in 0..layers {
                let prev_v_grid = self.v.clone();
                let prev_val = valid.clone();
                for z in 0..nz {
                    for x in 0..nx {
                        for y in 1..ny {
                            let i = self.v_idx(x, y, z);
                            if prev_val[i] || self.face_aperture_v(x, y, z) <= 0.5 {
                                continue;
                            }
                            let mut sum = 0.0f32;
                            let mut cnt = 0usize;
                            for (ox, oy, oz) in [(1i32, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                                let (qx, qy, qz) = (x as i32 + ox, y as i32 + oy, z as i32 + oz);
                                if qx >= 0 && qx < nx as i32 && qy >= 1 && qy < ny as i32 && qz >= 0 && qz < nz as i32 {
                                    let qi = self.v_idx(qx as usize, qy as usize, qz as usize);
                                    if prev_val[qi] {
                                        sum += prev_v_grid[qi];
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                self.v[i] = sum / cnt as f32;
                                valid[i] = true;
                            }
                        }
                    }
                }
            }
        }
        // w faces: (nx, ny, nz+1)
        {
            let mut valid = vec![false; self.w.len()];
            for y in 0..ny {
                for x in 0..nx {
                    for z in 1..nz {
                        if (active[self.cell_idx(x, y, z)] || active[self.cell_idx(x, y, z - 1)])
                            && self.face_aperture_w(x, y, z) > 0.5
                        {
                            valid[self.w_idx(x, y, z)] = true;
                        }
                    }
                }
            }
            for _ in 0..layers {
                let prev_w = self.w.clone();
                let prev_val = valid.clone();
                for y in 0..ny {
                    for x in 0..nx {
                        for z in 1..nz {
                            let i = self.w_idx(x, y, z);
                            if prev_val[i] || self.face_aperture_w(x, y, z) <= 0.5 {
                                continue;
                            }
                            let mut sum = 0.0f32;
                            let mut cnt = 0usize;
                            for (ox, oy, oz) in [(1i32, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                                let (qx, qy, qz) = (x as i32 + ox, y as i32 + oy, z as i32 + oz);
                                if qx >= 0 && qx < nx as i32 && qy >= 0 && qy < ny as i32 && qz >= 1 && qz < nz as i32 {
                                    let qi = self.w_idx(qx as usize, qy as usize, qz as usize);
                                    if prev_val[qi] {
                                        sum += prev_w[qi];
                                        cnt += 1;
                                    }
                                }
                            }
                            if cnt > 0 {
                                self.w[i] = sum / cnt as f32;
                                valid[i] = true;
                            }
                        }
                    }
                }
            }
        }
    }

    fn project_pressure(&mut self) {
        // Active fluid cells contain particles; adjacent non-solid empty cells are
        // immediate p = 0 Dirichlet free-surface air boundaries (standard FLIP).
        let mut band = vec![false; self.nx * self.ny * self.nz];
        if self.config.narrow_band {
            for p in &self.particles {
                let (cx, cy, cz) = self.world_to_cell(p.pos);
                if cx >= 0 && cy >= 0 && cz >= 0 && cx < self.nx as i32 && cy < self.ny as i32 && cz < self.nz as i32 {
                    band[self.cell_idx(cx as usize, cy as usize, cz as usize)] = true;
                }
            }
        } else {
            band.iter_mut().for_each(|b| *b = true);
        }
        let iters = self.config.pressure_iters.clamp(1, 600);
        self.pressure.iter_mut().for_each(|p| *p = 0.0);
        let n = self.pressure.len();
        let mut grid = super::pcg::PoissonGrid3D::new([self.nx, self.ny, self.nz]);
        let mut rhs = vec![0.0f32; n];
        let inv = [
            1.0 / (self.dx.x * self.dx.x),
            1.0 / (self.dx.y * self.dx.y),
            1.0 / (self.dx.z * self.dx.z),
        ];
        let mut has_dirichlet = false;
        let nb: [(i32, i32, i32, usize); 6] = [
            (1, 0, 0, 0),
            (-1, 0, 0, 0),
            (0, 1, 0, 1),
            (0, -1, 0, 1),
            (0, 0, 1, 2),
            (0, 0, -1, 2),
        ];
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    let i = self.cell_idx(x, y, z);
                    grid.active[i] = band[i] && self.solid[i] < 0.99;
                    if !grid.active[i] {
                        continue;
                    }
                    rhs[i] = -self.divergence_cell(x, y, z);
                }
            }
        }
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 0..self.nx {
                    let i = self.cell_idx(x, y, z);
                    if !grid.active[i] {
                        continue;
                    }
                    let mut diag = 0.0f32;
                    for &(ox, oy, oz, axis) in &nb {
                        let (qx, qy, qz) = (x as i32 + ox, y as i32 + oy, z as i32 + oz);
                        if qx < 0
                            || qy < 0
                            || qz < 0
                            || qx >= self.nx as i32
                            || qy >= self.ny as i32
                            || qz >= self.nz as i32
                        {
                            continue;
                        }
                        let (qxu, qyu, qzu) = (qx as usize, qy as usize, qz as usize);
                        let qi = self.cell_idx(qxu, qyu, qzu);
                        let ap = match axis {
                            0 => self.face_aperture_u(x.max(qxu), y, z),
                            1 => self.face_aperture_v(x, y.max(qyu), z),
                            _ => self.face_aperture_w(x, y, z.max(qzu)),
                        };
                        let w = ap * inv[axis];
                        if w <= 0.0 {
                            continue;
                        }
                        diag += w;
                        if grid.active[qi] {
                            if ox == 1 {
                                grid.a_px[i] = w;
                            } else if oy == 1 {
                                grid.a_py[i] = w;
                            } else if oz == 1 {
                                grid.a_pz[i] = w;
                            }
                        } else if self.solid[qi] < 0.99 {
                            // Air cell enforces free-surface Dirichlet BC p = 0.
                            has_dirichlet = true;
                        }
                    }
                    grid.adiag[i] = diag;
                }
            }
        }
        if !has_dirichlet {
            // Pure Neumann domain: center RHS over connected active cells so A*p = b is compatible.
            let mut sum = 0.0f64;
            let mut cnt = 0usize;
            for i in 0..n {
                if grid.active[i] && grid.adiag[i] > 1e-12 {
                    sum += rhs[i] as f64;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                let mean = (sum / cnt as f64) as f32;
                for i in 0..n {
                    if grid.active[i] && grid.adiag[i] > 1e-12 {
                        rhs[i] -= mean;
                    }
                }
            }
        }
        grid.solve_pcg(&rhs, &mut self.pressure, iters.clamp(16, 256), 1e-5);
        // Apply pressure gradient on every open face adjacent to at least one active fluid cell
        // (with p = 0 in free-surface air cells).
        let p = self.pressure.clone();
        for z in 0..self.nz {
            for y in 0..self.ny {
                for x in 1..self.nx {
                    let c_r = self.cell_idx(x, y, z);
                    let c_l = self.cell_idx(x - 1, y, z);
                    if !(grid.active[c_r] || grid.active[c_l]) {
                        continue;
                    }
                    let ap = self.face_aperture_u(x, y, z);
                    if ap > 0.0 {
                        let pr = if grid.active[c_r] { p[c_r] } else { 0.0 };
                        let pl = if grid.active[c_l] { p[c_l] } else { 0.0 };
                        let i = self.u_idx(x, y, z);
                        self.u[i] -= ap * (pr - pl) / self.dx.x;
                    }
                }
            }
        }
        for z in 0..self.nz {
            for x in 0..self.nx {
                for y in 1..self.ny {
                    let c_t = self.cell_idx(x, y, z);
                    let c_b = self.cell_idx(x, y - 1, z);
                    if !(grid.active[c_t] || grid.active[c_b]) {
                        continue;
                    }
                    let ap = self.face_aperture_v(x, y, z);
                    if ap > 0.0 {
                        let pt = if grid.active[c_t] { p[c_t] } else { 0.0 };
                        let pb = if grid.active[c_b] { p[c_b] } else { 0.0 };
                        let i = self.v_idx(x, y, z);
                        self.v[i] -= ap * (pt - pb) / self.dx.y;
                    }
                }
            }
        }
        for y in 0..self.ny {
            for x in 0..self.nx {
                for z in 1..self.nz {
                    let c_f = self.cell_idx(x, y, z);
                    let c_k = self.cell_idx(x, y, z - 1);
                    if !(grid.active[c_f] || grid.active[c_k]) {
                        continue;
                    }
                    let ap = self.face_aperture_w(x, y, z);
                    if ap > 0.0 {
                        let pf = if grid.active[c_f] { p[c_f] } else { 0.0 };
                        let pk = if grid.active[c_k] { p[c_k] } else { 0.0 };
                        let i = self.w_idx(x, y, z);
                        self.w[i] -= ap * (pf - pk) / self.dx.z;
                    }
                }
            }
        }
        // Boundary faces stay closed.
        {
            let (nx, ny, nz) = (self.nx, self.ny, self.nz);
            for z in 0..nz {
                for y in 0..ny {
                    self.u[(nx + 1) * (y + ny * z)] = 0.0;
                    self.u[nx + (nx + 1) * (y + ny * z)] = 0.0;
                }
            }
            for z in 0..nz {
                for x in 0..nx {
                    self.v[x + nx * (0 + (ny + 1) * z)] = 0.0;
                    self.v[x + nx * (ny + (ny + 1) * z)] = 0.0;
                }
            }
            for y in 0..ny {
                for x in 0..nx {
                    self.w[x + nx * (y + ny * 0)] = 0.0;
                    self.w[x + nx * (y + ny * nz)] = 0.0;
                }
            }
        }
    }

    fn grid_to_particle(&mut self, old_u: &[f32], old_v: &[f32], old_w: &[f32]) {
        let ratio = self.config.flip_ratio.clamp(0.0, 1.0);
        let apic = self.config.transfer_mode == LiquidTransferMode::Apic;
        let b = Vec3::from_array(self.config.bounds_min);
        let dx = self.dx;
        let (nx, ny, nz) = (self.nx, self.ny, self.nz);
        let (new_u, new_v, new_w) = (self.u.clone(), self.v.clone(), self.w.clone());
        let sample_new = |pos: Vec3| Self::sample_vel_grid(&new_u, &new_v, &new_w, nx, ny, nz, dx, b, pos);
        let sample_old = |pos: Vec3| Self::sample_vel_grid(old_u, old_v, old_w, nx, ny, nz, dx, b, pos);
        for p in self.particles.iter_mut() {
            let pic_new = sample_new(p.pos);
            if apic {
                // Velocity-gradient (affine C) from central differences of the new grid.
                let h = dx.x.min(dx.y).min(dx.z);
                let grad = |axis: usize, dir: f32| -> Vec3 {
                    let mut o = Vec3::ZERO;
                    o[axis] = dir * h;
                    sample_new(p.pos + o)
                };
                let vx_x = (grad(0, 1.0) - grad(0, -1.0)) / (2.0 * h);
                let vx_y = (grad(1, 1.0) - grad(1, -1.0)) / (2.0 * h);
                let vx_z = (grad(2, 1.0) - grad(2, -1.0)) / (2.0 * h);
                p.affine = [
                    vx_x.x, vx_y.x, vx_z.x,
                    vx_x.y, vx_y.y, vx_z.y,
                    vx_x.z, vx_y.z, vx_z.z,
                ];
                p.vel = pic_new;
            } else {
                let pic_old = sample_old(p.pos);
                let increment = pic_new - pic_old;
                let flip_vel = p.vel + increment;
                p.vel = pic_new + (flip_vel - pic_new) * ratio;
            }
        }
    }

    fn apply_surface_tension(&mut self, dt: f32) {
        let sigma = self.config.surface_tension;
        if sigma == 0.0 || self.particles.is_empty() {
            return;
        }
        self.compute_phi();
        let phi = self.phi.clone();
        // Mean curvature at surface particles via phi Laplacian / |grad|.
        let sample_phi = |pos: Vec3, this: &Self| -> f32 {
            let b = Vec3::from_array(this.config.bounds_min);
            let rel = pos - b;
            Self::trilinear(&phi, [this.nx, this.ny, this.nz],
                rel.x / this.dx.x - 0.5, rel.y / this.dx.y - 0.5, rel.z / this.dx.z - 0.5)
        };
        let h = self.dx.x.min(self.dx.y).min(self.dx.z);
        let mut updates = Vec::with_capacity(self.particles.len());
        for p in &self.particles {
            let phi0 = sample_phi(p.pos, self);
            if phi0.abs() > 2.0 * h {
                updates.push(Vec3::ZERO);
                continue;
            }
            let gx = sample_phi(p.pos + Vec3::X * h, self) - sample_phi(p.pos - Vec3::X * h, self);
            let gy = sample_phi(p.pos + Vec3::Y * h, self) - sample_phi(p.pos - Vec3::Y * h, self);
            let gz = sample_phi(p.pos + Vec3::Z * h, self) - sample_phi(p.pos - Vec3::Z * h, self);
            let grad = Vec3::new(gx, gy, gz) / (2.0 * h);
            let gl = grad.length();
            if gl < 1e-9 {
                updates.push(Vec3::ZERO);
                continue;
            }
            let normal = grad / gl;
            let lap = (sample_phi(p.pos + Vec3::X * h, self) + sample_phi(p.pos - Vec3::X * h, self)
                + sample_phi(p.pos + Vec3::Y * h, self) + sample_phi(p.pos - Vec3::Y * h, self)
                + sample_phi(p.pos + Vec3::Z * h, self) + sample_phi(p.pos - Vec3::Z * h, self)
                - 6.0 * phi0) / (h * h);
            let curvature = lap / gl;
            // Force toward inside of curvature: -sigma * kappa * normal / rho
            // (phi decreases inward, so sign gives contraction for droplets).
            updates.push(-normal * curvature * sigma / self.config.density.max(1.0) * dt);
        }
        for (p, a) in self.particles.iter_mut().zip(updates) {
            p.vel += a;
        }
    }

    fn apply_guides(&mut self) {
        if self.guides.is_empty() {
            return;
        }
        let alpha = self.config.guide_alpha.clamp(0.0, 1.0);
        let guides = self.guides.clone();
        for p in &mut self.particles {
            for g in &guides {
                let d = p.pos.distance(g.center);
                if d <= g.radius {
                    p.vel = p.vel.lerp(g.velocity, alpha);
                    break;
                }
            }
        }
    }

    fn advect_particles(&mut self, dt: f32) {
        let bmin = Vec3::from_array(self.config.bounds_min);
        let bmax = Vec3::from_array(self.config.bounds_max);
        let solids = self.solids.clone();
        let allow_outflow = self.config.allow_outflow;
        let (gu, gv, gw) = (self.u.clone(), self.v.clone(), self.w.clone());
        let (nx, ny, nz, dx) = (self.nx, self.ny, self.nz, self.dx);
        for p in &mut self.particles {
            let old_pos = p.pos;
            // RK2 midpoint.
            let v1 = Self::sample_vel_grid(&gu, &gv, &gw, nx, ny, nz, dx, bmin, p.pos);
            let mid = p.pos + v1 * (dt * 0.5);
            let v2 = Self::sample_vel_grid(&gu, &gv, &gw, nx, ny, nz, dx, bmin, mid);
            p.pos += v2 * dt;
            // Domain bounds.
            if allow_outflow {
                if p.pos.x < bmin.x || p.pos.x > bmax.x || p.pos.y < bmin.y || p.pos.y > bmax.y || p.pos.z < bmin.z || p.pos.z > bmax.z {
                    p.pos = Vec3::splat(f32::NAN); // marked for removal below
                    continue;
                }
            } else {
                for a in 0..3 {
                    if p.pos[a] < bmin[a] { p.pos[a] = bmin[a]; if p.vel[a] < 0.0 { p.vel[a] = 0.0; } }
                    if p.pos[a] > bmax[a] { p.pos[a] = bmax[a]; if p.vel[a] > 0.0 { p.vel[a] = 0.0; } }
                }
            }
            // Solid collision (swept slab guard prevents fast particles tunneling thin walls).
            for s in &solids {
                match s {
                    SolidShape::Box { min, max, fraction } => {
                        let seg = p.pos - old_pos;
                        let mut tmin = 0.0f32;
                        let mut tmax = 1.0f32;
                        let mut hit_axis = None;
                        let mut hit_dir = 0.0f32;
                        let mut miss = false;
                        for a in 0..3 {
                            let da = seg[a];
                            if da.abs() < 1e-8 {
                                if old_pos[a] < min[a] || old_pos[a] > max[a] {
                                    miss = true;
                                    break;
                                }
                            } else {
                                let t1 = (min[a] - old_pos[a]) / da;
                                let t2 = (max[a] - old_pos[a]) / da;
                                let (ta, tb, dir) = if t1 <= t2 {
                                    (t1, t2, -1.0f32)
                                } else {
                                    (t2, t1, 1.0f32)
                                };
                                if ta > tmin {
                                    tmin = ta;
                                    hit_axis = Some(a);
                                    hit_dir = dir;
                                }
                                tmax = tmax.min(tb);
                                if tmin > tmax {
                                    miss = true;
                                    break;
                                }
                            }
                        }
                        if !miss && tmin > 0.0 && tmin <= 1.0 && *fraction >= 0.99 {
                            if let Some(axis) = hit_axis {
                                p.pos = old_pos + seg * (tmin - 1e-4).max(0.0);
                                p.pos[axis] = if hit_dir < 0.0 {
                                    min[axis] - 1e-5
                                } else {
                                    max[axis] + 1e-5
                                };
                                if p.vel[axis] * hit_dir < 0.0 {
                                    p.vel[axis] = 0.0;
                                }
                                continue;
                            }
                        }
                        if p.pos.x > min.x && p.pos.x < max.x && p.pos.y > min.y && p.pos.y < max.y && p.pos.z > min.z && p.pos.z < max.z {
                            // Already inside box: push out closest face.
                            let pens = [
                                (p.pos.x - min.x, 0, -1.0f32),
                                (max.x - p.pos.x, 0, 1.0),
                                (p.pos.y - min.y, 1, -1.0),
                                (max.y - p.pos.y, 1, 1.0),
                                (p.pos.z - min.z, 2, -1.0),
                                (max.z - p.pos.z, 2, 1.0),
                            ];
                            let &(pen, axis, dir) = pens.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                            if *fraction >= 0.99 {
                                p.pos[axis] = if dir < 0.0 { min[axis] - 1e-5 } else { max[axis] + 1e-5 };
                                if p.vel[axis] * dir < 0.0 { p.vel[axis] = 0.0; }
                            } else {
                                p.pos[axis] += dir * pen * fraction;
                                p.vel *= 1.0 - 0.5 * fraction;
                            }
                        }
                    }
                    SolidShape::Sphere { center, radius, fraction } => {
                        let d = p.pos - *center;
                        let dist = d.length();
                        if dist < *radius && dist > 1e-9 {
                            let n = d / dist;
                            if *fraction >= 0.99 {
                                p.pos = *center + n * (*radius + 1e-5);
                                let vn = p.vel.dot(n);
                                if vn < 0.0 { p.vel -= n * vn; }
                            } else {
                                p.pos += n * (*radius - dist) * fraction;
                                p.vel *= 1.0 - 0.5 * fraction;
                            }
                        }
                    }
                }
            }
        }
        self.particles.retain(|p| p.pos.x.is_finite());
    }

    fn inject_sources(&mut self, dt: f32) {
        // Deterministic hash jitter inside source sphere.
        let mut seed = 0x12345678u32 ^ (self.particles.len() as u32);
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32) / 16777216.0
        };
        for (si, src) in self.sources.clone().iter().enumerate() {
            self.source_accum[si] += src.rate * dt;
            let n = self.source_accum[si].floor() as usize;
            self.source_accum[si] -= n as f32;
            for _ in 0..n {
                let dir = Vec3::new(rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0);
                let r = src.radius * rnd().cbrt();
                self.add_particle(src.center + dir.normalize_or_zero() * r, src.velocity);
            }
        }
    }

    /// Advances the liquid by `dt` with CFL substeps.
    pub fn step(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(1e-5, 0.1);
        let n = self.cfl_timesteps(dt);
        let sub = dt / n as f32;
        for _ in 0..n {
            self.step_once(sub);
        }
    }

    fn step_once(&mut self, dt: f32) {
        // Gravity onto particles.
        let g = Vec3::from_array(self.config.gravity);
        for p in &mut self.particles {
            p.vel += g * dt;
        }
        self.inject_sources(dt);
        self.apply_guides();
        self.apply_surface_tension(dt);
        // P2G, diffuse, then snapshot = pre-projection grid so the FLIP
        // increment measures only the projection delta.
        self.particle_to_grid();
        self.diffuse_viscosity(dt);
        let active = self.active_fluid_cells();
        self.extrapolate_air_velocities(&active, 2);
        let old_u = self.u.clone();
        let old_v = self.v.clone();
        let old_w = self.w.clone();
        self.project_pressure();
        self.extrapolate_air_velocities(&active, 2);
        self.grid_to_particle(&old_u, &old_v, &old_w);
        self.advect_particles(dt);
        self.push_particles_apart(2);
    }

    /// Bridson FLIP particle-separation relaxation: prevents particles from collapsing
    /// into zero-thickness sheets along floors/walls so dam-break waves preserve depth.
    fn push_particles_apart(&mut self, iters: usize) {
        let np = self.particles.len();
        if np < 2 || self.config.allow_outflow {
            return;
        }
        let h = self.dx.x.min(self.dx.y).min(self.dx.z);
        let min_dist = (h * 0.68).max(1e-4);
        let min_dist2 = min_dist * min_dist;
        let inv_dx = Vec3::new(
            1.0 / self.dx.x.max(1e-6),
            1.0 / self.dx.y.max(1e-6),
            1.0 / self.dx.z.max(1e-6),
        );
        let bmin = Vec3::from_array(self.config.bounds_min);
        let bmax = Vec3::from_array(self.config.bounds_max);
        let n_cells = self.nx * self.ny * self.nz;
        let mut counts = vec![0usize; n_cells];
        let mut starts = vec![0usize; n_cells + 1];
        let mut order = vec![0usize; np];

        for _ in 0..iters {
            counts.fill(0);
            for p in &self.particles {
                if !p.pos.is_finite() { continue; }
                let cx = ((p.pos.x - bmin.x) * inv_dx.x).floor().clamp(0.0, (self.nx - 1) as f32) as usize;
                let cy = ((p.pos.y - bmin.y) * inv_dx.y).floor().clamp(0.0, (self.ny - 1) as f32) as usize;
                let cz = ((p.pos.z - bmin.z) * inv_dx.z).floor().clamp(0.0, (self.nz - 1) as f32) as usize;
                counts[self.cell_idx(cx, cy, cz)] += 1;
            }
            let mut acc = 0usize;
            for c in 0..n_cells {
                starts[c] = acc;
                acc += counts[c];
                counts[c] = starts[c];
            }
            starts[n_cells] = acc;
            for (i, p) in self.particles.iter().enumerate() {
                if !p.pos.is_finite() { continue; }
                let cx = ((p.pos.x - bmin.x) * inv_dx.x).floor().clamp(0.0, (self.nx - 1) as f32) as usize;
                let cy = ((p.pos.y - bmin.y) * inv_dx.y).floor().clamp(0.0, (self.ny - 1) as f32) as usize;
                let cz = ((p.pos.z - bmin.z) * inv_dx.z).floor().clamp(0.0, (self.nz - 1) as f32) as usize;
                let ci = self.cell_idx(cx, cy, cz);
                order[counts[ci]] = i;
                counts[ci] += 1;
            }

            let mut deltas = vec![Vec3::ZERO; np];
            for i in 0..np {
                let pi = self.particles[i].pos;
                if !pi.is_finite() { continue; }
                let cx = ((pi.x - bmin.x) * inv_dx.x).floor().clamp(0.0, (self.nx - 1) as f32) as i32;
                let cy = ((pi.y - bmin.y) * inv_dx.y).floor().clamp(0.0, (self.ny - 1) as f32) as i32;
                let cz = ((pi.z - bmin.z) * inv_dx.z).floor().clamp(0.0, (self.nz - 1) as f32) as i32;
                for oz in -1..=1 {
                    let qz = cz + oz;
                    if qz < 0 || qz >= self.nz as i32 { continue; }
                    for oy in -1..=1 {
                        let qy = cy + oy;
                        if qy < 0 || qy >= self.ny as i32 { continue; }
                        for ox in -1..=1 {
                            let qx = cx + ox;
                            if qx < 0 || qx >= self.nx as i32 { continue; }
                            let ci = self.cell_idx(qx as usize, qy as usize, qz as usize);
                            for idx in starts[ci]..starts[ci + 1] {
                                let j = order[idx];
                                if j <= i {
                                    continue;
                                }
                                let d = pi - self.particles[j].pos;
                                let d2 = d.length_squared();
                                if d2 < min_dist2 {
                                    let (dir, dist) = if d2 > 1e-10 {
                                        let len = d2.sqrt();
                                        (d / len, len)
                                    } else {
                                        (Vec3::Y, 0.0)
                                    };
                                    let push = dir * (0.35 * (min_dist - dist));
                                    deltas[i] += push;
                                    deltas[j] -= push;
                                }
                            }
                        }
                    }
                }
            }
            for i in 0..np {
                if deltas[i].length_squared() > 0.0 {
                    let mut p = self.particles[i].pos + deltas[i];
                    p = p.clamp(bmin, bmax);
                    // Only commit separation if it does not enter a solid cell.
                    if self.solid_fraction_at(p) < 0.5 {
                        self.particles[i].pos = p;
                    }
                }
            }
        }
    }

    // ---------- level set & meshing ----------
    /// Recomputes phi (signed distance approx) from smoothed particle density.
    pub fn compute_phi(&mut self) {
        let n = self.nx * self.ny * self.nz;
        let mut frac = vec![0.0f32; n];
        for p in &self.particles {
            let (cx, cy, cz) = self.world_to_cell(p.pos);
            if cx >= 0 && cy >= 0 && cz >= 0 && cx < self.nx as i32 && cy < self.ny as i32 && cz < self.nz as i32 {
                frac[self.cell_idx(cx as usize, cy as usize, cz as usize)] += 1.0;
            }
        }
        let ppc = self.config.particles_per_cell.max(0.1);
        for f in frac.iter_mut() {
            *f /= ppc;
        }
        // Smooth (Jacobi blur) mesh_smoothen passes.
        let passes = self.config.mesh_smoothen;
        let mut tmp = frac.clone();
        for _ in 0..passes {
            for z in 0..self.nz {
                for y in 0..self.ny {
                    for x in 0..self.nx {
                        let i = self.cell_idx(x, y, z);
                        let mut s = frac[i] * 2.0;
                        let mut w = 2.0f32;
                        for (ox, oy, oz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                            let (qx, qy, qz) = (x as i32 + ox, y as i32 + oy, z as i32 + oz);
                            if qx >= 0 && qy >= 0 && qz >= 0 && qx < self.nx as i32 && qy < self.ny as i32 && qz < self.nz as i32 {
                                s += frac[self.cell_idx(qx as usize, qy as usize, qz as usize)];
                                w += 1.0;
                            }
                        }
                        tmp[i] = s / w;
                    }
                }
            }
            frac.copy_from_slice(&tmp);
        }
        let h = self.dx.x.min(self.dx.y).min(self.dx.z);
        for i in 0..n {
            // phi<0 inside liquid (fraction>0.35), >0 outside; solid = outside.
            let mut v = (0.35 - frac[i].clamp(0.0, 1.5)) * h * 4.0 - self.config.mesh_concave * h;
            if self.solid[i] > 0.5 {
                v = v.abs().max(h);
            }
            self.phi[i] = v.clamp(-4.0 * h, 4.0 * h);
        }
    }

    pub fn phi_at(&mut self, p: Vec3) -> f32 {
        let b = Vec3::from_array(self.config.bounds_min);
        let rel = p - b;
        Self::trilinear(&self.phi, [self.nx, self.ny, self.nz],
            rel.x / self.dx.x - 0.5, rel.y / self.dx.y - 0.5, rel.z / self.dx.z - 0.5)
    }

    pub fn phi_grid(&self) -> ([usize; 3], [f32; 3], [f32; 3], Vec<f32>) {
        (
            [self.nx, self.ny, self.nz],
            self.config.bounds_min,
            self.config.bounds_max,
            self.phi.clone(),
        )
    }

    /// Surface mesh via canonical 256-case Marching Cubes over the phi lattice sampled
    /// at `mesh_upres`× resolution. Returns empty mesh if no surface.
    pub fn surface_mesh(&mut self) -> PolyMesh {
        self.compute_phi();
        let upres = self.config.mesh_upres.clamp(1, 4) as usize;
        let b = Vec3::from_array(self.config.bounds_min);
        // Sample lattice points at cell centers (upsampled by trilinear interp).
        let (sx, sy, sz) = (self.nx, self.ny, self.nz);
        let sample_at = |i: usize, j: usize, k: usize, this: &Self| -> (Vec3, f32) {
            // i indexes the upsampled lattice; map to base cell-center coords.
            let fx = i as f32 / upres as f32;
            let fy = j as f32 / upres as f32;
            let fz = k as f32 / upres as f32;
            let pos = b + Vec3::new(
                (fx + 0.5) * this.dx.x,
                (fy + 0.5) * this.dx.y,
                (fz + 0.5) * this.dx.z,
            );
            let phi = Self::trilinear(&this.phi, [sx, sy, sz], fx, fy, fz);
            (pos, phi)
        };
        let ux = (sx - 1) * upres + 1;
        let uy = (sy - 1) * upres + 1;
        let uz = (sz - 1) * upres + 1;
        let mut phi_s = vec![0.0f32; ux * uy * uz];
        let mut pos_s = vec![Vec3::ZERO; ux * uy * uz];
        let sidx = |i: usize, j: usize, k: usize| (k * uy + j) * ux + i;
        for k in 0..uz {
            for j in 0..uy {
                for i in 0..ux {
                    let (pos, phi) = sample_at(i, j, k, self);
                    pos_s[sidx(i, j, k)] = pos;
                    phi_s[sidx(i, j, k)] = phi;
                }
            }
        }
        super::marching_cubes::extract_isosurface_marching_cubes([ux, uy, uz], &pos_s, &phi_s)
    }

    /// Volume estimate from phi<0 cells (cell count * cell volume).
    pub fn liquid_volume_estimate(&mut self) -> f32 {
        self.compute_phi();
        let cell_vol = self.dx.x * self.dx.y * self.dx.z;
        let mut vol = 0.0f32;
        for (i, ph) in self.phi.iter().enumerate() {
            if *ph < 0.0 && self.solid[i] < 0.5 {
                vol += cell_vol;
            }
        }
        vol
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sim_default() -> LiquidSim {
        LiquidSim::new(LiquidConfig {
            dims: [12, 12, 12],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [1.2, 1.2, 1.2],
            gravity: [0.0, -9.81, 0.0],
            ..Default::default()
        })
    }

    #[test]
    fn kmot_sim5_dambreak_slumps_and_conserves_particles() {
        let mut sim = sim_default();
        sim.config.particles_per_cell = 1.0;
        // Block in left/top region, free fall + slosh.
        sim.add_block(Vec3::new(0.15, 0.55, 0.35), Vec3::new(0.45, 0.85, 0.85), 0.1, Vec3::ZERO);
        let n0 = sim.particles.len();
        assert!(n0 > 50, "block must seed particles: {n0}");
        let y_mean0 = sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / n0 as f32;
        for _ in 0..40 {
            sim.step(1.0 / 60.0);
        }
        assert_eq!(sim.particles.len(), n0, "closed domain must conserve particles");
        let y_mean1 = sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / n0 as f32;
        assert!(y_mean1 < y_mean0 - 0.02, "block must slump under gravity: {y_mean0} -> {y_mean1}");
        assert!(sim.particles.iter().all(|p| p.pos.is_finite() && p.vel.is_finite()));
        assert!(sim.particles.iter().all(|p| p.pos.y >= -0.01 && p.pos.y <= 1.21));
        // Volume estimate from phi roughly matches particle block extent order.
        let vol = sim.liquid_volume_estimate();
        assert!(vol > 0.02 && vol < 0.6, "phi volume sane: {vol}");
    }

    #[test]
    fn kmot_sim5_projection_reduces_divergence() {
        let mut sim = sim_default();
        sim.config.gravity = [0.0, 0.0, 0.0];
        sim.config.pressure_iters = 300;
        sim.add_block(Vec3::new(0.3, 0.3, 0.3), Vec3::new(0.8, 0.8, 0.8), 0.1, Vec3::ZERO);
        for p in &mut sim.particles {
            p.vel = (p.pos - Vec3::splat(0.55)) * 4.0;
        }
        sim.particle_to_grid();
        let before = sim.max_divergence();
        sim.project_pressure();
        let after = sim.max_divergence();
        assert!(before > 0.1, "seeded flow must be divergent: {before}");
        assert!(after < before * 0.35, "projection must cut divergence: {before} -> {after}");
    }

    #[test]
    fn kmot_sim5_solid_wall_blocks_particles() {
        let mut sim = sim_default();
        sim.config.gravity = Vec3::ZERO.into();
        // Wall at x in [0.6, 0.7], full yz span.
        sim.add_solid_box(Vec3::new(0.6, 0.0, 0.0), Vec3::new(0.7, 1.2, 1.2), 1.0);
        sim.add_block(Vec3::new(0.2, 0.4, 0.4), Vec3::new(0.35, 0.7, 0.7), 0.1, Vec3::new(3.0, 0.0, 0.0));
        for _ in 0..50 {
            sim.step(1.0 / 60.0);
        }
        let max_x = sim.particles.iter().map(|p| p.pos.x).fold(f32::NEG_INFINITY, f32::max);
        assert!(max_x < 0.61, "particles must not cross solid wall: max_x={max_x}");
        assert!(sim.particles.iter().all(|p| p.pos.is_finite()));
    }

    #[test]
    fn kmot_sim5_phi_and_surface_mesh() {
        let mut sim = sim_default();
        sim.config.particles_per_cell = 3.0;
        sim.add_block(Vec3::new(0.35, 0.35, 0.35), Vec3::new(0.8, 0.8, 0.8), 0.07, Vec3::ZERO);
        sim.compute_phi();
        let inside = sim.phi_at(Vec3::new(0.55, 0.55, 0.55));
        let outside = sim.phi_at(Vec3::new(1.05, 1.05, 1.05));
        assert!(inside < 0.0, "phi inside liquid must be negative: {inside}");
        assert!(outside > 0.0, "phi outside must be positive: {outside}");
        let mut mesh = sim.surface_mesh();
        assert!(!mesh.faces.is_empty(), "surface mesh must have faces");
        assert!(mesh.verts.iter().all(|v| v.is_finite()));
        // Mesh vertices lie near the block bounds (expanded a bit).
        let near = mesh.verts.iter().all(|v| v.x > 0.15 && v.x < 1.0 && v.y > 0.15 && v.y < 1.0 && v.z > 0.15 && v.z < 1.0);
        assert!(near, "surface nets verts must hug the block");
        let _ = &mut mesh;
    }

    #[test]
    fn kmot_sim5_viscosity_smooths_and_apic_runs() {
        // Viscosity: random-ish velocities diffuse toward uniform; variance drops.
        let mut sim = sim_default();
        sim.config.gravity = Vec3::ZERO.into();
        sim.config.viscosity_base = 0.05; // honey-ish via base
        sim.add_block(Vec3::new(0.3, 0.3, 0.3), Vec3::new(0.8, 0.8, 0.8), 0.1, Vec3::ZERO);
        // Alternate velocities checkerboard.
        for (i, p) in sim.particles.iter_mut().enumerate() {
            p.vel = if i % 2 == 0 { Vec3::new(2.0, 0.0, 0.0) } else { Vec3::new(-2.0, 0.0, 0.0) };
        }
        let var = |s: &LiquidSim| -> f32 {
            let m = s.particles.iter().map(|p| p.vel.x).sum::<f32>() / s.particles.len() as f32;
            s.particles.iter().map(|p| (p.vel.x - m).powi(2)).sum::<f32>() / s.particles.len() as f32
        };
        let v0 = var(&sim);
        for _ in 0..6 {
            sim.step(1.0 / 60.0);
        }
        let v1 = var(&sim);
        assert!(v1 < v0, "viscosity+projection must reduce checkerboard variance: {v0} -> {v1}");
        // APIC mode runs and keeps particles finite/bounded.
        let mut sim2 = sim_default();
        sim2.config.transfer_mode = LiquidTransferMode::Apic;
        sim2.add_block(Vec3::new(0.3, 0.5, 0.3), Vec3::new(0.7, 0.9, 0.7), 0.1, Vec3::new(0.5, 0.0, 0.0));
        for _ in 0..12 {
            sim2.step(1.0 / 60.0);
        }
        assert!(sim2.particles.iter().all(|p| p.pos.is_finite() && p.vel.is_finite()));
        assert!(sim2.particles.iter().any(|p| p.affine.iter().any(|a| a.abs() > 1e-9)), "APIC affine must be populated");
        // CFL: fast particles require more substeps.
        let mut sim3 = sim_default();
        assert_eq!(sim3.cfl_timesteps(0.05), 1);
        sim3.add_particle(Vec3::new(0.5, 0.5, 0.5), Vec3::new(50.0, 0.0, 0.0));
        assert!(sim3.cfl_timesteps(0.05) > 1, "CFL must increase substeps at high speed");
    }

    #[test]
    fn kmot_sim5_inflow_outflow_guiding() {
        let mut sim = sim_default();
        sim.config.gravity = Vec3::ZERO.into();
        sim.add_flow_source(FlowSource { center: Vec3::new(0.2, 0.6, 0.6), radius: 0.12, rate: 600.0, velocity: Vec3::new(1.0, 0.0, 0.0) });
        for _ in 0..20 {
            sim.step(1.0 / 60.0);
        }
        assert!(!sim.particles.is_empty(), "inflow must spawn particles");
        assert!(sim.particles.iter().all(|p| p.pos.is_finite()));
        // Guiding: guide volume pushes velocities toward +Y.
        let mut sim2 = sim_default();
        sim2.config.gravity = Vec3::ZERO.into();
        sim2.config.guide_alpha = 1.0;
        sim2.add_guide(GuideVolume { center: Vec3::new(0.6, 0.6, 0.6), radius: 0.5, velocity: Vec3::new(0.0, 3.0, 0.0) });
        sim2.add_particle(Vec3::new(0.6, 0.6, 0.6), Vec3::ZERO);
        sim2.step(1.0 / 60.0);
        assert!(sim2.particles[0].vel.y > 0.05, "guide must redirect flow: {:?}", sim2.particles[0].vel);
    }

    #[test]
    fn liquid_pcg_incompressibility_and_marching_cubes_watertight_surface() {
        let mut sim = LiquidSim::new(LiquidConfig {
            dims: [14, 14, 14],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [1.4, 1.4, 1.4],
            mesh_upres: 2,
            ..Default::default()
        });
        sim.add_block(
            Vec3::new(0.45, 0.45, 0.45),
            Vec3::new(0.95, 0.95, 0.95),
            0.05,
            Vec3::ZERO,
        );
        sim.particle_to_grid();
        for z in 3..11 {
            for y in 3..11 {
                for x in 4..10 {
                    let i = sim.u_idx(x, y, z);
                    sim.u[i] = ((x as f32) - 7.0) * 0.6;
                }
            }
        }
        let max_div = |s: &LiquidSim| -> f32 {
            let mut m = 0.0f32;
            for z in 4..10 {
                for y in 4..10 {
                    for x in 4..10 {
                        m = m.max(s.divergence_cell(x, y, z).abs());
                    }
                }
            }
            m
        };
        let d0 = max_div(&sim);
        sim.project_pressure();
        let d1 = max_div(&sim);
        assert!(d0 > 0.2 && d1 < d0 * 0.05, "MIC(0)-PCG must project liquid divergence cleanly: {d0} -> {d1}");

        let mesh = sim.surface_mesh();
        assert!(!mesh.faces.is_empty(), "Marching Cubes must extract non-empty liquid mesh");
        assert!(mesh.faces.iter().all(|f| f.verts.len() == 3), "Marching Cubes produces triangles");
        let mut edge_counts: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
        for f in &mesh.faces {
            for k in 0..3 {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                *edge_counts.entry(key).or_insert(0) += 1;
            }
        }
        let open_edges = edge_counts.values().filter(|&&c| c != 2).count();
        assert_eq!(open_edges, 0, "Interior liquid Marching Cubes mesh must be closed manifold");
    }
}
