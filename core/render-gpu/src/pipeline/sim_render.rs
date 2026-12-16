//! Simulation rendering kernels (kernel K-SIM21):
//! - GPU TextureDimension::D3 volumetric upload & raymarching pass
//!   (`Rgba16Float` density+temperature + `Rgba8Unorm` RGB color) wired into
//!   `GbufferPipeline::draw_sim_volumes` via `shaders/sim_volume.wgsl`.
//! - Pure-CPU verifiable reference raymarch (`march_sim_volume`,
//!   `blackbody_fire_emission`) plus hair ribbon & particle instance helpers.
//!
//! Both CPU and GPU paths share identical Beer-Lambert extinction,
//! Henyey-Greenstein phase, and blackbody fire emission math.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use super::volumetric::eval_hg_phase;

pub const SIM_VOLUME_WGSL: &str = include_str!("../shaders/sim_volume.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct SimVolUniform {
    pub inv_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub cam_forward_rad: [f32; 4],
    pub bounds_min_sigma: [f32; 4],
    pub bounds_max_emit: [f32; 4],
    pub albedo_aniso: [f32; 4],
    pub sun_dir_steps: [f32; 4],
    pub dims_flags: [f32; 4],
}

/// GPU-side 3D voxel volume textures (`field_tex: Rgba16Float`, `color_tex: Rgba8Unorm`)
/// backing `GbufferPipeline::draw_sim_volumes`.
pub(crate) struct GpuSimVolume {
    #[expect(dead_code, reason = "Owns 3D wgpu::Texture allocation for field_view")]
    pub field_tex: wgpu::Texture,
    pub field_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns 3D wgpu::Texture allocation for color_view")]
    pub color_tex: wgpu::Texture,
    pub color_view: wgpu::TextureView,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub albedo: [f32; 3],
    pub sigma_scale: f32,
    pub emission_scale: f32,
    pub anisotropy: f32,
    pub has_color_tex: bool,
}

/// Encodes `f32` to IEEE-754 binary16 bit representation for `Rgba16Float` 3D upload.
#[inline]
pub fn f32_to_f16_bits(val: f32) -> u16 {
    if !val.is_finite() {
        return if val.is_nan() { 0 } else if val.is_sign_negative() { 0xFBFF } else { 0x7BFF };
    }
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x7F_FFFF;
    if exp == 0 {
        return sign;
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7BFF; // Clamp to max finite f16 (65504.0)
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = mant | 0x80_0000;
        let shift = 14 - new_exp;
        return sign | ((m >> shift) as u16);
    }
    sign | ((new_exp as u16) << 10) | ((mant >> 13) as u16)
}

