//! Simulation rendering kernels (kernel K-SIM21, pure-leaf CPU mirrors
//! of the GPU passes): volumetric raymarching over uploaded sim grids
//! (density/temperature/RGB color from `motion::VolumeGrid3D` exports),
//! camera-facing hair ribbon segments, and particle instance helpers
//! (motion-blur center, billboard corners).
//!
//! The WGSL side consumes the same grid layouts via Texture3D uploads
//! (see `GPU_VOLUMETRIC_WGSL_NOTES`); these Rust kernels are the
//! verifiable reference implementation whose formulas the shader
//! mirrors (Beer-Lambert extinction, Henyey-Greenstein phase via
//! `volumetric::eval_hg_phase`, blackbody fire emission identical to
//! the `render-cpu` path tracer so GPU/CPU fire matches by construction).
//!
//! Deviations (documented): no live wgpu Texture3D upload path in this
//! kernel (headless-verifiable reference + shared settings only);
//! hair ribbons are generated per segment on the CPU mirror (GPU curve
//! instancing consumes the same vertex layout); TLAS/BLAS incremental
//! refit for deforming meshes remains in the BVH owner.

use glam::Vec3;

use super::volumetric::eval_hg_phase;

/// Dense heterogeneous sim volume grid (layout mirrors
/// `motion::VolumeGrid3D::export_voxel_data`: index `(z*ny + y)*nx + x`).
#[derive(Debug, Clone)]
pub struct SimVolumeGrid {
    pub dims: [usize; 3],
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub density: Vec<f32>,
    pub temperature: Vec<f32>,
    /// Per-voxel RGB smoke color; empty = uniform `albedo`.
    pub color: Vec<[f32; 3]>,
    pub albedo: [f32; 3],
    pub sigma_scale: f32,
    pub emission_scale: f32,
    pub anisotropy: f32,
}

impl SimVolumeGrid {
    fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    /// Slab intersection; returns `(t0, t1)` within `[0, max_t]`.
    pub fn intersect_ray(&self, o: Vec3, d: Vec3, max_t: f32) -> Option<(f32, f32)> {
        let mut t0 = 0.0f32;
        let mut t1 = max_t;
        for a in 0..3 {
            let (oi, di, mn, mx) = (
                o.to_array()[a],
                d.to_array()[a],
                self.bounds_min.to_array()[a],
                self.bounds_max.to_array()[a],
            );
            if di.abs() < 1e-8 {
                if oi < mn || oi > mx {
                    return None;
                }
            } else {
                let inv = 1.0 / di;
                let mut tmin = (mn - oi) * inv;
                let mut tmax = (mx - oi) * inv;
                if tmin > tmax {
                    std::mem::swap(&mut tmin, &mut tmax);
                }
                t0 = t0.max(tmin);
                t1 = t1.min(tmax);
                if t0 >= t1 {
                    return None;
                }
            }
        }
        (t1 > t0 && t1 > 1e-5).then_some((t0.max(0.0), t1))
    }

    /// Trilinear `(density, temperature, rgb)` sample at world `p`.
    pub fn sample_trilinear(&self, p: Vec3) -> (f32, f32, [f32; 3]) {
        let [nx, ny, nz] = self.dims;
        let n = nx * ny * nz;
        if nx < 2 || ny < 2 || nz < 2 || self.density.len() < n {
            return (0.0, 0.0, self.albedo);
        }
        let ext = (self.bounds_max - self.bounds_min).max(Vec3::splat(1e-4));
        let rel = (p - self.bounds_min) / ext;
        if !(0.0..=1.0).contains(&rel.x) || !(0.0..=1.0).contains(&rel.y) || !(0.0..=1.0).contains(&rel.z) {
            return (0.0, 0.0, self.albedo);
        }
        let (fx, fy, fz) = (rel.x * (nx - 1) as f32, rel.y * (ny - 1) as f32, rel.z * (nz - 1) as f32);
        let (x0, y0, z0) = (fx.floor() as usize, fy.floor() as usize, fz.floor() as usize);
        let (x1, y1, z1) = ((x0 + 1).min(nx - 1), (y0 + 1).min(ny - 1), (z0 + 1).min(nz - 1));
        let (tx, ty, tz) = (fx - x0 as f32, fy - y0 as f32, fz - z0 as f32);
        let interp = |buf: &[f32]| -> f32 {
            if buf.len() < n {
                return 0.0;
            }
            let g = |x: usize, y: usize, z: usize| buf[self.idx(x, y, z)];
            let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
            l(
                l(l(g(x0, y0, z0), g(x1, y0, z0), tx), l(g(x0, y1, z0), g(x1, y1, z0), tx), ty),
                l(l(g(x0, y0, z1), g(x1, y0, z1), tx), l(g(x0, y1, z1), g(x1, y1, z1), tx), ty),
                tz,
            )
            .max(0.0)
        };
        let color = if self.color.len() >= n {
            let chan = |c: usize| -> f32 {
                let buf: Vec<f32> = self.color.iter().map(|v| v[c]).collect();
                interp(&buf)
            };
            [chan(0), chan(1), chan(2)]
        } else {
            self.albedo
        };
        (interp(&self.density), interp(&self.temperature), color)
    }
}

