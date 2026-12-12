//! GPU compute evaluator for compositor image ops (kernel K-CMP1.3).
//!
//! Headless `wgpu` storage-buffer dispatch mirroring the CPU Float32
//! semantics of `scene-core`'s linear compositor kernels: box blur with
//! edge clamp (direct window in one dispatch, mathematically equal to the
//! CPU separable two-pass up to float summation order), 3x3 dilate/erode
//! (one dispatch per iteration, host-side ping-pong so each iteration
//! reads the previous iteration's snapshot exactly like the CPU loop),
//! lift/gamma/gain color balance, brightness/contrast, two-input mix,
//! and mask multiply. Pure leaf: consumes plain RGBA f32 buffers and
//! knows nothing about DAGs, AOVs, or scene types.
//!
//! v1 simplifications (documented): a fresh headless device and pipeline
//! per call (the live 60 FPS viewport presentation with
//! Disabled/Camera/Always modes is wired in K-CMP1.4), and no silent CPU
//! fallback — when no adapter exists the call errors with `[CHECK]` so
//! callers can surface or skip explicitly.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// WGSL for the six image ops. Params layout (96 bytes):
/// three vec4 color params first, then dimensions/mode, then scalars.
pub const COMPOSITOR_PASS_WGSL: &str = r#"
struct Params {
    lift: vec4<f32>,
    gamma: vec4<f32>,
    gain: vec4<f32>,
    width: u32,
    height: u32,
    mode: u32,
    radius: u32,
    iterations: u32,
    erode: u32,
    factor: f32,
    brightness: f32,
    contrast: f32,
    _pad: f32,
}
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> src_a: array<f32>;
@group(0) @binding(2) var<storage, read> src_b: array<f32>;
@group(0) @binding(3) var<storage, read_write> dst: array<f32>;

fn load_a(x: i32, y: i32) -> vec4<f32> {
    let cx = clamp(x, 0, i32(p.width) - 1);
    let cy = clamp(y, 0, i32(p.height) - 1);
    let i = u32(cy * i32(p.width) + cx) * 4u;
    return vec4<f32>(src_a[i], src_a[i + 1u], src_a[i + 2u], src_a[i + 3u]);
}

fn load_b(x: i32, y: i32) -> vec3<f32> {
    let cx = clamp(x, 0, i32(p.width) - 1);
    let cy = clamp(y, 0, i32(p.height) - 1);
    let i = u32(cy * i32(p.width) + cx) * 4u;
    return vec3<f32>(src_b[i], src_b[i + 1u], src_b[i + 2u]);
}

fn pow_g(base: f32, e: f32) -> f32 {
    // Match the CPU f32::powf corner: pow(x, 0) == 1 even for x == 0.
    if (e == 0.0) {
        return 1.0;
    }
    return pow(max(base, 0.0), e);
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    let x = i32(gid.x);
    let y = i32(gid.y);
    var out = load_a(x, y);
    if (p.mode == 0u) {
        // Direct box blur window, edge-clamped per axis.
        let r = i32(p.radius);
        if (r > 0) {
            var acc = vec4<f32>(0.0);
            var cnt = 0.0;
            for (var dy = -r; dy <= r; dy = dy + 1) {
                for (var dx = -r; dx <= r; dx = dx + 1) {
                    acc += load_a(x + dx, y + dy);
                    cnt += 1.0;
                }
            }
            out = acc / cnt;
        }
    } else if (p.mode == 1u) {
        // One 3x3 dilate/erode pass; the host dispatches per iteration.
        var best = out;
        for (var dy = -1; dy <= 1; dy = dy + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let v = load_a(x + dx, y + dy);
                if (p.erode == 1u) {
                    best = min(best, v);
                } else {
                    best = max(best, v);
                }
            }
        }
        out = best;
    } else if (p.mode == 2u) {
        // Lift/gamma/gain on RGB (alpha preserved), as the CPU kernel.
        let lifted = max(out.rgb + p.lift.xyz, vec3<f32>(0.0));
        out = vec4<f32>(
            p.gain.x * pow_g(lifted.x, p.gamma.x),
            p.gain.y * pow_g(lifted.y, p.gamma.y),
            p.gain.z * pow_g(lifted.z, p.gamma.z),
            out.a,
        );
    } else if (p.mode == 3u) {
        out = vec4<f32>(
            (out.r - 0.5) * p.contrast + 0.5 + p.brightness,
            (out.g - 0.5) * p.contrast + 0.5 + p.brightness,
            (out.b - 0.5) * p.contrast + 0.5 + p.brightness,
            out.a,
        );
    } else if (p.mode == 4u) {
        let b = vec4<f32>(load_b(x, y), src_b[u32(i32(gid.y) * i32(p.width) + i32(gid.x)) * 4u + 3u]);
        out = out * (1.0 - p.factor) + b * p.factor;
    } else if (p.mode == 5u) {
        let m = load_b(x, y);
        out = vec4<f32>(out.rgb * m.x, out.a);
    }
    let o = (gid.y * p.width + gid.x) * 4u;
    dst[o] = out.r;
    dst[o + 1u] = out.g;
    dst[o + 2u] = out.b;
    dst[o + 3u] = out.a;
}
"#;