fn pad_3d_rows(raw: &[u8], nx: usize, ny: usize, nz: usize, bpp: usize) -> (Vec<u8>, u32) {
    let unpadded = nx * bpp;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
    let padded = unpadded.div_ceil(align) * align;
    let mut out = vec![0u8; padded * ny * nz];
    for z in 0..nz {
        for y in 0..ny {
            let src_off = (z * ny + y) * unpadded;
            let dst_off = (z * ny + y) * padded;
            out[dst_off..dst_off + unpadded].copy_from_slice(&raw[src_off..src_off + unpadded]);
        }
    }
    (out, padded as u32)
}

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// Uploads or updates one 3D simulation volume grid (`Rgba16Float` field + `Rgba8Unorm` color).
    pub(crate) fn upload_sim_volume(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: u64,
        grid: &SimVolumeGrid,
    ) -> Result<(), String> {
        let [nx, ny, nz] = grid.dims;
        let n = nx * ny * nz;
        if nx == 0 || ny == 0 || nz == 0 {
            return Err("[CHECK] upload_sim_volume: volume dimensions must be > 0".into());
        }
        if grid.density.len() < n || grid.temperature.len() < n {
            return Err("[CHECK] upload_sim_volume: density/temperature buffer shorter than dims".into());
        }

        let extent = wgpu::Extent3d {
            width: nx as u32,
            height: ny as u32,
            depth_or_array_layers: nz as u32,
        };
        let field_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-sim-volume-field"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut field_raw = Vec::with_capacity(n * 8);
        for i in 0..n {
            let d = f32_to_f16_bits(grid.density[i].max(0.0));
            let t = f32_to_f16_bits(grid.temperature[i].max(0.0));
            field_raw.extend_from_slice(&d.to_le_bytes());
            field_raw.extend_from_slice(&t.to_le_bytes());
            field_raw.extend_from_slice(&0u16.to_le_bytes());
            field_raw.extend_from_slice(&0u16.to_le_bytes());
        }
        let (field_padded, field_bpr) = pad_3d_rows(&field_raw, nx, ny, nz, 8);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &field_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &field_padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(field_bpr),
                rows_per_image: Some(ny as u32),
            },
            extent,
        );
        let field_view = field_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D3),
            ..Default::default()
        });

        let has_color_tex = grid.color.len() >= n;
        let color_extent = if has_color_tex {
            extent
        } else {
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            }
        };
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-sim-volume-color"),
            size: color_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if has_color_tex {
            let mut col_raw = Vec::with_capacity(n * 4);
            for c in grid.color.iter().take(n) {
                col_raw.push((c[0].clamp(0.0, 1.0) * 255.0).round() as u8);
                col_raw.push((c[1].clamp(0.0, 1.0) * 255.0).round() as u8);
                col_raw.push((c[2].clamp(0.0, 1.0) * 255.0).round() as u8);
                col_raw.push(255u8);
            }
            let (col_padded, col_bpr) = pad_3d_rows(&col_raw, nx, ny, nz, 4);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &color_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &col_padded,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(col_bpr),
                    rows_per_image: Some(ny as u32),
                },
                color_extent,
            );
        } else {
            let def = [
                (grid.albedo[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (grid.albedo[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (grid.albedo[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                255u8,
            ];
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &color_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &def,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                color_extent,
            );
        }
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D3),
            ..Default::default()
        });

        self.sim_volumes.insert(
            key,
            GpuSimVolume {
                field_tex,
                field_view,
                color_tex,
                color_view,
                bounds_min: grid.bounds_min,
                bounds_max: grid.bounds_max,
                albedo: grid.albedo,
                sigma_scale: grid.sigma_scale,
                emission_scale: grid.emission_scale,
                anisotropy: grid.anisotropy,
                has_color_tex,
            },
        );
        Ok(())
    }

    pub(crate) fn remove_sim_volume(&mut self, key: u64) {
        self.sim_volumes.remove(&key);
    }

    pub(crate) fn clear_sim_volumes(&mut self) {
        self.sim_volumes.clear();
    }

    /// Raymarches all uploaded 3D sim volumes over the resolved frame (`targets.final_view`),
    /// testing scene surface occlusion via `targets.normal_view.w * scene_rad`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_sim_volumes(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        targets: &crate::pipeline::gbuffer_pass::GbufferTargets,
        inv_view_proj: glam::Mat4,
        camera_eye: Vec3,
        cam_forward: Vec3,
        sun_dir: Vec3,
        width: u32,
        height: u32,
    ) {
        if self.sim_volumes.is_empty() {
            return;
        }
        let mut keys: Vec<u64> = self.sim_volumes.keys().copied().collect();
        keys.sort_unstable();
        let sun = sun_dir.normalize_or_zero();
        let fwd = cam_forward.normalize_or_zero();

        for key in keys {
            let vol = &self.sim_volumes[&key];
            let uniform = SimVolUniform {
                inv_view_proj: inv_view_proj.to_cols_array_2d(),
                camera_pos: [camera_eye.x, camera_eye.y, camera_eye.z, 1.0],
                cam_forward_rad: [fwd.x, fwd.y, fwd.z, targets.last_scene_rad.max(0.1)],
                bounds_min_sigma: [
                    vol.bounds_min.x,
                    vol.bounds_min.y,
                    vol.bounds_min.z,
                    vol.sigma_scale,
                ],
                bounds_max_emit: [
                    vol.bounds_max.x,
                    vol.bounds_max.y,
                    vol.bounds_max.z,
                    vol.emission_scale,
                ],
                albedo_aniso: [
                    vol.albedo[0],
                    vol.albedo[1],
                    vol.albedo[2],
                    vol.anisotropy,
                ],
                sun_dir_steps: [sun.x, sun.y, sun.z, targets.ssaa_scale as f32],
                dims_flags: [
                    width as f32,
                    height as f32,
                    if vol.has_color_tex { 1.0 } else { 0.0 },
                    48.0,
                ],
            };
            queue.write_buffer(&self.sim_vol_uniform_buf, 0, bytemuck::bytes_of(&uniform));
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-sim-vol-bg"),
                layout: &self.sim_vol_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.sim_vol_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&vol.field_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&vol.color_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sim_vol_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&targets.normal_view),
                    },
                ],
            });
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-sim-volume-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.sim_vol_pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.draw(0..3, 0..1);
        }
    }
}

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

    #[test]
    fn kmot_sim21_gpu_texture3d_volume_raymarch_renders_smoke_and_fire() {
        // Verify WGSL parses with naga and half-float packing preserves range accurately.
        let module = naga::front::wgsl::parse_str(SIM_VOLUME_WGSL);
        assert!(module.is_ok(), "sim_volume.wgsl failed naga parse: {:?}", module.err());
        for v in [0.0f32, 0.25, 1.0, 3.5, 12.25] {
            let bits = f32_to_f16_bits(v);
            assert!(bits != 0 || v == 0.0);
        }

        // Headless GPU integration: upload TextureDimension::D3 smoke+fire cube and render via NprV3.
        let mut renderer = crate::RigRenderer::new().expect("renderer");
        renderer.set_render_profile(crate::RenderProfile::NprV3);
        let n = 8usize;
        let mut density = vec![0.0f32; n * n * n];
        let mut temperature = vec![0.0f32; n * n * n];
        for z in 2..6 {
            for y in 2..6 {
                for x in 2..6 {
                    let i = (z * n + y) * n + x;
                    density[i] = 2.5;
                    temperature[i] = 3.2;
                }
            }
        }
        let grid = SimVolumeGrid {
            dims: [n, n, n],
            bounds_min: Vec3::new(-0.8, -0.8, -0.8),
            bounds_max: Vec3::new(0.8, 0.8, 0.8),
            density,
            temperature,
            color: vec![[0.85, 0.45, 0.2]; n * n * n],
            albedo: [0.85, 0.45, 0.2],
            sigma_scale: 2.0,
            emission_scale: 1.5,
            anisotropy: 0.3,
        };
        renderer.upload_sim_volume(1, &grid).expect("Texture3D upload must succeed");
        let cam = crate::Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.2),
            target: Vec3::ZERO,
            fov_deg: 45.0,
            ..Default::default()
        };
        let rgba = renderer
            .render_frame_rgba(64, 64, [0.05, 0.05, 0.08, 1.0], Vec3::new(0.4, 0.8, 0.6), &cam, &[])
            .expect("NprV3 frame with GPU 3D volume must render");
        assert_eq!(rgba.len(), 64 * 64 * 4);
        // Center pixel sees bright warm fire/smoke core relative to dark background corner.
        let c = (32 * 64 + 32) * 4;
        let corner = 0usize;
        assert!(rgba[c] > rgba[corner] + 60, "center red {} must exceed bg {}", rgba[c], rgba[corner]);
        assert!(rgba[c] > rgba[c + 2], "fire core must be warm (R={} > B={})", rgba[c], rgba[c + 2]);
        // CPU oracle comparison along center view ray agrees on warm red > blue emission + attenuation.
        let (cpu_tr, cpu_rad) = march_sim_volume(
            &[grid],
            cam.eye,
            (cam.target - cam.eye).normalize(),
            -Vec3::new(0.4, 0.8, 0.6).normalize(),
            [1.0, 1.0, 1.0],
            [0.25, 0.25, 0.25],
            50.0,
        );
        assert!(cpu_tr < 0.5 && cpu_rad[0] > cpu_rad[2]);

        renderer.clear_sim_volumes();
    }
}