/// Blackbody fire emission — formula-identical to the `render-cpu`
/// path tracer (`cpu::path::volume::blackbody_fire_emission`) so GPU
/// and CPU fire agree by construction.
pub fn blackbody_fire_emission(temp: f32) -> [f32; 3] {
    let t = (temp - 0.35).max(0.0);
    if t <= 1e-4 {
        return [0.0; 3];
    }
    let intensity = t * t * 0.85;
    let heat = (t / 3.2).clamp(0.0, 1.0);
    [intensity, (0.18 + 0.72 * heat) * intensity, (0.02 + 0.45 * heat * heat) * intensity]
}

/// Reference raymarch over sim grids: Beer-Lambert extinction +
/// Henyey-Greenstein in-scattering from one directional light +
/// blackbody emission. Returns `(transmittance, radiance_rgb)`.
/// Mirrors `render-cpu` `raymarch_volume_grids` step math.
pub fn march_sim_volume(
    grids: &[SimVolumeGrid],
    ray_origin: Vec3,
    ray_dir: Vec3,
    light_dir: Vec3,
    light_radiance: [f32; 3],
    env_rgb: [f32; 3],
    max_t: f32,
) -> (f32, [f32; 3]) {
    let dir = ray_dir.normalize_or_zero();
    let to_light = (-light_dir).normalize_or_zero();
    let mut tr_total = 1.0f32;
    let mut rad = [0.0f32; 3];
    for grid in grids {
        let Some((t0, t1)) = grid.intersect_ray(ray_origin, dir, max_t) else {
            continue;
        };
        let span = t1 - t0;
        let steps = ((span * 4.0).ceil() as usize).clamp(1, 128);
        let dt = span / steps as f32;
        if dt <= 1e-5 {
            continue;
        }
        let g = grid.anisotropy.clamp(-0.9, 0.9);
        let phase = eval_hg_phase(dir.dot(to_light), g);
        let mut tr = 1.0f32;
        for s in 0..steps {
            let t = t0 + (s as f32 + 0.25) * dt;
            let p = ray_origin + dir * t;
            let (dens, temp, albedo) = grid.sample_trilinear(p);
            let sigma = dens * grid.sigma_scale.max(0.0);
            if sigma <= 1e-5 && temp <= 0.35 {
                continue;
            }
            let step_tr = (-sigma * dt).exp();
            let emit = blackbody_fire_emission(temp);
            let emit = [
                emit[0] * grid.emission_scale.max(0.0),
                emit[1] * grid.emission_scale.max(0.0),
                emit[2] * grid.emission_scale.max(0.0),
            ];
            let mut scatter = [
                env_rgb[0] * 0.25 * albedo[0],
                env_rgb[1] * 0.25 * albedo[1],
                env_rgb[2] * 0.25 * albedo[2],
            ];
            for c in 0..3 {
                scatter[c] += light_radiance[c] * phase * 0.08 * albedo[c];
            }
            let w = ((1.0 - step_tr) / sigma.max(1e-3)).min(dt);
            for c in 0..3 {
                rad[c] += (emit[c] + scatter[c] * sigma) * w * tr * tr_total;
            }
            tr *= step_tr;
            if tr < 0.01 {
                break;
            }
        }
        tr_total *= tr;
    }
    (tr_total, rad)
}

/// Camera-facing hair ribbon quad for one strand segment.
/// Vertices: `[p0-left, p0-right, p1-right, p1-left]`; the side vector
/// is perpendicular to both the segment direction and the view ray.
pub fn hair_ribbon_segment(p0: Vec3, p1: Vec3, width: f32, camera_pos: Vec3) -> [Vec3; 4] {
    let dir = (p1 - p0).normalize_or_zero();
    let mid = (p0 + p1) * 0.5;
    let view = (camera_pos - mid).normalize_or_zero();
    let mut side = dir.cross(view);
    if side.length_squared() < 1e-12 {
        side = if dir.y.abs() < 0.9 { dir.cross(Vec3::Y) } else { dir.cross(Vec3::X) };
    }
    side = side.normalize_or_zero();
    let h = width.max(0.0) * 0.5;
    [p0 - side * h, p0 + side * h, p1 + side * h, p1 - side * h]
}

/// Motion-blur shutter center for an instanced particle:
/// `pos + vel * shutter * 0.5` for a shutter interval starting at `pos`.
pub fn particle_motion_center(pos: Vec3, vel: Vec3, shutter: f32) -> Vec3 {
    pos + vel * (shutter.max(0.0) * 0.5)
}