/// Uniform params mirroring `COMPOSITOR_PASS_WGSL` (96 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct CompositorParams {
    lift: [f32; 4],
    gamma: [f32; 4],
    gain: [f32; 4],
    width: u32,
    height: u32,
    mode: u32,
    radius: u32,
    iterations: u32,
    erode: u32,
    factor: f32,
    brightness: f32,
    contrast: f32,
    _pad: [f32; 3],
}

/// One GPU-evaluatable image op; semantics mirror the CPU kernels named
/// in the variant docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GpuImageOp {
    /// Box blur, edge-clamped (CPU-summation-order equivalent).
    Blur { radius: u32 },
    /// 3x3 max (`erode=false`) / min filter, `iterations` passes.
    DilateErode { iterations: u32, erode: bool },
    /// Per-channel `gain * pow(max(c + lift, 0), gamma)` on RGB.
    ColorBalance {
        lift: [f32; 3],
        gamma: [f32; 3],
        gain: [f32; 3],
    },
    /// `(c - 0.5) * contrast + 0.5 + brightness` on RGB.
    BrightContrast { brightness: f32, contrast: f32 },
    /// `a * (1 - f) + b * f` on all channels; `f` clamped to 0..=1 here
    /// (matching the CPU mix kernel).
    Mix { factor: f32 },
    /// RGB multiplied by the second input's red channel; alpha preserved.
    MaskMultiply,
}

impl GpuImageOp {
    fn mode(&self) -> u32 {
        match self {
            Self::Blur { .. } => 0,
            Self::DilateErode { .. } => 1,
            Self::ColorBalance { .. } => 2,
            Self::BrightContrast { .. } => 3,
            Self::Mix { .. } => 4,
            Self::MaskMultiply => 5,
        }
    }

    fn needs_second_input(&self) -> bool {
        matches!(self, Self::Mix { .. } | Self::MaskMultiply)
    }
}

fn create_headless_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY | wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            ..Default::default()
        });
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
        {
            Some(a) => a,
            None => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                })
                .await
                .ok_or_else(|| {
                    "[CHECK] no compatible wgpu adapter found (hardware or software)".to_string()
                })?,
        };
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("aetheria-compositor-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|e| format!("[CHECK] failed to create wgpu device on {}: {}", info.name, e))?;
        Ok((device, queue))
    })
}

