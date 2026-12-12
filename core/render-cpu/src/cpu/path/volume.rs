//! Heterogeneous 3D Voxel Volume Raymarcher (`render-cpu::cpu::volume`).
//!
//! Renders bounded 3D density/temperature grids (smoke, fire, volumetric clouds) exported from
//! `motion::VolumeGrid3D` with Beer-Lambert extinction, Henyey-Greenstein phase in-scattering,
//! blackbody temperature emission, and volumetric shadow attenuation.

use crate::ir::{Light, Vec3, WorldVolume};

/// Bounded 3D voxel volume grid for heterogeneous smoke/fire/cloud raymarching.
#[derive(Clone, Debug)]
pub struct VolumeGridBox {
    pub dims: [usize; 3],
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub density: Vec<f32>,
    pub temperature: Vec<f32>,
    /// Per-voxel RGB smoke color (K-SIM21/K-SIM7 colored smoke);
    /// empty = use uniform `albedo`.
    pub color: Vec<Vec3>,
    pub albedo: Vec3,
    pub sigma_scale: f32,
    pub emission_scale: f32,
    pub anisotropy: f32,
    /// Raymarch step-rate multiplier (K-REN6; `1.0` = default 24 steps).
    pub step_rate: f32,
    /// Hard cap on march steps (`0` = uncapped beyond step-rate).
    pub max_steps: u32,
}

impl VolumeGridBox {
    /// March step count for a segment of length `span` (K-REN6 step controls).
    pub fn march_steps(&self, span: f32) -> usize {
        let rate = if self.step_rate.is_finite() && self.step_rate > 0.0 {
            self.step_rate
        } else {
            1.0
        };
        let by_rate = (24.0 * rate).ceil() as u32;
        let by_span = (span * 4.0).ceil() as u32;
        let mut steps = by_rate.max(by_span).max(1);
        if self.max_steps > 0 {
            steps = steps.min(self.max_steps);
        }
        steps as usize
    }
}

impl VolumeGridBox {
    pub fn intersect_ray(&self, o: Vec3, d: Vec3, t_max: f32) -> Option<(f32, f32)> {
        let mut t0 = 0.0f32;
        let mut t1 = t_max;
        for (o_i, d_i, mn, mx) in [
            (o.x, d.x, self.bounds_min.x, self.bounds_max.x),
            (o.y, d.y, self.bounds_min.y, self.bounds_max.y),
            (o.z, d.z, self.bounds_min.z, self.bounds_max.z),
        ] {
            if d_i.abs() < 1e-8 {
                if o_i < mn || o_i > mx {
                    return None;
                }
            } else {
                let inv = 1.0 / d_i;
                let mut a = (mn - o_i) * inv;
                let mut b = (mx - o_i) * inv;
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                t0 = t0.max(a);
                t1 = t1.min(b);
                if t0 >= t1 {
                    return None;
                }
            }
        }
        (t1 > t0 && t1 > 1e-5).then_some((t0.max(0.0), t1))
    }

    pub fn sample_trilinear(&self, p: Vec3) -> (f32, f32) {
        let [nx, ny, nz] = self.dims;
        if nx < 2 || ny < 2 || nz < 2 || self.density.len() < nx * ny * nz {
            return (0.0, 0.0);
        }
        let ext = (self.bounds_max - self.bounds_min).max(Vec3::splat(1e-4));
        let u = (p.x - self.bounds_min.x) / ext.x;
        let v = (p.y - self.bounds_min.y) / ext.y;
        let w = (p.z - self.bounds_min.z) / ext.z;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&w) {
            return (0.0, 0.0);
        }
        let fx = u * (nx - 1) as f32;
        let fy = v * (ny - 1) as f32;
        let fz = w * (nz - 1) as f32;
        let x0 = (fx.floor() as usize).min(nx - 1);
        let y0 = (fy.floor() as usize).min(ny - 1);
        let z0 = (fz.floor() as usize).min(nz - 1);
        let x1 = (x0 + 1).min(nx - 1);
        let y1 = (y0 + 1).min(ny - 1);
        let z1 = (z0 + 1).min(nz - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let tz = fz - z0 as f32;
        let idx = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
        let interp = |buf: &[f32]| -> f32 {
            if buf.len() < nx * ny * nz {
                return 0.0;
            }
            let x00 = buf[idx(x0, y0, z0)] + (buf[idx(x1, y0, z0)] - buf[idx(x0, y0, z0)]) * tx;
            let x10 = buf[idx(x0, y1, z0)] + (buf[idx(x1, y1, z0)] - buf[idx(x0, y1, z0)]) * tx;
            let x01 = buf[idx(x0, y0, z1)] + (buf[idx(x1, y0, z1)] - buf[idx(x0, y0, z1)]) * tx;
            let x11 = buf[idx(x0, y1, z1)] + (buf[idx(x1, y1, z1)] - buf[idx(x0, y1, z1)]) * tx;
            let y0v = x00 + (x10 - x00) * ty;
            let y1v = x01 + (x11 - x01) * ty;
            (y0v + (y1v - y0v) * tz).max(0.0)
        };
        (interp(&self.density), interp(&self.temperature))
    }

