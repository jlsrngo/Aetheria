//! GPU wavefront path tracer (kernel K-REN2, v1): a `wgpu` compute-shader
//! integrator over a flat triangle soup — per-pixel independent paths with
//! Möller–Trumbore brute-force intersection, next-event estimation to a
//! directional sun (shadow rays), cosine-weighted diffuse bounces with
//! Russian roulette, emissive surfaces, and a gradient sky. Accumulation is
//! done in a storage buffer across `spp` dispatches (one sample per pixel
//! per dispatch, seeded per sample), then a convert pass tonemaps to RGBA8.
//!
//! Documented v1 limits: diffuse-only BSDF (no glossy/transmission/volume),
//! brute-force intersection (no BVH upload yet), painter-ordered flat soup
//! with per-triangle flat normals. The CPU Jolteon renderer remains the
//! production oracle; this backend proves the wavefront architecture and
//! converges to the same images on diffuse scenes.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};
use wgpu::util::DeviceExt;

/// One triangle for the wavefront integrator (64 bytes, GPU-packed).
/// `normal.w` carries emission luminance (emission colour = albedo);
/// `albedo` is linear RGB (w unused).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Pod, Zeroable)]
#[repr(C)]
pub struct WavefrontTriangle {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub normal: [f32; 4],
    pub albedo: [f32; 4],
    pub unused: [f32; 4],
}