/// Evaluates one image op on the GPU over RGBA f32 buffers
/// (`width * height * 4`). `src_b` is required (and length-checked) for
/// `Mix`/`MaskMultiply` and ignored otherwise.
pub fn evaluate_image_op_gpu(
    op: GpuImageOp,
    width: u32,
    height: u32,
    src_a: &[f32],
    src_b: Option<&[f32]>,
) -> Result<Vec<f32>, String> {
    if width == 0 || height == 0 {
        return Err(format!(
            "[CHECK] compositor GPU op dimensions must be non-zero ({}x{})",
            width, height
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("[CHECK] compositor GPU op dimensions overflow")?;
    if src_a.len() != expected {
        return Err(format!(
            "[CHECK] compositor GPU op src_a length {} != {width}x{height}x4",
            src_a.len()
        ));
    }
    if src_a.iter().any(|v| !v.is_finite()) {
        return Err("[CHECK] compositor GPU op src_a contains NaN/Inf".into());
    }
    if op.needs_second_input() {
        let b = src_b.ok_or("[CHECK] compositor GPU op requires a second input (src_b)")?;
        if b.len() != expected {
            return Err(format!(
                "[CHECK] compositor GPU op src_b length {} != {width}x{height}x4",
                b.len()
            ));
        }
        if b.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] compositor GPU op src_b contains NaN/Inf".into());
        }
    }

    assert_eq!(
        std::mem::size_of::<CompositorParams>(),
        96,
        "CompositorParams layout must match COMPOSITOR_PASS_WGSL"
    );
    let (device, queue) = create_headless_device()?;
    let bytes = (expected * std::mem::size_of::<f32>()) as u64;

    let make_storage = |label: &str, usage: wgpu::BufferUsages| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage,
            mapped_at_creation: false,
        })
    };
    let buf_a = make_storage(
        "compositor-src-a",
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
    );
    let buf_b = make_storage(
        "compositor-src-b",
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
    );
    let buf_out = make_storage(
        "compositor-dst",
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    queue.write_buffer(&buf_a, 0, bytemuck::cast_slice(src_a));
    if let Some(b) = src_b {
        queue.write_buffer(&buf_b, 0, bytemuck::cast_slice(b));
    }

    let mut params = CompositorParams {
        lift: [0.0; 4],
        gamma: [1.0; 4],
        gain: [1.0; 4],
        width,
        height,
        mode: op.mode(),
        radius: 0,
        iterations: 0,
        erode: 0,
        factor: 0.0,
        brightness: 0.0,
        contrast: 1.0,
        _pad: [0.0; 3],
    };
    match op {
        GpuImageOp::Blur { radius } => params.radius = radius,
        GpuImageOp::DilateErode { iterations, erode } => {
            params.iterations = iterations;
            params.erode = u32::from(erode);
        }
        GpuImageOp::ColorBalance { lift, gamma, gain } => {
            params.lift = [lift[0], lift[1], lift[2], 0.0];
            params.gamma = [gamma[0], gamma[1], gamma[2], 1.0];
            params.gain = [gain[0], gain[1], gain[2], 1.0];
        }
        GpuImageOp::BrightContrast {
            brightness,
            contrast,
        } => {
            params.brightness = brightness;
            params.contrast = contrast;
        }
        GpuImageOp::Mix { factor } => params.factor = factor.clamp(0.0, 1.0),
        GpuImageOp::MaskMultiply => {}
    }
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("compositor-params"),
        contents: bytemuck::bytes_of(&params),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("compositor-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("compositor-pass-shader"),
        source: wgpu::ShaderSource::Wgsl(COMPOSITOR_PASS_WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("compositor-pass"),
        layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("compositor-layout"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        })),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });

    let groups_x = width.div_ceil(16);
    let groups_y = height.div_ceil(16);
    let make_bind_group = |src: &wgpu::Buffer, dst: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: src.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buf_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: dst.as_entire_binding(),
                },
            ],
        })
    };
    let dispatch = |src: &wgpu::Buffer, dst: &wgpu::Buffer| {
        let bind_group = make_bind_group(src, dst);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("compositor-enc"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("compositor-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(groups_x, groups_y, 1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    };

    // Dilate/erode ping-pongs per iteration (previous-iteration snapshot
    // semantics); every other op is a single dispatch a -> out.
    let mut in_a = true;
    let dispatches = match op {
        GpuImageOp::DilateErode { iterations, .. } => iterations,
        _ => 1,
    };
    for _ in 0..dispatches {
        if in_a {
            dispatch(&buf_a, &buf_out);
        } else {
            dispatch(&buf_out, &buf_a);
        }
        in_a = !in_a;
    }
    let result_buf = if in_a { &buf_a } else { &buf_out };

    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("compositor-readback"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("compositor-readback-enc"),
    });
    encoder.copy_buffer_to_buffer(result_buf, 0, &staging, 0, bytes);
    queue.submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| format!("[CHECK] compositor GPU readback channel error: {e}"))?
        .map_err(|e| format!("[CHECK] compositor GPU readback map failed: {e:?}"))?;
    let mapped = slice.get_mapped_range();
    let out: Vec<f32> = bytemuck::cast_slice(&mapped).to_vec();
    drop(mapped);
    staging.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one op, skipping (with a printed reason) when no adapter
    /// exists; any other error fails the test.
    fn run_or_skip(
        op: GpuImageOp,
        width: u32,
        height: u32,
        a: &[f32],
        b: Option<&[f32]>,
    ) -> Option<Vec<f32>> {
        match evaluate_image_op_gpu(op, width, height, a, b) {
            Ok(out) => Some(out),
            Err(e) if e.contains("no compatible wgpu adapter") => {
                eprintln!("SKIP compositor GPU oracle: {e}");
                None
            }
            Err(e) => panic!("GPU op failed: {e}"),
        }
    }

    fn gray(values: &[f32]) -> Vec<f32> {
        let mut data = Vec::with_capacity(values.len() * 4);
        for &v in values {
            data.extend_from_slice(&[v, v, v, 1.0]);
        }
        data
    }

    #[test]
    fn gpu_blur_matches_analytic_impulse() {
        // 5x1 impulse, radius 1: [0, 1/3, 1/3, 1/3, 0] (matches CPU kernel).
        let a = gray(&[0.0, 0.0, 1.0, 0.0, 0.0]);
        let Some(out) = run_or_skip(GpuImageOp::Blur { radius: 1 }, 5, 1, &a, None) else {
            return;
        };
        for (x, want) in [(0usize, 0.0f32), (1, 1.0 / 3.0), (2, 1.0 / 3.0), (3, 1.0 / 3.0), (4, 0.0)] {
            assert!(
                (out[x * 4] - want).abs() < 1e-5,
                "blur x={x} {} != {want}",
                out[x * 4]
            );
        }
    }

    #[test]
    fn gpu_dilate_iterations_match_snapshot_semantics() {
        // [1,0,0,0,1]: iter1 -> [1,1,0,1,1]; iter2 -> all ones.
        let a = gray(&[1.0, 0.0, 0.0, 0.0, 1.0]);
        let Some(out) = run_or_skip(
            GpuImageOp::DilateErode {
                iterations: 2,
                erode: false,
            },
            5,
            1,
            &a,
            None,
        ) else {
            return;
        };
        for x in 0..5 {
            assert!((out[x * 4] - 1.0).abs() < 1e-6, "dilate x={x}: {}", out[x * 4]);
        }
        // Erode once on [1,1,0,1,1] -> [1,0,0,0,1] (edge-clamped min).
        let b = gray(&[1.0, 1.0, 0.0, 1.0, 1.0]);
        let Some(out) = run_or_skip(
            GpuImageOp::DilateErode {
                iterations: 1,
                erode: true,
            },
            5,
            1,
            &b,
            None,
        ) else {
            return;
        };
        let want = [1.0, 0.0, 0.0, 0.0, 1.0];
        for x in 0..5 {
            assert!(
                (out[x * 4] - want[x]).abs() < 1e-6,
                "erode x={x} {} != {}",
                out[x * 4],
                want[x]
            );
        }
    }

    #[test]
    fn gpu_pointwise_ops_match_analytic() {
        // BrightContrast: (0.25-0.5)*2+0.5+0.1 = 0.1 (alpha untouched).
        let a = gray(&[0.25]);
        let Some(out) = run_or_skip(
            GpuImageOp::BrightContrast {
                brightness: 0.1,
                contrast: 2.0,
            },
            1,
            1,
            &a,
            None,
        ) else {
            return;
        };
        assert!((out[0] - 0.1).abs() < 1e-6, "brightcontrast: {}", out[0]);
        assert!((out[3] - 1.0).abs() < 1e-6, "alpha preserved: {}", out[3]);

        // ColorBalance: gain 1 * pow(max(0.4+0.1,0), 2) = 0.25.
        let a = gray(&[0.4]);
        let Some(out) = run_or_skip(
            GpuImageOp::ColorBalance {
                lift: [0.1; 3],
                gamma: [2.0; 3],
                gain: [1.0; 3],
            },
            1,
            1,
            &a,
            None,
        ) else {
            return;
        };
        assert!((out[0] - 0.25).abs() < 1e-5, "colorbalance: {}", out[0]);

        // Mix: 0.2*0.75 + 0.8*0.25 = 0.35.
        let a = gray(&[0.2]);
        let b = gray(&[0.8]);
        let Some(out) = run_or_skip(GpuImageOp::Mix { factor: 0.25 }, 1, 1, &a, Some(&b)) else {
            return;
        };
        assert!((out[0] - 0.35).abs() < 1e-6, "mix: {}", out[0]);

        // MaskMultiply: RGB *= other.r (0.5), alpha preserved.
        let a = gray(&[0.8]);
        let b = gray(&[0.5]);
        let Some(out) = run_or_skip(GpuImageOp::MaskMultiply, 1, 1, &a, Some(&b)) else {
            return;
        };
        assert!((out[0] - 0.4).abs() < 1e-6, "maskmultiply: {}", out[0]);
        assert!((out[3] - 1.0).abs() < 1e-6, "alpha preserved: {}", out[3]);
    }
}
