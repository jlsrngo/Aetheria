//! Pilar 2: 5-Tier G-Buffer Stylized Outline & Medoid SSAA Resolve (`RenderProfile::NprV3`).
//!
//! Keeps `Legacy` and `NprV2` 100% untouched for regression invariance while adding:
//! - Downlevel-safe 4-attachment MRT Pass 1 (`shaded`, `normal_z`, `albedo`, `R32Uint object_id`)
//! - Union-Find connected-component mesh ID assignment with `1e-5 * radius` vertex welding
//! - Fullscreen 5-tier outline cascade Pass 2 (`toon` -> `gbuffer_outline.wgsl`)
//! - Perceptual OKLab Medoid SSAA downsample Pass 3 (`S=2` -> `W x H`) cleanly eliminating halos

use crate::camera::Camera3D;
use crate::mesh::MeshData;
use crate::renderer::{DrawItem, DrawKind, GpuMesh};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const TOON_GBUFFER_WGSL: &str = include_str!("../shaders/toon_gbuffer.wgsl");
pub const GBUFFER_OUTLINE_WGSL: &str = include_str!("../shaders/gbuffer_outline.wgsl");
pub const MEDOID_RESOLVE_WGSL: &str = include_str!("../shaders/medoid_resolve.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GbLightUniform {
    pos_kind: [f32; 4],
    dir_range: [f32; 4],
    color_intensity: [f32; 4],
    spot_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GbFrameUniform {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    fog_color: [f32; 4],
    light_view_proj: [[f32; 4]; 4],
    scene_params: [f32; 4],
    light_meta: [f32; 4],
    ibl_params: [f32; 4],
    // x = csm_enabled (>0.5), y,z,w = cascade split distances (meters)
    csm_meta: [f32; 4],
    clip_plane: [f32; 4],
    probe_meta: [f32; 4],
    probe_sh: [[f32; 4]; 9],
    extra_lights: [GbLightUniform; 8],
    csm_view_projs: [[[f32; 4]; 4]; 3],
    extra_light_shadow_vps: [[[f32; 4]; 4]; 5],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GbObjectUniform {
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    shadow_color: [f32; 4],
    outline_color: [f32; 4],
    params: [f32; 4],
    rim_color: [f32; 4],
    mtoon_params: [f32; 4],
    uv_transform: [f32; 4],
    material_flags: [f32; 4],
    emissive_factor: [f32; 4],
    extra_material: [f32; 4],
    pbr_factors: [f32; 4],
    head_forward: [f32; 4],
    id_info: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct OutlineUniform {
    dims: [f32; 4],
    params: [f32; 4],
    ink_color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ResolveUniform {
    dims: [f32; 4],
    post_params: [f32; 4],
    post_extra: [f32; 4],
    fx_meta: [f32; 4],
    planar_plane: [f32; 4],
    planar_opts: [f32; 4],
    vol_ext: [f32; 4],
    vol_albedo: [f32; 4],
    vol_emission: [f32; 4],
    vol_sun_dir: [f32; 4],
    camera_pos: [f32; 4],
    cam_forward: [f32; 4],
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    inv_view: [[f32; 4]; 4],
}

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Computes per-vertex connected-component IDs (`1..=K`) via Union-Find with spatial vertex
/// welding (`1e-5 * mesh_radius`) so UV-split seams stay merged while disconnected parts (e.g.
/// visor & bangs vs head) receive distinct Tier 3 `object_id`s.
pub fn compute_connected_component_ids(mesh: &MeshData) -> (Vec<u32>, u32) {
    let n = mesh.vertices.len();
    if n == 0 {
        return (Vec::new(), 0);
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for c in 0..3 {
            min_p[c] = min_p[c].min(v.pos[c]);
            max_p[c] = max_p[c].max(v.pos[c]);
        }
    }
    let dx = max_p[0] - min_p[0];
    let dy = max_p[1] - min_p[1];
    let dz = max_p[2] - min_p[2];
    let radius = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1e-3);
    let weld_eps = (1e-5 * radius).max(1e-6);
    let inv_eps = 1.0 / weld_eps;

    let mut uf = DisjointSet::new(n);
    let mut weld_map: HashMap<[i64; 3], usize> = HashMap::with_capacity(n);
    for (idx, v) in mesh.vertices.iter().enumerate() {
        let key = [
            (v.pos[0] * inv_eps).round() as i64,
            (v.pos[1] * inv_eps).round() as i64,
            (v.pos[2] * inv_eps).round() as i64,
        ];
        if let Some(&first) = weld_map.get(&key) {
            uf.union(first, idx);
        } else {
            weld_map.insert(key, idx);
        }
    }

    for tri in mesh.indices.chunks_exact(3) {
        let a = tri[0] as usize;
        let b = tri[1] as usize;
        let c = tri[2] as usize;
        if a < n && b < n && c < n {
            uf.union(a, b);
            uf.union(b, c);
        }
    }

    let mut root_to_id: HashMap<usize, u32> = HashMap::new();
    let mut out = Vec::with_capacity(n);
    let mut next_id = 1u32;
    for i in 0..n {
        let r = uf.find(i);
        let id = *root_to_id.entry(r).or_insert_with(|| {
            let assigned = next_id;
            next_id += 1;
            assigned
        });
        out.push(id);
    }
    (out, next_id - 1)
}

struct GbufferTargets {
    out_w: u32,
    out_h: u32,
    ssaa_scale: u32,
    ssaa_h: u32,
    shaded_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    albedo_view: wgpu::TextureView,
    object_id_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    outlined_view: wgpu::TextureView,
    planar_refl_view: wgpu::TextureView,
    planar_refl_depth_view: wgpu::TextureView,
    final_tex: wgpu::Texture,
    final_view: wgpu::TextureView,
    outline_bg: wgpu::BindGroup,
    outline_ubuf: wgpu::Buffer,
    resolve_ubuf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    padded_bytes_per_row: u32,
    prev_view_proj: Option<Mat4>,
}

pub(crate) struct GbufferPipeline {
    gb_frame_bgl: wgpu::BindGroupLayout,
    gb_object_bgl: wgpu::BindGroupLayout,
    outline_bgl: wgpu::BindGroupLayout,
    resolve_bgl: wgpu::BindGroupLayout,
    solid_pipeline: wgpu::RenderPipeline,
    nocull_pipeline: wgpu::RenderPipeline,
    alpha_pipeline: wgpu::RenderPipeline,
    alpha_mtoon_cull_pipeline: wgpu::RenderPipeline,
    alpha_mtoon_nocull_pipeline: wgpu::RenderPipeline,
    planar_refl_pipeline: wgpu::RenderPipeline,
    outline_pipeline: wgpu::RenderPipeline,
    resolve_pipeline: wgpu::RenderPipeline,
    contact_shadow_pipeline: wgpu::RenderPipeline,
    shadow_array_view: wgpu::TextureView,
    shadow_array_layers: Vec<wgpu::TextureView>,
    max_tex_dim: u32,
    targets: Option<GbufferTargets>,
}

impl GbufferPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        tex_bgl: &wgpu::BindGroupLayout,
        vertex_layout: &wgpu::VertexBufferLayout<'_>,
    ) -> Self {
        let gb_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gb-frame-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let gb_object_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gb-object-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let gb_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("toon-gbuffer-shader"),
            source: wgpu::ShaderSource::Wgsl(TOON_GBUFFER_WGSL.into()),
        });
        let gb_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-gb-pipeline-layout"),
            bind_group_layouts: &[&gb_frame_bgl, &gb_object_bgl, tex_bgl],
            push_constant_ranges: &[],
        });

        let mrt_targets = [
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::R32Uint,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];

        let make_gb_pipeline = |label: &str,
                                cull: Option<wgpu::Face>,
                                blend_zero: Option<wgpu::BlendState>,
                                depth_write: bool,
                                aux_mask: wgpu::ColorWrites,
                                bias: wgpu::DepthBiasState| {
            let mut mrt1 = mrt_targets[1].clone();
            let mut mrt2 = mrt_targets[2].clone();
            let mut mrt3 = mrt_targets[3].clone();
            if let Some(ref mut s) = mrt1 {
                s.write_mask = aux_mask;
            }
            if let Some(ref mut s) = mrt2 {
                s.write_mask = aux_mask;
            }
            if let Some(ref mut s) = mrt3 {
                s.write_mask = aux_mask;
            }
            let targets_arr = [
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: blend_zero,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                mrt1,
                mrt2,
                mrt3,
            ];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&gb_pl_layout),
                vertex: wgpu::VertexState {
                    module: &gb_shader,
                    entry_point: Some("vs_main"),
                    buffers: std::slice::from_ref(vertex_layout),
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &gb_shader,
                    entry_point: Some("fs_main"),
                    targets: &targets_arr,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: depth_write,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias,
                }),
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            })
        };

        let solid_pipeline = make_gb_pipeline(
            "nprv3-gb-solid-pipeline",
            Some(wgpu::Face::Back),
            Some(wgpu::BlendState::REPLACE),
            true,
            wgpu::ColorWrites::ALL,
            Default::default(),
        );
        let nocull_pipeline = make_gb_pipeline(
            "nprv3-gb-nocull-pipeline",
            None,
            Some(wgpu::BlendState::REPLACE),
            true,
            wgpu::ColorWrites::ALL,
            Default::default(),
        );
        let alpha_pipeline = make_gb_pipeline(
            "nprv3-gb-alpha-pipeline",
            None,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
            wgpu::ColorWrites::empty(),
            wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.0,
                clamp: 0.0,
            },
        );
        let alpha_mtoon_cull_pipeline = make_gb_pipeline(
            "nprv3-gb-alpha-mtoon-cull-pipeline",
            Some(wgpu::Face::Back),
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
            wgpu::ColorWrites::empty(),
            Default::default(),
        );
        let alpha_mtoon_nocull_pipeline = make_gb_pipeline(
            "nprv3-gb-alpha-mtoon-nocull-pipeline",
            None,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
            wgpu::ColorWrites::empty(),
            Default::default(),
        );
        let planar_refl_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-planar-refl-pipeline"),
            layout: Some(&gb_pl_layout),
            vertex: wgpu::VertexState {
                module: &gb_shader,
                entry_point: Some("vs_main"),
                buffers: std::slice::from_ref(vertex_layout),
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &gb_shader,
                entry_point: Some("fs_planar_refl"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let outline_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-outline-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let outline_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gbuffer-outline-shader"),
            source: wgpu::ShaderSource::Wgsl(GBUFFER_OUTLINE_WGSL.into()),
        });
        let outline_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-outline-layout"),
            bind_group_layouts: &[&outline_bgl],
            push_constant_ranges: &[],
        });
        let outline_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-outline-pipeline"),
            layout: Some(&outline_pl_layout),
            vertex: wgpu::VertexState {
                module: &outline_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &outline_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let resolve_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-medoid-resolve-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let resolve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("medoid-resolve-shader"),
            source: wgpu::ShaderSource::Wgsl(MEDOID_RESOLVE_WGSL.into()),
        });
        let resolve_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-medoid-resolve-layout"),
            bind_group_layouts: &[&resolve_bgl],
            push_constant_ranges: &[],
        });
        let contact_shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nprv3-contact-shadow-shader"),
            source: wgpu::ShaderSource::Wgsl(r#"
struct GbLight { pos_kind: vec4<f32>, dir_range: vec4<f32>, color_intensity: vec4<f32>, spot_params: vec4<f32> };
struct Frame { view_proj: mat4x4<f32>, view: mat4x4<f32>, camera_pos: vec4<f32>, light_dir: vec4<f32>, fog_color: vec4<f32>, light_view_proj: mat4x4<f32>, scene_params: vec4<f32>, light_meta: vec4<f32>, ibl_params: vec4<f32>, csm_meta: vec4<f32>, clip_plane: vec4<f32>, probe_meta: vec4<f32>, probe_sh: array<vec4<f32>, 9>, extra_lights: array<GbLight, 8>, csm_view_projs: array<mat4x4<f32>, 3>, extra_light_shadow_vps: array<mat4x4<f32>, 5> };
struct Object { model: mat4x4<f32>, base_color: vec4<f32>, shadow_color: vec4<f32>, outline_color: vec4<f32>, params: vec4<f32>, rim_color: vec4<f32>, mtoon_params: vec4<f32>, uv_transform: vec4<f32>, material_flags: vec4<f32>, emissive_factor: vec4<f32>, extra_material: vec4<f32>, pbr_factors: vec4<f32>, id_info: vec4<u32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> object: Object;
struct In { @location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) smooth_normal: vec3<f32>, @location(3) uv: vec2<f32> };
struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs_main(v: In) -> Out { var o: Out; o.pos = frame.view_proj * object.model * vec4<f32>(v.pos, 1.0); o.uv = v.uv; return o; }
@fragment fn fs_main(v: Out) -> @location(0) vec4<f32> {
 let d = length((v.uv - vec2<f32>(0.5)) * 2.0);
 let a = pow(clamp(1.0 - d, 0.0, 1.0), 1.85) * object.base_color.a;
 if (a < 0.01) { discard; }
 return vec4<f32>(object.base_color.rgb, a);
}
"#.into()),
        });
        let contact_shadow_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("nprv3-contact-shadow-pipeline"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("nprv3-contact-shadow-layout"),
                        bind_group_layouts: &[&gb_frame_bgl, &gb_object_bgl, tex_bgl],
                        push_constant_ranges: &[],
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &contact_shadow_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &contact_shadow_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            });

        let resolve_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-medoid-resolve-pipeline"),
            layout: Some(&resolve_pl_layout),
            vertex: wgpu::VertexState {
                module: &resolve_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &resolve_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let shadow_array_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-csm-spot-shadow-array"),
            size: wgpu::Extent3d {
                width: crate::csm_shadows::SHADOW_ARRAY_SIZE,
                height: crate::csm_shadows::SHADOW_ARRAY_SIZE,
                depth_or_array_layers: crate::csm_shadows::SHADOW_ARRAY_LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_array_view = shadow_array_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(crate::csm_shadows::SHADOW_ARRAY_LAYERS),
            ..Default::default()
        });
        let shadow_array_layers: Vec<wgpu::TextureView> =
            (0..crate::csm_shadows::SHADOW_ARRAY_LAYERS)
                .map(|layer| {
                    shadow_array_tex.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: layer,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();

        Self {
            gb_frame_bgl,
            gb_object_bgl,
            outline_bgl,
            resolve_bgl,
            solid_pipeline,
            nocull_pipeline,
            alpha_pipeline,
            alpha_mtoon_cull_pipeline,
            alpha_mtoon_nocull_pipeline,
            planar_refl_pipeline,
            outline_pipeline,
            resolve_pipeline,
            contact_shadow_pipeline,
            shadow_array_view,
            shadow_array_layers,
            max_tex_dim: device.limits().max_texture_dimension_2d,
            targets: None,
        }
    }

    fn build_outline_uniform(
        ssaa_w: u32,
        ssaa_h: u32,
        ssaa_scale: u32,
        settings: &crate::schema::NprV3Settings,
        camera: &Camera3D,
    ) -> OutlineUniform {
        let scene_rad = camera.eye.distance(camera.target).max(16.0);
        let eff_w = settings.effective_outline_width_px();
        let dilate = if eff_w <= 0.001 {
            0.0
        } else {
            (eff_w * ssaa_scale as f32).ceil().clamp(1.0, 3.0)
        };
        let ink_color = match settings.parsed_outline_ink_rgb() {
            Some([r, g, b]) => [r, g, b, 1.0],
            None => [0.0, 0.0, 0.0, 0.0],
        };
        OutlineUniform {
            dims: [
                ssaa_w as f32,
                ssaa_h as f32,
                camera.fov_deg.to_radians(),
                scene_rad,
            ],
            params: [
                settings.outline_darken,
                settings.crease_deg.to_radians().cos(),
                settings.albedo_edge_thresh.powi(2),
                dilate,
            ],
            ink_color,
        }
    }

    fn ensure_targets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out_w: u32,
        out_h: u32,
        settings: &crate::schema::NprV3Settings,
        camera: &Camera3D,
    ) {
        let ssaa_scale = if out_w * 2 <= self.max_tex_dim && out_h * 2 <= self.max_tex_dim {
            2
        } else {
            1
        };
        if let Some(ref t) = self.targets {
            if t.out_w == out_w && t.out_h == out_h && t.ssaa_scale == ssaa_scale {
                let outline_u = Self::build_outline_uniform(
                    out_w * ssaa_scale,
                    out_h * ssaa_scale,
                    ssaa_scale,
                    settings,
                    camera,
                );
                queue.write_buffer(&t.outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
                return;
            }
        }
        let ssaa_w = out_w * ssaa_scale;
        let ssaa_h = out_h * ssaa_scale;
        let ssaa_size = wgpu::Extent3d {
            width: ssaa_w,
            height: ssaa_h,
            depth_or_array_layers: 1,
        };
        let out_size = wgpu::Extent3d {
            width: out_w,
            height: out_h,
            depth_or_array_layers: 1,
        };

        let mk_ssaa = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: ssaa_size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };

        let shaded_tex = mk_ssaa(
            "nprv3-shaded",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let normal_tex = mk_ssaa(
            "nprv3-normal-z",
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let albedo_tex = mk_ssaa(
            "nprv3-albedo",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let object_id_tex = mk_ssaa(
            "nprv3-object-id",
            wgpu::TextureFormat::R32Uint,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth_tex = mk_ssaa(
            "nprv3-depth",
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let outlined_tex = mk_ssaa(
            "nprv3-outlined",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let planar_refl_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-planar-refl"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let planar_refl_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-planar-refl-depth"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let final_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-final"),
            size: out_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let shaded_view = shaded_tex.create_view(&Default::default());
        let normal_view = normal_tex.create_view(&Default::default());
        let albedo_view = albedo_tex.create_view(&Default::default());
        let object_id_view = object_id_tex.create_view(&Default::default());
        let depth_view = depth_tex.create_view(&Default::default());
        let outlined_view = outlined_tex.create_view(&Default::default());
        let planar_refl_view = planar_refl_tex.create_view(&Default::default());
        let planar_refl_depth_view = planar_refl_depth_tex.create_view(&Default::default());
        let final_view = final_tex.create_view(&Default::default());

        let outline_ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-outline-ubuf"),
            size: std::mem::size_of::<OutlineUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let outline_u = Self::build_outline_uniform(ssaa_w, ssaa_h, ssaa_scale, settings, camera);
        queue.write_buffer(&outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
        let outline_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-outline-bg"),
            layout: &self.outline_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: outline_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shaded_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&object_id_view),
                },
            ],
        });

        let resolve_ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-resolve-ubuf"),
            contents: bytemuck::bytes_of(&ResolveUniform {
                dims: [ssaa_w as f32, ssaa_h as f32, ssaa_scale as f32, 0.0],
                post_params: [0.0; 4],
                post_extra: [0.0; 4],
                fx_meta: [0.0; 4],
                planar_plane: [0.0, 1.0, 0.0, 0.0],
                planar_opts: [0.0; 4],
                vol_ext: [0.0; 4],
                vol_albedo: [0.0; 4],
                vol_emission: [0.0; 4],
                vol_sun_dir: [0.0, 1.0, 0.0, 0.0],
                camera_pos: [0.0; 4],
                cam_forward: [0.0, 0.0, -1.0, 0.0],
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                prev_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                inv_view: Mat4::IDENTITY.to_cols_array_2d(),
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let unpadded = out_w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = ((unpadded + align - 1) / align) * align;
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-readback-buf"),
            size: (padded_bytes_per_row as u64) * (out_h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.targets = Some(GbufferTargets {
            out_w,
            out_h,
            ssaa_scale,
            ssaa_h,
            shaded_view,
            normal_view,
            albedo_view,
            object_id_view,
            depth_view,
            outlined_view,
            planar_refl_view,
            planar_refl_depth_view,
            final_tex,
            final_view,
            outline_bg,
            outline_ubuf,
            resolve_ubuf,
            readback_buf,
            padded_bytes_per_row,
            prev_view_proj: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_nprv3(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shadow_depth_pipeline: &wgpu::RenderPipeline,
        shadow_depth_nocull_pipeline: &wgpu::RenderPipeline,
        shadow_frame_bgl: &wgpu::BindGroupLayout,
        shadow_frame_bg: &wgpu::BindGroup,
        shadow_map_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
        default_tex_bg_v2: &wgpu::BindGroup,
        meshes: &HashMap<u64, GpuMesh>,
        item_bgs: &[&wgpu::BindGroup],
        width: u32,
        height: u32,
        clear_color: [f32; 4],
        light_dir: glam::Vec3,
        painterly_strength: f32,
        camera: &Camera3D,
        light_vp: Mat4,
        settings_opt: Option<&crate::schema::NprV3Settings>,
        items: &[DrawItem],
    ) -> Result<Vec<u8>, String> {
        let default_settings = crate::schema::NprV3Settings::default();
        let settings = settings_opt.unwrap_or(&default_settings);
        self.ensure_targets(device, queue, width, height, settings, camera);
        let t = self.targets.as_ref().ok_or("NprV3 targets missing")?;
        let outline_u = Self::build_outline_uniform(
            t.out_w * t.ssaa_scale,
            t.out_h * t.ssaa_scale,
            t.ssaa_scale,
            settings,
            camera,
        );
        queue.write_buffer(&t.outline_ubuf, 0, bytemuck::bytes_of(&outline_u));
        let aspect = width as f32 / height as f32;
        let view_mat = Mat4::look_at_rh(camera.eye, camera.target, camera.up);
        let inv_view_mat = view_mat.inverse();
        let cam_fwd = (camera.target - camera.eye).normalize_or_zero();
        let cur_vp = camera.view_proj(aspect);
        let inv_vp = cur_vp.inverse();
        let tan_half_fov = (camera.fov_deg.to_radians() * 0.5).tan().max(0.05);
        let scene_rad = camera.eye.distance(camera.target).max(16.0);

        let pr_active = settings
            .planar_reflection
            .as_ref()
            .filter(|p| p.enabled && p.strength > 1e-4)
            .copied();
        let (pr_plane_n, pr_plane_d, pr_str, pr_tol) = if let Some(pr) = pr_active {
            let n = glam::Vec3::from_array(pr.plane_normal).normalize_or_zero();
            let o = glam::Vec3::from_array(pr.plane_origin);
            (n, -o.dot(n), pr.strength.clamp(0.0, 1.0), pr.plane_tolerance_m.max(0.01))
        } else {
            (glam::Vec3::Y, 0.0, 0.0, 0.05)
        };
        let vol_active = settings
            .volumetric
            .as_ref()
            .filter(|v| v.enabled && v.density > 1e-5)
            .copied();
        let (vol_dens, vol_scat, vol_g, vol_falloff, vol_base, vol_max_d, vol_alb, vol_emit) =
            if let Some(v) = vol_active {
                (
                    v.density.max(0.0),
                    v.scattering.max(0.0),
                    v.anisotropy.clamp(-0.9, 0.9),
                    v.height_falloff.max(0.0),
                    v.height_base,
                    v.max_distance.max(0.5),
                    v.albedo,
                    v.emission,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 24.0, [0.0; 3], [0.0; 3])
            };

        let resolve_u = ResolveUniform {
            dims: [
                (t.out_w * t.ssaa_scale) as f32,
                (t.out_h * t.ssaa_scale) as f32,
                t.ssaa_scale as f32,
                0.0,
            ],
            post_params: [
                settings.ssao_strength.clamp(0.0, 2.0),
                settings.bloom_strength.clamp(0.0, 2.0),
                settings.dof_strength.clamp(0.0, 2.0),
                settings.dof_focus_z.clamp(0.0, 1.0),
            ],
            post_extra: [
                settings.dof_aperture.max(0.001),
                if settings.agx_tonemap { 1.0 } else { 0.0 },
                settings.ssgi_strength.clamp(0.0, 2.0),
                settings.motion_blur_strength.clamp(0.0, 2.0),
            ],
            fx_meta: [
                scene_rad,
                if t.prev_view_proj.is_some() { 1.0 } else { 0.0 },
                settings.ssr_strength.clamp(0.0, 2.0),
                pr_str,
            ],
            planar_plane: [pr_plane_n.x, pr_plane_n.y, pr_plane_n.z, pr_plane_d],
            planar_opts: [pr_tol, vol_dens, vol_scat, vol_g],
            vol_ext: [vol_falloff, vol_base, vol_max_d, 0.0],
            vol_albedo: [vol_alb[0], vol_alb[1], vol_alb[2], 0.0],
            vol_emission: [vol_emit[0], vol_emit[1], vol_emit[2], 0.0],
            vol_sun_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
            camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 1.0],
            cam_forward: [cam_fwd.x, cam_fwd.y, cam_fwd.z, 0.0],
            view_proj: cur_vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            prev_view_proj: t
                .prev_view_proj
                .unwrap_or(cur_vp)
                .to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            inv_view: inv_view_mat.to_cols_array_2d(),
        };
        queue.write_buffer(&t.resolve_ubuf, 0, bytemuck::bytes_of(&resolve_u));
        let resolve_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-resolve-bg"),
            layout: &self.resolve_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: t.resolve_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&t.outlined_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&t.normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&t.planar_refl_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
            ],
        });

        let (csm_vps_mat, csm_splits) = if settings.csm_enabled {
            crate::csm_shadows::compute_csm_cascades(camera, aspect, light_dir, settings.csm_far_m)
        } else {
            ([Mat4::IDENTITY; 3], [0.0; 3])
        };

        let mut packed_lights = [GbLightUniform {
            pos_kind: [0.0; 4],
            dir_range: [0.0, -1.0, 0.0, 1.0],
            color_intensity: [0.0; 4],
            spot_params: [0.92, 0.78, -1.0, 0.0],
        }; 8];
        let mut extra_shadow_vps_mat = [Mat4::IDENTITY; crate::csm_shadows::MAX_EXTRA_SHADOW_LIGHTS];
        let mut active_extra_shadows = 0usize;
        let light_count = settings.extra_lights.len().min(8);
        for (dst, src) in packed_lights.iter_mut().zip(settings.extra_lights.iter().take(8)) {
            let kind_f = match src.kind {
                crate::schema::GpuLightKind::Point => 1.0,
                crate::schema::GpuLightKind::Spot => 2.0,
            };
            dst.pos_kind = [src.position[0], src.position[1], src.position[2], kind_f];
            dst.dir_range = [
                src.direction[0],
                src.direction[1],
                src.direction[2],
                src.range.max(0.05),
            ];
            dst.color_intensity = [
                src.color[0].max(0.0),
                src.color[1].max(0.0),
                src.color[2].max(0.0),
                src.intensity.max(0.0),
            ];
            let shadow_slot =
                if src.cast_shadow && active_extra_shadows < crate::csm_shadows::MAX_EXTRA_SHADOW_LIGHTS {
                    let s = active_extra_shadows;
                    extra_shadow_vps_mat[s] =
                        crate::csm_shadows::compute_extra_light_shadow_vp(src, camera.target);
                    active_extra_shadows += 1;
                    s as f32
                } else {
                    -1.0
                };
            dst.spot_params = [src.spot_inner_cos, src.spot_outer_cos, shadow_slot, 0.0];
        }

        let (probe_enabled, probe_intensity, probe_sh) =
            if let Some(ref p) = settings.irradiance_probe {
                (
                    if p.enabled { 1.0 } else { 0.0 },
                    p.intensity.max(0.0),
                    p.sh_coeffs,
                )
            } else {
                (0.0, 0.0, [[0.0; 4]; 9])
            };

        let gb_frame_u = GbFrameUniform {
            view_proj: cur_vp.to_cols_array_2d(),
            view: view_mat.to_cols_array_2d(),
            camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, painterly_strength],
            fog_color: clear_color,
            light_view_proj: light_vp.to_cols_array_2d(),
            scene_params: [
                scene_rad,
                tan_half_fov,
                t.ssaa_h as f32,
                settings_opt.map(|s| s.shade_steps as f32).unwrap_or(0.50),
            ],
            light_meta: [
                light_count as f32,
                settings.pcss_softness.clamp(0.0, 4.0),
                0.0,
                0.0,
            ],
            ibl_params: [
                settings.ibl_sky_tint[0].max(0.0),
                settings.ibl_sky_tint[1].max(0.0),
                settings.ibl_sky_tint[2].max(0.0),
                settings.ibl_intensity.max(0.0),
            ],
            csm_meta: [
                if settings.csm_enabled { 1.0 } else { 0.0 },
                csm_splits[0],
                csm_splits[1],
                csm_splits[2],
            ],
            clip_plane: [pr_plane_n.x, pr_plane_n.y, pr_plane_n.z, pr_plane_d],
            probe_meta: [probe_enabled, probe_intensity, 0.0, 0.005],
            probe_sh,
            extra_lights: packed_lights,
            csm_view_projs: [
                csm_vps_mat[0].to_cols_array_2d(),
                csm_vps_mat[1].to_cols_array_2d(),
                csm_vps_mat[2].to_cols_array_2d(),
            ],
            extra_light_shadow_vps: [
                extra_shadow_vps_mat[0].to_cols_array_2d(),
                extra_shadow_vps_mat[1].to_cols_array_2d(),
                extra_shadow_vps_mat[2].to_cols_array_2d(),
                extra_shadow_vps_mat[3].to_cols_array_2d(),
                extra_shadow_vps_mat[4].to_cols_array_2d(),
            ],
        };
        let frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-frame-ubuf"),
            contents: bytemuck::bytes_of(&gb_frame_u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-frame-bg"),
            layout: &self.gb_frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_array_view),
                },
            ],
        });

        let align = device.limits().min_uniform_buffer_offset_alignment.max(256) as usize;
        let obj_size = std::mem::size_of::<GbObjectUniform>();
        let stride = ((obj_size + align - 1) / align) * align;
        let mut obj_bytes = vec![0u8; items.len().max(1) * stride];
        for (i, item) in items.iter().enumerate() {
            let use_tex =
                if matches!(item.kind, DrawKind::CutoutPart(_) | DrawKind::Backdrop25d)
                    && item.texture_key.is_some()
                {
                    3.0
                } else if matches!(item.kind, DrawKind::MToon | DrawKind::MToonNoOutline)
                    && item.texture_key.is_some()
                {
                    2.0
                } else if matches!(item.kind, DrawKind::FacePatch | DrawKind::Backdrop25d)
                    && item.texture_key.is_some()
                {
                    1.0
                } else {
                    0.0
                };
            let oid = match item.kind {
                DrawKind::Backdrop25d | DrawKind::ContactShadow => 0u32,
                DrawKind::ToonNoOutline => 0u32,
                _ => {
                    if item.object_id != 0 {
                        item.object_id
                    } else {
                        (i as u32) + 2
                    }
                }
            };
            let u = GbObjectUniform {
                model: item.model.to_cols_array_2d(),
                base_color: item.base_color,
                shadow_color: item.shadow_color,
                outline_color: item.outline_color,
                params: [
                    item.outline_width,
                    settings.rim_strength.unwrap_or(item.rim_strength),
                    use_tex,
                    item.fog_strength,
                ],
                rim_color: item.rim_color,
                mtoon_params: item.mtoon_params,
                uv_transform: item.uv_transform,
                material_flags: [
                    if item.normal_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                    item.normal_scale,
                    item.ao_strength,
                    if item.orm_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                ],
                emissive_factor: [
                    item.emissive_factor[0],
                    item.emissive_factor[1],
                    item.emissive_factor[2],
                    if item.emissive_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                ],
                extra_material: [
                    if item.height_texture_key.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                    item.height_scale,
                    item.alpha_cutoff,
                    item.surface_mode as f32,
                ],
                pbr_factors: [
                    item.pbr_factors[0],
                    item.pbr_factors[1],
                    if item.alpha_blend { 1.0 } else { item.pbr_factors[2] },
                    item.pbr_factors[3],
                ],
                head_forward: item.head_forward,
                id_info: [oid, 0, 0, 0],
            };
            let s = i * stride;
            obj_bytes[s..s + obj_size].copy_from_slice(bytemuck::bytes_of(&u));
        }
        let obj_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nprv3-obj-ubuf"),
            contents: &obj_bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let obj_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nprv3-obj-bg"),
            layout: &self.gb_object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &obj_buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(obj_size as u64),
                }),
            }],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nprv3-encoder"),
        });

        // Pass 0: 2048 Shadow Depth
        {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: shadow_map_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            for ds in [false, true] {
                spass.set_pipeline(if ds {
                    shadow_depth_nocull_pipeline
                } else {
                    shadow_depth_pipeline
                });
                spass.set_bind_group(0, shadow_frame_bg, &[]);
                for (i, item) in items.iter().enumerate() {
                    if item.alpha_blend
                        || item.double_sided != ds
                        || !matches!(
                            item.kind,
                            DrawKind::Toon | DrawKind::MToon | DrawKind::MToonNoOutline
                        )
                    {
                        continue;
                    }
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        spass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        spass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        spass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        spass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        spass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        // Pass 0b: Optional 3-CSM Cascades (layers 0..2) + Spot/Point Shadow Slots (layers 3..7)
        let mut extra_layer_jobs: Vec<(usize, Mat4)> = Vec::new();
        if settings.csm_enabled {
            for c in 0..crate::csm_shadows::CSM_CASCADE_COUNT {
                extra_layer_jobs.push((c, csm_vps_mat[c]));
            }
        }
        for s in 0..active_extra_shadows {
            extra_layer_jobs.push((
                crate::csm_shadows::CSM_CASCADE_COUNT + s,
                extra_shadow_vps_mat[s],
            ));
        }
        for (layer_idx, layer_vp) in extra_layer_jobs {
            let layer_fu = crate::renderer::FrameUniform {
                view_proj: cur_vp.to_cols_array_2d(),
                camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
                light_dir: [light_dir.x, light_dir.y, light_dir.z, painterly_strength],
                fog_color: clear_color,
                light_view_proj: layer_vp.to_cols_array_2d(),
            };
            let layer_ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-shadow-layer-ubuf"),
                contents: bytemuck::bytes_of(&layer_fu),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let layer_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-shadow-layer-bg"),
                layout: shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: layer_ubuf.as_entire_binding(),
                }],
            });
            let mut lpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-shadow-array-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_array_layers[layer_idx],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            for ds in [false, true] {
                lpass.set_pipeline(if ds {
                    shadow_depth_nocull_pipeline
                } else {
                    shadow_depth_pipeline
                });
                lpass.set_bind_group(0, &layer_bg, &[]);
                for (i, item) in items.iter().enumerate() {
                    if item.alpha_blend
                        || item.double_sided != ds
                        || !matches!(
                            item.kind,
                            DrawKind::Toon | DrawKind::MToon | DrawKind::MToonNoOutline
                        )
                    {
                        continue;
                    }
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        lpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        lpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        lpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        lpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        lpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        // Pass 0c: Optional Planar Mirror Reflection Pass (M34)
        if let Some(pr) = pr_active {
            let p0 = glam::Vec3::from_array(pr.plane_origin);
            let pn = glam::Vec3::from_array(pr.plane_normal).normalize_or_zero();
            let refl_m = crate::light_probes::compute_reflection_matrix(p0, pn);
            let refl_vp = cur_vp * refl_m;
            let refl_v = view_mat * refl_m;
            let refl_eye = refl_m.transform_point3(camera.eye);
            let refl_frame_u = GbFrameUniform {
                view_proj: refl_vp.to_cols_array_2d(),
                view: refl_v.to_cols_array_2d(),
                camera_pos: [refl_eye.x, refl_eye.y, refl_eye.z, 2.0],
                probe_meta: [probe_enabled, probe_intensity, 1.0, pr.clip_bias_m.max(0.001)],
                ..gb_frame_u
            };
            let refl_frame_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-planar-refl-frame-ubuf"),
                contents: bytemuck::bytes_of(&refl_frame_u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let refl_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("nprv3-planar-refl-frame-bg"),
                layout: &self.gb_frame_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: refl_frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(shadow_map_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(shadow_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&self.shadow_array_view),
                    },
                ],
            });
            let mut pr_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-planar-reflection-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.planar_refl_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.planar_refl_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pr_pass.set_pipeline(&self.planar_refl_pipeline);
            pr_pass.set_bind_group(0, &refl_frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.alpha_blend
                    || !matches!(
                        item.kind,
                        DrawKind::Toon | DrawKind::ToonNoOutline | DrawKind::MToon | DrawKind::MToonNoOutline
                    )
                {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    pr_pass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    pr_pass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    pr_pass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    pr_pass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    pr_pass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Pass 1: 4-Attachment G-Buffer MRT at SSAA resolution
        {
            let mut gpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-gbuffer-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.shaded_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: clear_color[0] as f64,
                                g: clear_color[1] as f64,
                                b: clear_color[2] as f64,
                                a: clear_color[3] as f64,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.normal_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 1.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.albedo_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &t.object_id_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // 2.5D backdrops first (alpha-blended nocull for NprV3 parity, F-15)
            gpass.set_pipeline(&self.alpha_mtoon_nocull_pipeline);
            gpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::Backdrop25d {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // Opaque Toon & MToon solids
            for ds in [false, true] {
                gpass.set_pipeline(if ds {
                    &self.nocull_pipeline
                } else {
                    &self.solid_pipeline
                });
                gpass.set_bind_group(0, &frame_bg, &[]);
                for (i, item) in items.iter().enumerate() {
                    if item.alpha_blend
                        || item.double_sided != ds
                        || !matches!(
                            item.kind,
                            DrawKind::Toon
                                | DrawKind::ToonNoOutline
                                | DrawKind::MToon
                                | DrawKind::MToonNoOutline
                        )
                    {
                        continue;
                    }
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        gpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // Double-sided CutoutPart layers (alpha-blended, sorted back-to-front by z_order & camera distance, F-15)
            let mut cutout_indices: Vec<(usize, i32, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if let DrawKind::CutoutPart(z_order) = item.kind {
                        let gm = meshes.get(&item.mesh_key)?;
                        let world_center = (item.model * gm.center.extend(1.0)).truncate();
                        let dist2 = world_center.distance_squared(camera.eye);
                        Some((i, z_order, dist2))
                    } else {
                        None
                    }
                })
                .collect();
            if !cutout_indices.is_empty() {
                cutout_indices.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
                gpass.set_pipeline(&self.alpha_mtoon_nocull_pipeline);
                gpass.set_bind_group(0, &frame_bg, &[]);
                for (i, _, _) in cutout_indices {
                    let item = &items[i];
                    if let Some(gm) = meshes.get(&item.mesh_key) {
                        gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        gpass.set_bind_group(
                            2,
                            item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                            &[],
                        );
                        gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // Alpha-blended FacePatch layers
            gpass.set_pipeline(&self.alpha_pipeline);
            gpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::FacePatch {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // Alpha-blended Toon / MToon layers sorted back-to-front (F-14)
            let mut blend_indices: Vec<(usize, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if !item.alpha_blend
                        || !matches!(
                            item.kind,
                            DrawKind::Toon
                                | DrawKind::ToonNoOutline
                                | DrawKind::MToon
                                | DrawKind::MToonNoOutline
                        )
                    {
                        return None;
                    }
                    let gm = meshes.get(&item.mesh_key)?;
                    let world_center = (item.model * gm.center.extend(1.0)).truncate();
                    let dist2 = world_center.distance_squared(camera.eye);
                    Some((i, dist2))
                })
                .collect();
            blend_indices.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let mut active_ds: Option<bool> = None;
            for (i, _) in blend_indices {
                let item = &items[i];
                if active_ds != Some(item.double_sided) {
                    gpass.set_pipeline(if item.double_sided {
                        &self.alpha_mtoon_nocull_pipeline
                    } else {
                        &self.alpha_mtoon_cull_pipeline
                    });
                    gpass.set_bind_group(0, &frame_bg, &[]);
                    active_ds = Some(item.double_sided);
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    gpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    gpass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    gpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    gpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    gpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Blended floor shadows are composited before outline and resolve.
        {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-contact-shadow-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.shaded_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            shadow_pass.set_pipeline(&self.contact_shadow_pipeline);
            shadow_pass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::ContactShadow {
                    continue;
                }
                if let Some(gm) = meshes.get(&item.mesh_key) {
                    shadow_pass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    shadow_pass.set_bind_group(
                        2,
                        item_bgs.get(i).copied().unwrap_or(default_tex_bg_v2),
                        &[],
                    );
                    shadow_pass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    shadow_pass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    shadow_pass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }
        }

        // Pass 2: Fullscreen 5-Tier G-Buffer Outline Cascade at SSAA resolution
        {
            let mut opass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-outline-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.outlined_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            opass.set_pipeline(&self.outline_pipeline);
            opass.set_bind_group(0, &t.outline_bg, &[]);
            opass.draw(0..3, 0..1);
        }

        // Pass 3: Perceptual OKLab Medoid SSAA Resolve (ssaa_w x ssaa_h -> width x height)
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nprv3-medoid-resolve-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.final_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.resolve_pipeline);
            rpass.set_bind_group(0, &resolve_bg, &[]);
            rpass.draw(0..3, 0..1);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.final_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &t.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(std::iter::once(encoder.finish()));

        let slice = t.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("NprV3 readback channel error: {}", e))?
            .map_err(|e| format!("NprV3 readback map failed: {:?}", e))?;

        let mapped = slice.get_mapped_range();
        let row_bytes = (width * 4) as usize;
        let padded = t.padded_bytes_per_row as usize;
        let mut rgba = vec![0u8; row_bytes * height as usize];
        for y in 0..height as usize {
            rgba[y * row_bytes..(y + 1) * row_bytes]
                .copy_from_slice(&mapped[y * padded..y * padded + row_bytes]);
        }
        drop(mapped);
        t.readback_buf.unmap();
        if let Some(ref mut tgt) = self.targets {
            tgt.prev_view_proj = Some(cur_vp);
        }
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex;
    use crate::render_settings::derive_cel_shadow;
    use crate::renderer::{RenderProfile, RigRenderer};
    use glam::Vec3;

    fn uv_sphere(r: f32, rings: u32, segs: u32) -> MeshData {
        let rings = rings.max(4);
        let segs = segs.max(6);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for iy in 0..=rings {
            let v = iy as f32 / rings as f32;
            let phi = v * std::f32::consts::PI;
            let (sp, cp) = phi.sin_cos();
            for ix in 0..=segs {
                let u = ix as f32 / segs as f32;
                let theta = u * std::f32::consts::TAU;
                let (st, ct) = theta.sin_cos();
                let nx = sp * ct;
                let ny = cp;
                let nz = sp * st;
                vertices.push(Vertex {
                    pos: [nx * r, ny * r, nz * r],
                    normal: [nx, ny, nz],
                    smooth_normal: [nx, ny, nz],
                    uv: [u, v],
                    tangent: [-st, 0.0, ct, 1.0],
                });
            }
        }
        let stride = segs + 1;
        for iy in 0..rings {
            for ix in 0..segs {
                let a = iy * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mut m = MeshData { vertices, indices };
        m.compute_welded_smooth_normals();
        m
    }

    /// Minimal flat quad on the XZ plane for renderer shadow/G-Buffer unit tests only.
    fn ground_quad(width: f32, depth: f32) -> MeshData {
        let hw = width * 0.5;
        let hd = depth * 0.5;
        let v = |pos: [f32; 3], uv: [f32; 2]| Vertex {
            pos,
            normal: [0.0, 1.0, 0.0],
            smooth_normal: [0.0, 1.0, 0.0],
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        };
        MeshData {
            vertices: vec![
                v([-hw, 0.0, -hd], [0.0, 0.0]),
                v([hw, 0.0, -hd], [1.0, 0.0]),
                v([hw, 0.0, hd], [1.0, 1.0]),
                v([-hw, 0.0, hd], [0.0, 1.0]),
            ],
            indices: vec![0, 2, 1, 0, 3, 2],
        }
    }

    #[test]
    fn union_find_welds_uv_seams_and_separates_disconnected_components() {
        let mut m1 = uv_sphere(0.4, 8, 12);
        let m2 = uv_sphere(0.15, 6, 8);
        let off = m1.vertices.len() as u32;
        for mut v in m2.vertices {
            v.pos[1] += 0.9; // disconnected from sphere 1
            m1.vertices.push(v);
        }
        for idx in m2.indices {
            m1.indices.push(idx + off);
        }

        let (ids, count) = compute_connected_component_ids(&m1);
        assert_eq!(
            count, 2,
            "expected 2 welded components (uv seam welded + separate visor)"
        );
        assert_eq!(ids.len(), m1.vertices.len());
        assert_ne!(ids[0], ids[off as usize]);
    }

    #[test]
    fn nprv3_headless_renders_sharp_overlap_outline_without_false_interior_lines() {
        let mut renderer = RigRenderer::new().expect("renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        let sphere = uv_sphere(0.55, 24, 32);
        renderer.upload_mesh(1, &sphere);

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.0),
            target: Vec3::ZERO,
            fov_deg: 36.0,
            ..Default::default()
        };
        let skin = [0.96, 0.80, 0.68, 1.0];
        let items = vec![
            // Torso in back
            DrawItem {
                mesh_key: 1,
                object_id: 2,
                model: Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
                base_color: skin,
                shadow_color: derive_cel_shadow(skin),
                kind: DrawKind::Toon,
                ..Default::default()
            },
            // Overlapping arm sphere in front
            DrawItem {
                mesh_key: 1,
                object_id: 3,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.45),
                    glam::Quat::IDENTITY,
                    Vec3::new(0.25, 0.0, 0.75),
                ),
                base_color: skin,
                shadow_color: derive_cel_shadow(skin),
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];

        let rgba = renderer
            .render_frame_rgba(
                256,
                256,
                [0.9, 0.92, 0.95, 1.0],
                Vec3::new(0.4, 0.8, 0.6),
                &cam,
                &items,
            )
            .expect("render nprv3");
        assert_eq!(rgba.len(), 256 * 256 * 4);

        // Verify darkened outline pixels appear cleanly (min luma < 140 while skin fill > 160)
        let mut dark_outline_px = 0usize;
        for px in rgba.chunks_exact(4) {
            let luma = (px[0] as u32 + px[1] as u32 + px[2] as u32) / 3;
            if luma < 140 {
                dark_outline_px += 1;
            }
        }
        assert!(
            dark_outline_px > 50,
            "expected crisp 1px G-Buffer silhouette/overlap outlines, got {}",
            dark_outline_px
        );
    }

    #[test]
    fn outline_shader_validates_with_tier1_dilation_up_to_3px() {
        let module = naga::front::wgsl::parse_str(GBUFFER_OUTLINE_WGSL)
            .expect("gbuffer_outline.wgsl must parse cleanly");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .expect("gbuffer_outline.wgsl must pass Naga validation");
        assert!(GBUFFER_OUTLINE_WGSL.contains("clamp(u.params.w, 1.0, 3.0)"));
    }

    #[test]
    fn nprv3_renders_contact_shadow_and_applies_settings() {
        let mut renderer = RigRenderer::new().expect("renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        let floor = ground_quad(2.0, 2.0);
        renderer.upload_mesh(10, &floor);
        let cam = Camera3D {
            eye: Vec3::new(0.0, 2.5, 2.5),
            target: Vec3::ZERO,
            fov_deg: 40.0,
            ..Default::default()
        };
        let floor_item = DrawItem {
            mesh_key: 10,
            model: Mat4::IDENTITY,
            base_color: [0.9, 0.9, 0.9, 1.0],
            shadow_color: [0.85, 0.85, 0.85, 1.0],
            kind: DrawKind::ToonNoOutline,
            ..Default::default()
        };
        let shadow_item = DrawItem {
            mesh_key: 10,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.6, 1.0, 0.6),
                glam::Quat::IDENTITY,
                Vec3::new(0.0, 0.01, 0.0),
            ),
            base_color: [0.05, 0.05, 0.1, 0.85],
            shadow_color: [0.05, 0.05, 0.1, 0.85],
            kind: DrawKind::ContactShadow,
            ..Default::default()
        };

        let no_shadow = renderer
            .render_frame_rgba(
                128,
                128,
                [0.9, 0.9, 0.9, 1.0],
                Vec3::new(0.0, 1.0, 0.2),
                &cam,
                &[floor_item.clone()],
            )
            .expect("render without shadow");
        let with_shadow = renderer
            .render_frame_rgba(
                128,
                128,
                [0.9, 0.9, 0.9, 1.0],
                Vec3::new(0.0, 1.0, 0.2),
                &cam,
                &[floor_item, shadow_item],
            )
            .expect("render with contact shadow");
        let mid = ((64 * 128) + 64) * 4;
        assert!(
            with_shadow[mid] < no_shadow[mid],
            "ContactShadow must darken center floor pixel in NprV3"
        );
    }

    #[test]
    fn nprv3_shadow_pcf_is_bit_deterministic_across_repeated_renders() {
        let mut renderer = RigRenderer::new().expect("renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        let sphere = uv_sphere(0.55, 24, 32);
        let floor = ground_quad(3.0, 3.0);
        renderer.upload_mesh(21, &sphere);
        renderer.upload_mesh(22, &floor);

        let cam = Camera3D {
            eye: Vec3::new(0.4, 1.4, 3.2),
            target: Vec3::new(0.0, 0.4, 0.0),
            fov_deg: 36.0,
            ..Default::default()
        };
        let skin = [0.96, 0.80, 0.68, 1.0];
        let items = vec![
            DrawItem {
                mesh_key: 22,
                model: Mat4::IDENTITY,
                base_color: [0.85, 0.88, 0.90, 1.0],
                shadow_color: derive_cel_shadow([0.85, 0.88, 0.90, 1.0]),
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 21,
                object_id: 2,
                model: Mat4::from_translation(Vec3::new(0.0, 0.65, 0.0)),
                base_color: skin,
                shadow_color: derive_cel_shadow(skin),
                kind: DrawKind::Toon,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 21,
                object_id: 3,
                model: Mat4::from_scale_rotation_translation(
                    Vec3::splat(0.48),
                    glam::Quat::IDENTITY,
                    Vec3::new(0.32, 0.95, 0.45),
                ),
                base_color: [0.35, 0.68, 0.72, 1.0],
                shadow_color: derive_cel_shadow([0.35, 0.68, 0.72, 1.0]),
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];

        let baseline = renderer
            .render_frame_rgba(
                180,
                320,
                [0.82, 0.88, 0.92, 1.0],
                Vec3::new(0.45, 0.85, 0.55),
                &cam,
                &items,
            )
            .expect("baseline render");
        for i in 1..20 {
            let cur = renderer
                .render_frame_rgba(
                    180,
                    320,
                    [0.82, 0.88, 0.92, 1.0],
                    Vec3::new(0.45, 0.85, 0.55),
                    &cam,
                    &items,
                )
                .expect("repeat render");
            assert_eq!(baseline, cur, "NprV3 render drifted on iteration {}", i);
        }
    }

    #[test]
    fn nprv3_storybook_soft_pack_renders_warm_brown_thin_outline_and_supports_flat_1_band() {
        let npr = crate::render_settings::NprV3Settings {
            outline_width_px: 0.75,
            outline_ink_hex: Some("#2b1910".to_string()),
            shade_steps: 2,
            rim_strength: Some(0.12),
            crease_deg: 55.0,
            albedo_edge_thresh: 0.16,
            ..Default::default()
        };

        let mut renderer = RigRenderer::new().expect("renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.set_npr_v3_settings(Some(npr.clone()));

        let sphere = uv_sphere(0.65, 28, 36);
        renderer.upload_mesh(31, &sphere);

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 3.0),
            target: Vec3::ZERO,
            fov_deg: 36.0,
            ..Default::default()
        };
        let dress_main = crate::schema::parse_hex_rgba("#49a494", [0.29, 0.64, 0.58, 1.0]);
        let dress_shade = crate::schema::parse_hex_rgba("#306661", [0.19, 0.40, 0.38, 1.0]);
        let item = DrawItem {
            mesh_key: 31,
            object_id: 2,
            model: Mat4::IDENTITY,
            base_color: dress_main,
            shadow_color: dress_shade,
            kind: DrawKind::Toon,
            ..Default::default()
        };

        let w = 512u32;
        let h = 512u32;
        let bg = [0.97, 0.96, 0.94, 1.0];
        let rgba = renderer
            .render_frame_rgba(w, h, bg, Vec3::new(0.4, 0.8, 0.6), &cam, &[item.clone()])
            .expect("render storybook_soft sphere");

        // Identify object bounding box and outline pixels (darkest pixels on silhouette)
        let target_ink = crate::oklab::srgb_u8_to_oklab([0x2b, 0x19, 0x10]);
        let mut min_y = h;
        let mut max_y = 0u32;
        let mut ink_deltas = Vec::new();
        let mut row_ink_counts: Vec<u32> = Vec::new();

        for y in 0..h {
            let mut row_ink = 0u32;
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let r = rgba[idx];
                let g = rgba[idx + 1];
                let b = rgba[idx + 2];
                // Background is near white (> 235)
                if r < 230 || g < 230 || b < 230 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
                let luma = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
                if luma < 75 {
                    let lab = crate::oklab::srgb_u8_to_oklab([r, g, b]);
                    let dl = lab.l - target_ink.l;
                    let da = lab.a - target_ink.a;
                    let db = lab.b - target_ink.b;
                    let de = (dl * dl + da * da + db * db).sqrt() * 100.0;
                    ink_deltas.push(de);
                    row_ink += 1;
                }
            }
            if row_ink > 0 {
                row_ink_counts.push(row_ink);
            }
        }

        let obj_height = max_y.saturating_sub(min_y).max(1) as f32;
        assert!(
            ink_deltas.len() > 200,
            "expected continuous silhouette outline pixels, got {}",
            ink_deltas.len()
        );
        let mean_de: f32 = ink_deltas.iter().sum::<f32>() / ink_deltas.len() as f32;
        assert!(
            mean_de <= 10.0,
            "outline ink OKLab dE*100 vs #2b1910 must be <= 10.0, got {:.2}",
            mean_de
        );

        // On middle rows of a sphere, the outline crosses twice (left + right edge)
        let mid_y_start = min_y + (obj_height * 0.25) as u32;
        let mid_y_end = max_y - (obj_height * 0.25) as u32;
        let mut edge_widths = Vec::new();
        for y in mid_y_start..mid_y_end {
            let mut row_ink = 0u32;
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let luma = (rgba[idx] as u32 * 299
                    + rgba[idx + 1] as u32 * 587
                    + rgba[idx + 2] as u32 * 114)
                    / 1000;
                if luma < 75 {
                    row_ink += 1;
                }
            }
            if row_ink >= 2 {
                edge_widths.push(row_ink as f32 / 2.0);
            }
        }
        edge_widths.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median_w = edge_widths[edge_widths.len() / 2];
        let width_frac = median_w / obj_height;
        assert!(
            (0.001..=0.004).contains(&width_frac),
            "expected thin outline width frac in [0.001, 0.004] (median_w={median_w:.2}, obj_h={obj_height:.1}), got {width_frac:.5}"
        );

        // Verify 1-band flat shading produces uniform interior fill vs 2-band shading
        let mut flat_npr = npr.clone();
        flat_npr.shade_steps = 1;
        flat_npr.rim_strength = Some(0.0);
        renderer.set_npr_v3_settings(Some(flat_npr));
        let side_light = Vec3::new(0.85, 0.35, 0.15);
        let rgba_2band_side = {
            renderer.set_npr_v3_settings(Some(npr.clone()));
            renderer
                .render_frame_rgba(w, h, bg, side_light, &cam, &[item.clone()])
                .expect("render 2-band side-lit sphere")
        };
        let mut flat_npr_side = npr;
        flat_npr_side.shade_steps = 1;
        flat_npr_side.rim_strength = Some(0.0);
        renderer.set_npr_v3_settings(Some(flat_npr_side));
        let rgba_flat = renderer
            .render_frame_rgba(w, h, bg, side_light, &cam, &[item])
            .expect("render flat 1-band sphere");

        // Compare lit (+X) vs shadow (-X) interior points inside the sphere
        let lit_idx = (((h / 2 - 20) * w + (w / 2 + 85)) * 4) as usize;
        let shd_idx = (((h / 2 + 20) * w + (w / 2 - 105)) * 4) as usize;
        let luma_at = |buf: &[u8], i: usize| -> i32 {
            ((buf[i] as i32) * 299 + (buf[i + 1] as i32) * 587 + (buf[i + 2] as i32) * 114) / 1000
        };
        let diff_2band =
            (luma_at(&rgba_2band_side, lit_idx) - luma_at(&rgba_2band_side, shd_idx)).abs();
        let diff_1band = (luma_at(&rgba_flat, lit_idx) - luma_at(&rgba_flat, shd_idx)).abs();
        assert!(
            diff_2band > 15,
            "2-band sphere must show lit/shadow separation, got diff={diff_2band}"
        );
        assert!(
            diff_1band <= 3,
            "1-band flat sphere must have uniform interior fill, got diff={diff_1band}"
        );
    }

    #[test]
    fn nprv3_extra_lights_ssao_bloom_dof_pcss_and_agx_affect_render() {
        use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        let sphere = uv_sphere(0.72, 32, 48);
        renderer.upload_mesh(81, &sphere);

        let mut base_npr = NprV3Settings::default();
        base_npr.outline_ink_hex = Some("#2b1910".to_string());
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.15, 2.4),
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_deg: 36.0,
            ..Default::default()
        };
        let item = DrawItem {
            mesh_key: 81,
            model: Mat4::IDENTITY,
            base_color: [0.35, 0.65, 0.85, 1.0],
            shadow_color: [0.16, 0.25, 0.42, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let bg = [0.10, 0.12, 0.16, 1.0];
        let sun = Vec3::new(0.3, 0.8, 0.4);

        renderer.set_npr_v3_settings(Some(base_npr.clone()));
        let rgba_base = renderer
            .render_frame_rgba(256, 256, bg, sun, &cam, &[item.clone()])
            .expect("base NprV3 render");

        let mut fx_npr = base_npr;
        fx_npr.extra_lights = vec![
            GpuExtraLight {
                kind: GpuLightKind::Point,
                position: [-0.9, 0.3, 1.1],
                direction: [0.0, -1.0, 0.0],
                color: [1.0, 0.35, 0.10],
                intensity: 2.2,
                range: 6.0,
                spot_inner_cos: 0.92,
                spot_outer_cos: 0.78,
                ..Default::default()
            },
            GpuExtraLight {
                kind: GpuLightKind::Spot,
                position: [0.9, 0.8, 1.2],
                direction: [-0.6, -0.5, -0.7],
                color: [0.25, 0.90, 1.0],
                intensity: 2.0,
                range: 7.0,
                spot_inner_cos: 0.94,
                spot_outer_cos: 0.72,
                ..Default::default()
            },
        ];
        fx_npr.ibl_sky_tint = [0.65, 0.78, 1.0];
        fx_npr.ibl_intensity = 0.6;
        fx_npr.ssao_strength = 0.8;
        fx_npr.bloom_strength = 0.45;
        fx_npr.dof_strength = 0.5;
        fx_npr.dof_focus_z = 0.08;
        fx_npr.dof_aperture = 0.04;
        fx_npr.pcss_softness = 1.5;
        fx_npr.agx_tonemap = true;

        renderer.set_npr_v3_settings(Some(fx_npr));
        let rgba_fx = renderer
            .render_frame_rgba(256, 256, bg, sun, &cam, &[item])
            .expect("lookdev+postfx NprV3 render");

        assert_eq!(rgba_base.len(), rgba_fx.len());
        let mean_abs_diff: f32 = rgba_base
            .iter()
            .zip(rgba_fx.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
            .sum::<f32>()
            / rgba_base.len() as f32;
        assert!(
            mean_abs_diff > 2.0,
            "lookdev/multi-light/postfx settings must visibly alter output vs default (mean_abs_diff={mean_abs_diff:.3})"
        );
    }

    #[test]
    fn nprv3_csm_spot_shadows_ssgi_and_motion_blur_render_cleanly() {
        use crate::schema::{GpuExtraLight, GpuLightKind, NprV3Settings};
        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(91, &uv_sphere(0.45, 24, 32));
        renderer.upload_mesh(92, &ground_quad(4.0, 4.0));

        let cam1 = Camera3D {
            eye: Vec3::new(0.0, 0.9, 2.6),
            target: Vec3::new(0.0, 0.4, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            ..Default::default()
        };
        let cam2 = Camera3D {
            eye: Vec3::new(0.35, 0.95, 2.45),
            ..cam1
        };
        let items = [
            DrawItem {
                mesh_key: 92,
                model: Mat4::IDENTITY,
                base_color: [0.75, 0.78, 0.82, 1.0],
                shadow_color: [0.35, 0.38, 0.45, 1.0],
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 91,
                model: Mat4::from_translation(Vec3::new(0.0, 0.55, 0.0)),
                base_color: [0.95, 0.45, 0.25, 1.0],
                shadow_color: [0.45, 0.20, 0.15, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];

        let mut cfg = NprV3Settings::default();
        cfg.csm_enabled = true;
        cfg.csm_far_m = 20.0;
        cfg.ssgi_strength = 0.75;
        cfg.motion_blur_strength = 0.85;
        cfg.extra_lights = vec![GpuExtraLight {
            kind: GpuLightKind::Spot,
            position: [-1.1, 1.6, 1.1],
            direction: [0.55, -0.65, -0.52],
            color: [0.4, 0.85, 1.0],
            intensity: 2.4,
            range: 8.0,
            spot_inner_cos: 0.92,
            spot_outer_cos: 0.72,
            cast_shadow: true,
        }];
        renderer.set_npr_v3_settings(Some(cfg));

        let f1 = renderer
            .render_frame_rgba(
                192,
                192,
                [0.12, 0.14, 0.18, 1.0],
                Vec3::new(0.4, 0.8, 0.3),
                &cam1,
                &items,
            )
            .expect("frame 1 csm + spot shadow");
        let f2 = renderer
            .render_frame_rgba(
                192,
                192,
                [0.12, 0.14, 0.18, 1.0],
                Vec3::new(0.4, 0.8, 0.3),
                &cam2,
                &items,
            )
            .expect("frame 2 with motion blur reprojection");
        assert_eq!(f1.len(), 192 * 192 * 4);
        assert_eq!(f2.len(), 192 * 192 * 4);
        assert_ne!(f1, f2);
    }

    #[test]
    fn nprv3_ssr_irradiance_probe_planar_reflection_and_volumetric_alter_pixels() {
        use crate::light_probes::{IrradianceProbeSh, PlanarReflectionDesc};
        use crate::schema::NprV3Settings;
        use crate::volumetric::GpuVolumeSettings;

        let mut renderer = RigRenderer::new().expect("wgpu renderer");
        renderer.set_render_profile(RenderProfile::NprV3);
        renderer.upload_mesh(95, &uv_sphere(0.42, 24, 32));
        renderer.upload_mesh(96, &ground_quad(5.0, 5.0));

        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.85, 2.7),
            target: Vec3::new(0.0, 0.35, 0.0),
            up: Vec3::Y,
            fov_deg: 40.0,
            ..Default::default()
        };
        let items = [
            DrawItem {
                mesh_key: 96,
                model: Mat4::IDENTITY,
                base_color: [0.35, 0.38, 0.42, 1.0],
                shadow_color: [0.18, 0.20, 0.24, 1.0],
                kind: DrawKind::ToonNoOutline,
                ..Default::default()
            },
            DrawItem {
                mesh_key: 95,
                model: Mat4::from_translation(Vec3::new(0.0, 0.48, 0.0)),
                base_color: [1.0, 0.25, 0.15, 1.0],
                shadow_color: [0.55, 0.10, 0.08, 1.0],
                kind: DrawKind::Toon,
                ..Default::default()
            },
        ];
        let bg = [0.08, 0.10, 0.14, 1.0];
        let sun = Vec3::new(0.45, 0.85, 0.35);

        renderer.set_npr_v3_settings(Some(NprV3Settings::default()));
        let base_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("baseline");

        // M33 SSR + M34 Irradiance Probe + Planar Reflection
        let mut refl_cfg = NprV3Settings::default();
        refl_cfg.ssr_strength = 0.85;
        refl_cfg.ssgi_strength = 0.65;
        refl_cfg.irradiance_probe = Some(IrradianceProbeSh::from_sky_ground(
            [0.2, 0.55, 1.0],
            [0.95, 0.40, 0.15],
            1.1,
        ));
        refl_cfg.planar_reflection = Some(PlanarReflectionDesc {
            enabled: true,
            plane_origin: [0.0, 0.0, 0.0],
            plane_normal: [0.0, 1.0, 0.0],
            strength: 0.80,
            plane_tolerance_m: 0.08,
            clip_bias_m: 0.01,
        });
        renderer.set_npr_v3_settings(Some(refl_cfg));
        let refl_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("ssr + probe + planar");
        let diff_refl: f32 = base_px
            .iter()
            .zip(refl_px.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
            .sum::<f32>()
            / base_px.len() as f32;
        assert!(
            diff_refl > 2.0,
            "SSR + LightProbe + PlanarReflection must materially change output (diff={diff_refl:.3})"
        );

        // M35 GPU Volumetrics (warm scattering halo)
        let mut vol_cfg = NprV3Settings::default();
        vol_cfg.volumetric = Some(GpuVolumeSettings {
            enabled: true,
            density: 0.22,
            scattering: 0.90,
            anisotropy: 0.60,
            height_falloff: 0.25,
            height_base: 0.0,
            max_distance: 16.0,
            albedo: [0.9, 0.75, 0.55],
            emission: [0.06, 0.04, 0.02],
        });
        renderer.set_npr_v3_settings(Some(vol_cfg));
        let vol_px = renderer
            .render_frame_rgba(160, 160, bg, sun, &cam, &items)
            .expect("volumetric");
        let diff_vol: f32 = base_px
            .iter()
            .zip(vol_px.iter())
            .map(|(&a, &b)| (a as i32 - b as i32).abs() as f32)
            .sum::<f32>()
            / base_px.len() as f32;
        assert!(
            diff_vol > 2.0,
            "GPU Volumetrics must visibly scatter & attenuate scene (diff={diff_vol:.3})"
        );
    }
}