impl WavefrontTriangle {
    pub fn new(a: [f32; 3], b: [f32; 3], c: [f32; 3], albedo: [f32; 3], emission: f32) -> Self {
        let u = glam::Vec3::from_array(b) - glam::Vec3::from_array(a);
        let v = glam::Vec3::from_array(c) - glam::Vec3::from_array(a);
        let n = u.cross(v).normalize_or_zero();
        Self {
            a: [a[0], a[1], a[2], 0.0],
            b: [b[0], b[1], b[2], 0.0],
            c: [c[0], c[1], c[2], 0.0],
            normal: [n.x, n.y, n.z, emission.max(0.0)],
            albedo: [albedo[0], albedo[1], albedo[2], 1.0],
            unused: [0.0; 4],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        for (label, v) in [("a", self.a), ("b", self.b), ("c", self.c), ("normal", self.normal), ("albedo", self.albedo)] {
            if v.iter().any(|x| !x.is_finite()) {
                return Err(format!("[CHECK] wavefront triangle {label} contains NaN/Inf"));
            }
        }
        Ok(())
    }

    /// Builds flat-shaded triangles from indexed positions with one material.
    pub fn from_positions(
        positions: &[[f32; 3]],
        indices: &[u32],
        albedo: [f32; 3],
        emission: f32,
    ) -> Vec<Self> {
        let mut out = Vec::with_capacity(indices.len() / 3);
        for t in indices.chunks_exact(3) {
            let (a, b, c) = (positions[t[0] as usize], positions[t[1] as usize], positions[t[2] as usize]);
            out.push(Self::new(a, b, c, albedo, emission));
        }
        out
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct WaveUniform {
    pub cam_pos: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    pub cam_fwd: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_color: [f32; 4],
    /// x = tan_half_fov_y, y = aspect, z = seed, w = tri_count
    pub misc: [f32; 4],
    /// x = width, y = height, z = max_bounces, w = tri_count mirror for loops
    pub dims: [f32; 4],
}

pub const WAVEFRONT_WGSL: &str = r#"
struct Tri {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    n: vec4<f32>,
    albedo: vec4<f32>,
    unused: vec4<f32>,
};
struct WaveUniform {
    cam_pos: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_fwd: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sky_color: vec4<f32>,
    misc: vec4<f32>,
    dims: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: WaveUniform;
@group(0) @binding(1) var<storage, read> tris: array<Tri>;
@group(0) @binding(2) var<storage, read_write> accum: array<vec4<f32>>;

fn pcg(state: ptr<function, u32>) -> f32 {
    *state = *state * 747796405u + 2891336453u;
    var w = ((*state >> ((*state >> 28u) + 4u)) ^ *state) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w) / 4294967296.0;
}

fn intersect_tri(ro: vec3<f32>, rd: vec3<f32>, tri: Tri) -> f32 {
    let e1 = tri.b.xyz - tri.a.xyz;
    let e2 = tri.c.xyz - tri.a.xyz;
    let pvec = cross(rd, e2);
    let det = dot(e1, pvec);
    if (abs(det) < 1e-9) { return -1.0; }
    let inv_det = 1.0 / det;
    let tvec = ro - tri.a.xyz;
    let uu = dot(tvec, pvec) * inv_det;
    if (uu < 0.0 || uu > 1.0) { return -1.0; }
    let qvec = cross(tvec, e1);
    let vv = dot(rd, qvec) * inv_det;
    if (vv < 0.0 || uu + vv > 1.0) { return -1.0; }
    let t = dot(e2, qvec) * inv_det;
    if (t < 1e-4) { return -1.0; }
    return t;
}

fn any_hit(ro: vec3<f32>, rd: vec3<f32>) -> bool {
    let count = u32(u.misc.w + 0.5);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        if (intersect_tri(ro, rd, tris[i]) > 0.0) { return true; }
    }
    return false;
}

fn cosine_dir(n: vec3<f32>, r1: f32, r2: f32) -> vec3<f32> {
    let phi = 6.2831853 * r2;
    let r = sqrt(max(r1, 0.0));
    let x = r * cos(phi);
    let y = r * sin(phi);
    let z = sqrt(max(1.0 - r1, 0.0));
    var tangent = cross(n, vec3<f32>(0.0, 1.0, 0.0));
    if (length(tangent) < 1e-4) { tangent = cross(n, vec3<f32>(1.0, 0.0, 0.0)); }
    tangent = normalize(tangent);
    let bitangent = cross(tangent, n);
    return normalize(tangent * x + bitangent * y + n * z);
}

fn sky_color(dir: vec3<f32>) -> vec3<f32> {
    let h = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    return u.sky_color.rgb * (0.35 + 0.65 * h);
}

@compute @workgroup_size(8, 8)
fn trace_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u32(u.dims.x + 0.5);
    let h = u32(u.dims.y + 0.5);
    if (gid.x >= w || gid.y >= h) { return; }
    let idx = gid.y * w + gid.x;
    var rng = u32(u.misc.z) ^ (idx * 2654435761u) ^ 0x9e3779b9u;
    let ndc_x = (2.0 * (f32(gid.x) + pcg(&rng)) / f32(w)) - 1.0;
    let ndc_y = 1.0 - (2.0 * (f32(gid.y) + pcg(&rng)) / f32(h));
    let tan_half = u.misc.x;
    let aspect = u.misc.y;
    var rd = normalize(u.cam_fwd.xyz + u.cam_right.xyz * (ndc_x * tan_half * aspect) + u.cam_up.xyz * (ndc_y * tan_half));
    var ro = u.cam_pos.xyz;
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    let max_bounces = i32(u.dims.z + 0.5);
    let tri_count = u32(u.misc.w + 0.5);
    for (var bounce = 0; bounce <= max_bounces; bounce = bounce + 1) {
        var best_t = 1e30;
        var best_i = -1i;
        for (var i: u32 = 0u; i < tri_count; i = i + 1u) {
            let t = intersect_tri(ro, rd, tris[i]);
            if (t > 0.0 && t < best_t) {
                best_t = t;
                best_i = i32(i);
            }
        }
        if (best_i < 0) {
            radiance = radiance + throughput * sky_color(rd);
            break;
        }
        let tri = tris[u32(best_i)];
        let n = normalize(tri.n.xyz);
        let hit_p = ro + rd * best_t;
        // Emission (albedo * luminance, flat-normal shading).
        radiance = radiance + throughput * tri.albedo.rgb * tri.n.w;
        // Next-event sun term with shadow ray.
        let ndl = dot(n, u.sun_dir.xyz);
        if (ndl > 0.0) {
            let shadow_o = hit_p + n * 1e-3;
            if (!any_hit(shadow_o, u.sun_dir.xyz)) {
                radiance = radiance + throughput * tri.albedo.rgb * u.sun_color.rgb * ndl;
            }
        }
        if (bounce == max_bounces) { break; }
        // Cosine-weighted diffuse scatter (weight = albedo; pdf = cos/pi).
        rd = cosine_dir(n, pcg(&rng), pcg(&rng));
        ro = hit_p + n * 1e-3;
        throughput = throughput * tri.albedo.rgb * 1.0;
        if (bounce >= 2) {
            let p = clamp(max(max(throughput.x, throughput.y), throughput.z), 0.05, 0.95);
            if (pcg(&rng) > p) { break; }
            throughput = throughput / p;
        }
    }
    accum[idx] = accum[idx] + vec4<f32>(radiance, 1.0);
}

struct ConvertUniform {
    dims: vec4<f32>, // x=width, y=height, z=spp, w=unused
};
@group(0) @binding(0) var<uniform> cu: ConvertUniform;
@group(0) @binding(1) var<storage, read> caccum: array<vec4<f32>>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba8unorm, write>;

fn agx_tonemap(col: vec3<f32>) -> vec3<f32> {
    let inset = mat3x3<f32>(
        vec3<f32>(0.84247906, 0.04232824, 0.04237565),
        vec3<f32>(0.07843360, 0.87846864, 0.07843360),
        vec3<f32>(0.07922375, 0.07916613, 0.87914297)
    );
    let outset = mat3x3<f32>(
        vec3<f32>(1.19687900, -0.05289685, -0.05297164),
        vec3<f32>(-0.09802088, 1.15190313, -0.09804345),
        vec3<f32>(-0.09902974, -0.09896118, 1.15107367)
    );
    let c = max(inset * max(col, vec3<f32>(0.0)), vec3<f32>(1e-5));
    let log_c = clamp((log2(c) + vec3<f32>(12.47393)) / 16.5, vec3<f32>(0.0), vec3<f32>(1.0));
    let x2 = log_c * log_c;
    let x4 = x2 * x2;
    let s = 15.5 * x4 * x2 - 40.14 * x4 * log_c + 31.96 * x4 - 6.868 * x2 * log_c + 0.4298 * x2 + 0.1191 * log_c - 0.00232;
    return clamp(outset * s, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb_vec3(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(cl * 12.92, 1.055 * pow(cl, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055), cl > vec3<f32>(0.0031308));
}

@compute @workgroup_size(8, 8)
fn convert_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = u32(cu.dims.x + 0.5);
    let h = u32(cu.dims.y + 0.5);
    if (gid.x >= w || gid.y >= h) { return; }
    let idx = gid.y * w + gid.x;
    var c = caccum[idx].rgb / max(cu.dims.z, 1.0);
    c = linear_to_srgb_vec3(agx_tonemap(c));
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(c, 1.0));
}
"#;

/// Wavefront render parameters (sun/sky/bounces).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavefrontRenderParams {
    /// Direction toward the sun (renderer world space, normalized on use).
    pub sun_dir: [f32; 3],
    pub sun_color: [f32; 3],
    pub sky_color: [f32; 3],
    pub max_bounces: u32,
}