    /// Trilinear RGB color sample (K-SIM21); `albedo` when no color field.
    pub fn sample_color_trilinear(&self, p: Vec3) -> Vec3 {
        let [nx, ny, nz] = self.dims;
        let n = nx * ny * nz;
        if self.color.len() < n || nx < 2 || ny < 2 || nz < 2 {
            return self.albedo;
        }
        let ext = (self.bounds_max - self.bounds_min).max(Vec3::splat(1e-4));
        let u = (p.x - self.bounds_min.x) / ext.x;
        let v = (p.y - self.bounds_min.y) / ext.y;
        let w = (p.z - self.bounds_min.z) / ext.z;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&w) {
            return self.albedo;
        }
        let fx = u * (nx - 1) as f32;
        let fy = v * (ny - 1) as f32;
        let fz = w * (nz - 1) as f32;
        let x0 = (fx.floor() as usize).min(nx - 1);
        let y0 = (fy.floor() as usize).min(ny - 1);
        let z0 = (fz.floor() as usize).min(nz - 1);
        let x1 = (x0 + 1).min(nx - 1);
        let y1 = (y0 + 1).min(ny - 1);
        let z1 = (z0 + 1).min(nz - 1);
        let (tx, ty, tz) = (fx - x0 as f32, fy - y0 as f32, fz - z0 as f32);
        let idx = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };
        let chan = |get: &dyn Fn(Vec3) -> f32| -> f32 {
            let g = |x: usize, y: usize, z: usize| get(self.color[idx(x, y, z)]);
            let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
            l(
                l(l(g(x0, y0, z0), g(x1, y0, z0), tx), l(g(x0, y1, z0), g(x1, y1, z0), tx), ty),
                l(l(g(x0, y0, z1), g(x1, y0, z1), tx), l(g(x0, y1, z1), g(x1, y1, z1), tx), ty),
                tz,
            )
        };
        Vec3::new(
            chan(&|c| c.x).max(0.0),
            chan(&|c| c.y).max(0.0),
            chan(&|c| c.z).max(0.0),
        )
    }
}

/// Maps dimensionless normalized fire temperature `[0..10]` into linear HDR blackbody emission RGB.
pub fn blackbody_fire_emission(temp: f32) -> Vec3 {
    let t = (temp - 0.35).max(0.0);
    if t <= 1e-4 {
        return Vec3::ZERO;
    }
    let intensity = t * t * 0.85;
    let heat = (t / 3.2).clamp(0.0, 1.0);
    let r = 1.0;
    let g = 0.18 + 0.72 * heat;
    let b = 0.02 + 0.45 * heat * heat;
    Vec3::new(r, g, b) * intensity
}

