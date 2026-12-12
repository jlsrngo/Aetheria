//! 3D Gaussian splat raster pipeline (kernel K-REN19, `eevee_geom_gsplat`):
//! instanced spherical billboards with Gaussian falloff, alpha-blended over
//! the resolved frame. Splats are stored per-key in GPU storage buffers and
//! drawn after the medoid resolve in the NprV3 path (painter's order by key;
//! depth testing against the G-buffer depth is a follow-up — v1 splats are
//! a soft overlay pass).
//!
//! v1 simplifications (documented): spherical billboards (per-splat rotation
//! and anisotropic covariance are carried in the data but not yet applied),
//! quad extent = 2σ truncated at the Gaussian tail.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};
use wgpu::util::DeviceExt;

/// One Gaussian splat (64 bytes, GPU-packed).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Pod, Zeroable)]
#[repr(C)]
pub struct SplatData {
    /// World centre (xyz), w unused.
    pub position: [f32; 4],
    /// Anisotropic scales (xyz, meters) + opacity (w).
    pub scale_opacity: [f32; 4],
    /// Linear RGBA colour.
    pub color: [f32; 4],
    /// Orientation quaternion (xyzw); carried for future anisotropic eval.
    pub rotation: [f32; 4],
}

impl SplatData {
    pub fn new(position: [f32; 3], scale: [f32; 3], color: [f32; 4]) -> Self {
        Self {
            position: [position[0], position[1], position[2], 0.0],
            scale_opacity: [scale[0], scale[1], scale[2], color[3]],
            color: [color[0], color[1], color[2], 1.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let all = [
            self.position,
            self.scale_opacity,
            self.color,
            self.rotation,
        ]
        .concat();
        if all.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] splat contains NaN/Inf".into());
        }
        if self.scale_opacity[3] < 0.0 {
            return Err("[CHECK] splat opacity must be >= 0".into());
        }
        Ok(())
    }
}

/// Per-draw uniform for the splat pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SplatUniform {
    pub view_proj: [[f32; 4]; 4],
    /// Camera right vector in world space (xyz), w unused.
    pub right: [f32; 4],
    /// Camera up vector in world space (xyz), w unused.
    pub up: [f32; 4],
}

pub const GSPLAT_WGSL: &str = r#"
struct Splat {
    position: vec4<f32>,
    scale_opacity: vec4<f32>,
    color: vec4<f32>,
    rotation: vec4<f32>,
};
struct SplatUniform {
    view_proj: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: SplatUniform;
@group(0) @binding(1) var<storage, read> splats: array<Splat>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) falloff_scale: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vid % 6u];
    let s = splats[iid];
    // Spherical billboard: quad half-extent = 2 * sigma (sigma from scale length).
    let sigma = max(length(s.scale_opacity.xyz), 1e-4);
    let world = s.position.xyz
        + (u.right.xyz * corner.x + u.up.xyz * corner.y) * (2.0 * sigma);
    var out: VsOut;
    out.pos = u.view_proj * vec4<f32>(world, 1.0);
    out.uv = corner;
    out.color = s.color;
    out.falloff_scale = s.scale_opacity.w;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d2 = dot(in.uv, in.uv);
    let falloff = exp(-2.25 * d2);
    let a = in.color.a * in.falloff_scale * falloff;
    return vec4<f32>(in.color.rgb, a);
}
"#;

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// Uploads (or replaces) a splat set under `key` (K-REN19).
    pub(crate) fn upload_splats(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        splats: &[SplatData],
    ) -> Result<(), String> {
        for s in splats {
            s.validate()?;
        }
        if splats.is_empty() {
            self.splat_sets.remove(&key);
            return Ok(());
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-splats"),
            contents: bytemuck::cast_slice(splats),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        self.splat_sets.insert(key, (buffer, splats.len() as u32));
        Ok(())
    }

    pub(crate) fn remove_splats(&mut self, key: u64) {
        self.splat_sets.remove(&key);
    }

    pub(crate) fn splat_count(&self, key: u64) -> u32 {
        self.splat_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    /// Draws all splat sets (sorted by key) over the resolved final frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_splats(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        targets: &crate::pipeline::gbuffer_pass::GbufferTargets,
        view_proj: glam::Mat4,
        right: glam::Vec3,
        up: glam::Vec3,
    ) {
        if self.splat_sets.is_empty() {
            return;
        }
        let uniform = SplatUniform {
            view_proj: view_proj.to_cols_array_2d(),
            right: [right.x, right.y, right.z, 0.0],
            up: [up.x, up.y, up.z, 0.0],
        };
        queue.write_buffer(&self.splat_uniform_buf, 0, bytemuck::bytes_of(&uniform));
        let mut keys: Vec<u64> = self.splat_sets.keys().copied().collect();
        keys.sort_unstable();
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nprv3-gsplat-pass"),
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
        rpass.set_pipeline(&self.splat_pipeline);
        for key in keys {
            let (buffer, count) = &self.splat_sets[&key];
            if *count == 0 {
                continue;
            }
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-splat-bg"),
                layout: &self.splat_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.splat_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: buffer.as_entire_binding(),
                    },
                ],
            });
            rpass.set_bind_group(0, &bg, &[]);
            rpass.draw(0..6, 0..*count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_ren19_splat_data_layout_and_validation() {
        assert_eq!(std::mem::size_of::<SplatData>(), 64);
        let s = SplatData::new([1.0, 2.0, 3.0], [0.1, 0.2, 0.3], [1.0, 0.0, 0.0, 0.75]);
        assert!(s.validate().is_ok());
        assert_eq!(s.scale_opacity[3], 0.75);
        assert_eq!(s.rotation, [0.0, 0.0, 0.0, 1.0]);
        let bad = SplatData {
            position: [f32::NAN, 0.0, 0.0, 0.0],
            ..s
        };
        assert!(bad.validate().unwrap_err().contains("[CHECK]"));
        let neg = SplatData {
            scale_opacity: [0.1, 0.1, 0.1, -1.0],
            ..s
        };
        assert!(neg.validate().is_err());
    }
}
