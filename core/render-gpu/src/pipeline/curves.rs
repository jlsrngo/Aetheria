//! Hair-curve / polyline raster pipeline (kernel K-REN19 remainder):
//! camera-facing segment quads (cylindrical billboards per segment) drawn
//! over the resolved frame, sharing the splat pass structure. Point clouds
//! reuse the splat pipeline at tiny sigma (see `RigRenderer::upload_point_cloud`).

use bytemuck::{Pod, Zeroable};

/// One curve segment instance (GPU-packed, 64 bytes):
/// endpoints a/b (xyz + a-radius), endpoints2 (xyz + b-radius), colour RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct CurveSegmentData {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub color: [f32; 4],
    pub unused: [f32; 4],
}

impl CurveSegmentData {
    pub fn validate(&self) -> Result<(), String> {
        for (label, v) in [("a", self.a), ("b", self.b), ("color", self.color)] {
            if v.iter().any(|x| !x.is_finite()) {
                return Err(format!("[CHECK] curve segment {label} contains NaN/Inf"));
            }
        }
        if self.a[3] < 0.0 || self.b[3] < 0.0 {
            return Err("[CHECK] curve segment radii must be >= 0".into());
        }
        Ok(())
    }
}

/// Converts polylines (world-space points + per-point radii + RGBA colour)
/// into segment instances. Strands with < 2 points produce no segments.
pub fn polyline_segments(
    strands: &[Vec<[f32; 3]>],
    radii: &[Vec<f32>],
    color: [f32; 4],
) -> Vec<CurveSegmentData> {
    let mut out = Vec::new();
    for (si, strand) in strands.iter().enumerate() {
        if strand.len() < 2 {
            continue;
        }
        for (idx, w) in strand.windows(2).enumerate() {
            let ra = radii.get(si).and_then(|r| r.get(idx)).copied().unwrap_or(0.01);
            let rb = radii.get(si).and_then(|r| r.get(idx + 1)).copied().unwrap_or(0.01);
            out.push(CurveSegmentData {
                a: [w[0][0], w[0][1], w[0][2], ra.max(0.0)],
                b: [w[1][0], w[1][1], w[1][2], rb.max(0.0)],
                color,
                unused: [0.0; 4],
            });
        }
    }
    out
}

pub const CURVES_WGSL: &str = r#"
struct Seg {
    a: vec4<f32>,
    b: vec4<f32>,
    color: vec4<f32>,
    unused: vec4<f32>,
};
struct CurveUniform {
    view_proj: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: CurveUniform;
@group(0) @binding(1) var<storage, read> segs: array<Seg>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) t: f32,
    @location(1) side: f32,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var corners = array<vec4<f32>, 6>(
        vec4<f32>(0.0, -1.0, 0.0, 0.0), vec4<f32>(0.0, 1.0, 0.0, 0.0),
        vec4<f32>(1.0, 1.0, 1.0, 0.0), vec4<f32>(0.0, -1.0, 0.0, 0.0),
        vec4<f32>(1.0, 1.0, 1.0, 0.0), vec4<f32>(1.0, -1.0, 1.0, 0.0),
    );
    let c = corners[vid % 6u]; // x = along (0..1), y = side (-1..1), z = t
    let s = segs[iid];
    let axis = s.b.xyz - s.a.xyz;
    let axis_len = max(length(axis), 1e-6);
    let axis_dir = axis / axis_len;
    // Camera-facing side vector: perpendicular to both the segment axis and
    // the view direction (right x up = toward camera), so strands aligned
    // with screen-right still get screen-space width.
    let view_dir = cross(u.right.xyz, u.up.xyz);
    var side_dir = cross(axis_dir, view_dir);
    if (length(side_dir) < 1e-4) {
        side_dir = cross(axis_dir, u.up.xyz);
    }
    side_dir = normalize(side_dir + vec3<f32>(1e-6));
    let radius = mix(s.a.w, s.b.w, c.z);
    let world = mix(s.a.xyz, s.b.xyz, c.z) + side_dir * (c.y * radius);
    var out: VsOut;
    out.pos = u.view_proj * vec4<f32>(world, 1.0);
    out.t = c.z;
    out.side = c.y;
    out.color = s.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Soft round profile across the strand width.
    let profile = sqrt(max(1.0 - in.side * in.side, 0.0));
    return vec4<f32>(in.color.rgb, in.color.a * profile);
}
"#;

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// Uploads (or replaces) a curve-segment set under `key` (K-REN19).
    pub(crate) fn upload_curves(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        segments: &[CurveSegmentData],
    ) -> Result<(), String> {
        for s in segments {
            s.validate()?;
        }
        if segments.is_empty() {
            self.curve_sets.remove(&key);
            return Ok(());
        }
        use wgpu::util::DeviceExt;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-curves"),
            contents: bytemuck::cast_slice(segments),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        self.curve_sets.insert(key, (buffer, segments.len() as u32));
        Ok(())
    }

    pub(crate) fn remove_curves(&mut self, key: u64) {
        self.curve_sets.remove(&key);
    }

    pub(crate) fn curve_count(&self, key: u64) -> u32 {
        self.curve_sets.get(&key).map(|(_, n)| *n).unwrap_or(0)
    }

    /// Draws all curve sets (sorted by key) over the resolved final frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_curves(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        targets: &crate::pipeline::gbuffer_pass::GbufferTargets,
        view_proj: glam::Mat4,
        right: glam::Vec3,
        up: glam::Vec3,
    ) {
        if self.curve_sets.is_empty() {
            return;
        }
        let uniform = crate::pipeline::gsplat::SplatUniform {
            view_proj: view_proj.to_cols_array_2d(),
            right: [right.x, right.y, right.z, 0.0],
            up: [up.x, up.y, up.z, 0.0],
        };
        queue.write_buffer(&self.curve_uniform_buf, 0, bytemuck::bytes_of(&uniform));
        let mut keys: Vec<u64> = self.curve_sets.keys().copied().collect();
        keys.sort_unstable();
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nprv3-curves-pass"),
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
        rpass.set_pipeline(&self.curve_pipeline);
        for key in keys {
            let (buffer, count) = &self.curve_sets[&key];
            if *count == 0 {
                continue;
            }
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-curve-bg"),
                layout: &self.curve_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.curve_uniform_buf.as_entire_binding(),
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
    fn kmot_ren19_polyline_segments_and_validation() {
        let strands = vec![
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            vec![[5.0, 5.0, 5.0]],
        ];
        let radii = vec![vec![0.02, 0.03, 0.04], vec![0.01]];
        let segs = polyline_segments(&strands, &radii, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(segs.len(), 2, "second strand has no segments");
        assert_eq!(segs[0].a, [0.0, 0.0, 0.0, 0.02]);
        assert_eq!(segs[0].b[3], 0.03);
        assert_eq!(segs[1].b[3], 0.04);
        assert!(segs.iter().all(|s| s.validate().is_ok()));
        let bad = CurveSegmentData { a: [f32::NAN, 0.0, 0.0, 0.01], ..segs[0] };
        assert!(bad.validate().unwrap_err().contains("[CHECK]"));
        assert_eq!(std::mem::size_of::<CurveSegmentData>(), 64);
    }
}