/// Marches heterogeneous [`VolumeGridBox`] list along `(ray_o, ray_d)` up to `max_t`,
/// returning `(total_transmittance, accumulated_radiance)`.
pub fn raymarch_volume_grids(
    grids: &[VolumeGridBox],
    lights: &[Light],
    env_sky: Vec3,
    ray_o: Vec3,
    ray_d: Vec3,
    max_t: f32,
    jitter: f32,
) -> (f32, Vec3) {
    let mut tr_total = 1.0f32;
    let mut rad_total = Vec3::ZERO;
    for grid in grids {
        let Some((t0, t1)) = grid.intersect_ray(ray_o, ray_d, max_t) else {
            continue;
        };
        let steps = grid.march_steps(t1 - t0);
        let dt = (t1 - t0) / steps as f32;
        if dt <= 1e-5 {
            continue;
        }
        let mut tr = 1.0f32;
        let g = grid.anisotropy.clamp(-0.9, 0.9);
        for s in 0..steps {
            let t = t0 + (s as f32 + 0.25 + 0.5 * jitter.clamp(0.0, 1.0)) * dt;
            let p = ray_o + ray_d * t;
            let (dens, temp) = grid.sample_trilinear(p);
            let sigma_t = dens * grid.sigma_scale.max(0.0);
            if sigma_t <= 1e-5 && temp <= 0.35 {
                continue;
            }
            let step_tr = (-sigma_t * dt).exp();
            let emit = blackbody_fire_emission(temp) * grid.emission_scale.max(0.0);
            // K-SIM21: per-voxel RGB smoke color modulates scattering.
            let albedo = grid.sample_color_trilinear(p);
            let mut scatter = env_sky * 0.25 * albedo;
            for lgt in lights.iter().take(4) {
                let to_l = match lgt.kind {
                    crate::ir::LightKind::Sun { .. } => (-lgt.dir).normalize(),
                    _ => (lgt.pos - p).normalize(),
                };
                let phase = WorldVolume::eval_hg(ray_d.dot(to_l), g);
                scatter += lgt.radiance() * phase * 0.08 * albedo;
            }
            let step_contrib = (emit + scatter * sigma_t) * ((1.0 - step_tr) / sigma_t.max(1e-3)).min(dt);
            rad_total += step_contrib * tr * tr_total;
            tr *= step_tr;
            if tr < 0.01 {
                break;
            }
        }
        tr_total *= tr;
    }
    (tr_total, rad_total)
}

/// Computes optical transmittance along a shadow ray passing through heterogeneous volume grids.
pub fn shadow_transmittance_volume_grids(
    grids: &[VolumeGridBox],
    origin: Vec3,
    dir: Vec3,
    max_t: f32,
) -> f32 {
    let mut tr = 1.0f32;
    let steps = 12usize;
    for grid in grids {
        let Some((t0, t1)) = grid.intersect_ray(origin, dir, max_t) else {
            continue;
        };
        let dt = (t1 - t0) / steps as f32;
        let mut tau = 0.0f32;
        for s in 0..steps {
            let t = t0 + (s as f32 + 0.5) * dt;
            let (dens, _) = grid.sample_trilinear(origin + dir * t);
            tau += dens * grid.sigma_scale.max(0.0) * dt;
        }
        tr *= (-tau).exp();
        if tr < 0.01 {
            return 0.0;
        }
    }
    tr
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::render_scene;
    use crate::ir::{Camera, EnvConfig, EnvPreset, RenderConfig, RenderEngineKind, Scene};

    #[test]
    fn heterogeneous_fire_volume_grid_emits_warm_glow_in_cycles() {
        let nx = 8usize;
        let ny = 8usize;
        let nz = 8usize;
        let mut density = vec![0.0f32; nx * ny * nz];
        let mut temperature = vec![0.0f32; nx * ny * nz];
        for z in 2..6 {
            for y in 2..6 {
                for x in 2..6 {
                    let i = (z * ny + y) * nx + x;
                    density[i] = 2.0;
                    temperature[i] = 3.5;
                }
            }
        }
        let mut scene = Scene::default();
        scene.env = EnvConfig {
            preset: EnvPreset::Solid(Vec3::ZERO),
            ..Default::default()
        };
        scene.camera = Camera {
            pos: Vec3::new(0.0, -3.2, 0.5),
            target: Vec3::new(0.0, 0.0, 0.5),
            up: Vec3::Z,
            fov_y_deg: 40.0,
            ..Default::default()
        };
        scene.volume_grids.push(VolumeGridBox {
            dims: [nx, ny, nz],
            bounds_min: Vec3::new(-0.8, -0.8, -0.3),
            bounds_max: Vec3::new(0.8, 0.8, 1.3),
            density,
            temperature,
            color: Vec::new(),
            albedo: Vec3::new(0.8, 0.8, 0.8),
            sigma_scale: 1.5,
            emission_scale: 2.0,
            anisotropy: 0.3,
            step_rate: 1.0,
            max_steps: 0,
        });
        let cfg = RenderConfig {
            width: 32,
            height: 32,
            engine: RenderEngineKind::Path,
            spp: 4,
            max_bounces: 1,
            ..Default::default()
        };
        let out = render_scene(&scene, &cfg);
        let center_idx = ((16 * 32 + 16) * 4) as usize;
        assert!(
            out.rgba8[center_idx] > 40 && out.rgba8[center_idx] > out.rgba8[center_idx + 2],
            "fire volume must glow warm red/orange at center: {:?}",
            &out.rgba8[center_idx..center_idx + 4]
        );
    }
}