/// Camera-facing billboard corners `[BL, BR, TR, TL]`.
pub fn billboard_corners(center: Vec3, right: Vec3, up: Vec3, half_size: f32) -> [Vec3; 4] {
    let r = right.normalize_or_zero() * half_size;
    let u = up.normalize_or_zero() * half_size;
    [
        center - r - u,
        center + r - u,
        center + r + u,
        center - r + u,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_grid(density: f32, temp: f32, color: Vec<[f32; 3]>) -> SimVolumeGrid {
        let n = 8usize;
        SimVolumeGrid {
            dims: [n, n, n],
            bounds_min: Vec3::new(-1.0, -1.0, -1.0),
            bounds_max: Vec3::new(1.0, 1.0, 1.0),
            density: vec![density; n * n * n],
            temperature: vec![temp; n * n * n],
            color,
            albedo: [0.8, 0.8, 0.8],
            sigma_scale: 1.5,
            emission_scale: 2.0,
            anisotropy: 0.3,
        }
    }

    #[test]
    fn kmot_sim21_sim_volume_attenuates_and_emits() {
        let origin = Vec3::new(-3.0, 0.0, 0.0);
        let dir = Vec3::X;
        // Empty grid: full transmittance, no radiance (no lights/env).
        let empty = solid_grid(0.0, 0.0, vec![]);
        let (tr, rad) = march_sim_volume(&[empty], origin, dir, Vec3::NEG_Z, [0.0; 3], [0.0; 3], 100.0);
        assert!((tr - 1.0).abs() < 1e-6);
        assert_eq!(rad, [0.0; 3]);
        // Dense cold grid attenuates strongly.
        let dense = solid_grid(2.0, 0.0, vec![]);
        let (tr2, _) = march_sim_volume(&[dense.clone()], origin, dir, Vec3::NEG_Z, [0.0; 3], [0.0; 3], 100.0);
        assert!(tr2 < 0.2, "dense grid must attenuate: tr={tr2}");
        // Hot grid emits warm (red-dominant) radiance.
        let hot = solid_grid(1.0, 3.5, vec![]);
        let (_, rad3) = march_sim_volume(&[hot], origin, dir, Vec3::NEG_Z, [0.0; 3], [0.0; 3], 100.0);
        assert!(rad3[0] > 0.05 && rad3[0] > rad3[2], "hot grid emits warm: {rad3:?}");
        // Blackbody formula spot values (mirror of render-cpu).
        assert_eq!(blackbody_fire_emission(0.35), [0.0; 3]);
        let bb = blackbody_fire_emission(3.55);
        assert!(bb[0] > bb[1] && bb[1] > bb[2] && bb[0] > 5.0, "blackbody ramp {bb:?}");
        // Red smoke color via color field: scattered radiance reddens.
        let n = 8 * 8 * 8;
        let red = solid_grid(1.0, 0.0, vec![[1.0, 0.05, 0.02]; n]);
        let (_, rad4) = march_sim_volume(&[red], origin, dir, Vec3::NEG_Z, [0.0; 3], [1.0, 1.0, 1.0], 100.0);
        assert!(rad4[0] > rad4[1] * 3.0, "red smoke radiance: {rad4:?}");
    }

    #[test]
    fn kmot_sim21_hair_ribbon_and_particle_instances() {
        // Ribbon along +Z, camera at +X: side must be ±Y (perpendicular to view).
        let cam = Vec3::new(2.0, 0.0, 1.0);
        let quad = hair_ribbon_segment(Vec3::ZERO, Vec3::Z, 0.1, cam);
        let side = quad[1] - quad[0];
        let view = (cam - Vec3::new(0.0, 0.0, 0.5)).normalize();
        assert!(side.dot(view).abs() < 1e-5, "ribbon side perpendicular to view: {side:?}");
        assert!((side.length() - 0.1).abs() < 1e-6, "ribbon width preserved: {}", side.length());
        assert!((quad[2] - quad[3]).length() > 0.09);
        // Motion-blur center at shutter midpoint.
        let c = particle_motion_center(Vec3::new(1.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), 0.02);
        assert!((c.x - 1.04).abs() < 1e-6, "shutter center {c:?}");
        assert_eq!(particle_motion_center(Vec3::ONE, Vec3::new(9.0, 0.0, 0.0), 0.0), Vec3::ONE);
        // Billboard corners.
        let corners = billboard_corners(Vec3::new(1.0, 2.0, 3.0), Vec3::X, Vec3::Y, 0.5);
        assert_eq!(corners[0], Vec3::new(0.5, 1.5, 3.0));
        assert_eq!(corners[2], Vec3::new(1.5, 2.5, 3.0));
    }
}