impl Default for WavefrontRenderParams {
    fn default() -> Self {
        Self {
            sun_dir: [0.42, 0.74, 0.54],
            sun_color: [1.2, 1.15, 1.05],
            sky_color: [0.25, 0.32, 0.45],
            max_bounces: 4,
        }
    }
}

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// Renders `tris` with the GPU wavefront integrator (K-REN2 v1):
    /// `spp` samples per pixel accumulated across dispatches, canonical AgX
    /// + piecewise sRGB convert pass. Returns packed RGBA8.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_wavefront(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tris: &[WavefrontTriangle],
        camera: &crate::camera::Camera3D,
        width: u32,
        height: u32,
        spp: u32,
        seed: u32,
        params: &WavefrontRenderParams,
    ) -> Result<Vec<u8>, String> {
        for t in tris {
            t.validate()?;
        }
        if spp == 0 || spp > 4096 {
            return Err(format!("[CHECK] wavefront spp {spp} outside 1..=4096"));
        }
        let (fwd, right, up) = {
            let f = (camera.target - camera.eye).normalize_or_zero();
            let r0 = f.cross(camera.up).normalize_or_zero();
            let r = if r0.length_squared() > 1e-6 { r0 } else { glam::Vec3::X };
            let u = r.cross(f).normalize_or_zero();
            (f, r, u)
        };
        let sun_dir = glam::Vec3::from_array(params.sun_dir).normalize_or_zero();
        let tan_half = (camera.fov_deg * 0.5).to_radians().tan().max(1e-3);
        let aspect = width as f32 / height.max(1) as f32;

        let tri_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wavefront-tris"),
            contents: bytemuck::cast_slice(tris),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let npix = (width * height) as usize;
        let accum_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wavefront-accum"),
            contents: &vec![0u8; npix * 16],
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wavefront-uniform"),
            size: std::mem::size_of::<WaveUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let trace_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wavefront-trace-bg"),
            layout: &self.wavefront_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tri_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: accum_buf.as_entire_binding() },
            ],
        });

        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wavefront-out"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&Default::default());

        // One dispatch per sample (seed varies), accumulating in-place.
        for sample in 0..spp {
            let uniform = WaveUniform {
                cam_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 0.0],
                cam_right: [right.x, right.y, right.z, 0.0],
                cam_up: [up.x, up.y, up.z, 0.0],
                cam_fwd: [fwd.x, fwd.y, fwd.z, 0.0],
                sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
                sun_color: [params.sun_color[0], params.sun_color[1], params.sun_color[2], 0.0],
                sky_color: [params.sky_color[0], params.sky_color[1], params.sky_color[2], 0.0],
                misc: [tan_half, aspect, seed.wrapping_add(sample) as f32, tris.len() as f32],
                dims: [width as f32, height as f32, params.max_bounces as f32, tris.len() as f32],
            };
            queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniform));
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wavefront-trace-enc"),
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("wavefront-trace-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.wavefront_pipeline);
                pass.set_bind_group(0, &trace_bg, &[]);
                pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
            }
            queue.submit(std::iter::once(encoder.finish()));
        }

        // Convert accumulated HDR -> RGBA8 texture.
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct ConvertUniform {
            dims: [f32; 4],
        }
        let convert_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wavefront-convert-uniform"),
            contents: bytemuck::bytes_of(&ConvertUniform {
                dims: [width as f32, height as f32, spp as f32, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let convert_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wavefront-convert-bg"),
            layout: &self.wavefront_convert_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: convert_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: accum_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&out_view) },
            ],
        });
        {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wavefront-convert-enc"),
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("wavefront-convert-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.wavefront_convert_pipeline);
                pass.set_bind_group(0, &convert_bg, &[]);
                pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
            }
            queue.submit(std::iter::once(encoder.finish()));
        }

        // Read back the converted texture.
        let unpadded = width as usize * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        let padded = ((unpadded + align - 1) / align) * align;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wavefront-readback"),
            size: (padded * height as usize) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("wavefront-readback-enc"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        queue.submit(std::iter::once(encoder.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("wavefront readback channel error: {e}"))?
            .map_err(|e| format!("wavefront readback map failed: {e:?}"))?;
        let mapped = slice.get_mapped_range();
        let mut rgba = vec![0u8; unpadded * height as usize];
        for y in 0..height as usize {
            rgba[y * unpadded..(y + 1) * unpadded]
                .copy_from_slice(&mapped[y * padded..y * padded + unpadded]);
        }
        drop(mapped);
        staging.unmap();
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_ren2_wavefront_triangle_layout_and_validation() {
        assert_eq!(std::mem::size_of::<WavefrontTriangle>(), 96);
        let t = WavefrontTriangle::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.8, 0.8, 0.8], 0.0);
        assert!((t.normal[2] - 1.0).abs() < 1e-6, "normal={:?}", t.normal);
        assert!(t.validate().is_ok());
        let tris = WavefrontTriangle::from_positions(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            &[0, 1, 2, 0, 2, 3],
            [0.5, 0.5, 0.5],
            2.0,
        );
        assert_eq!(tris.len(), 2);
        assert_eq!(tris[0].normal[3], 2.0);
        let bad = WavefrontTriangle { a: [f32::NAN, 0.0, 0.0, 0.0], ..t };
        assert!(bad.validate().unwrap_err().contains("[CHECK]"));
    }
}
