//! `GbufferPipeline` state and pipeline construction.
use super::types::*;

pub(crate) struct GbufferPipeline {
    pub(crate) gb_frame_bgl: wgpu::BindGroupLayout,
    pub(crate) gb_object_bgl: wgpu::BindGroupLayout,
    pub(crate) outline_bgl: wgpu::BindGroupLayout,
    pub(crate) resolve_bgl: wgpu::BindGroupLayout,
    pub(crate) solid_pipeline: wgpu::RenderPipeline,
    pub(crate) nocull_pipeline: wgpu::RenderPipeline,
    pub(crate) alpha_pipeline: wgpu::RenderPipeline,
    pub(crate) alpha_mtoon_cull_pipeline: wgpu::RenderPipeline,
    pub(crate) alpha_mtoon_nocull_pipeline: wgpu::RenderPipeline,
    pub(crate) planar_refl_pipeline: wgpu::RenderPipeline,
    pub(crate) outline_pipeline: wgpu::RenderPipeline,
    pub(crate) resolve_pipeline: wgpu::RenderPipeline,
    pub(crate) contact_shadow_pipeline: wgpu::RenderPipeline,
    pub(crate) shadow_array_view: wgpu::TextureView,
    pub(crate) shadow_array_layers: Vec<wgpu::TextureView>,
    pub(crate) max_tex_dim: u32,
    pub(crate) targets: Option<GbufferTargets>,
    // K-REN19 Gaussian splat pass state.
    pub(crate) splat_pipeline: wgpu::RenderPipeline,
    pub(crate) splat_bgl: wgpu::BindGroupLayout,
    pub(crate) splat_uniform_buf: wgpu::Buffer,
    pub(crate) splat_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    // K-REN19 hair-curve segment pass state.
    pub(crate) curve_pipeline: wgpu::RenderPipeline,
    pub(crate) curve_bgl: wgpu::BindGroupLayout,
    pub(crate) curve_uniform_buf: wgpu::Buffer,
    pub(crate) curve_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    // K-GP1 Grease Pencil stroke pass state.
    pub(crate) gp_stroke_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_stroke_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_stroke_uniform_buf: wgpu::Buffer,
    pub(crate) gp_stroke_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    // K-GP7 holdout revealage + composite state.
    pub(crate) gp_holdout_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_holdout_uniform_buf: wgpu::Buffer,
    pub(crate) gp_holdout_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    pub(crate) gp_composite_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_composite_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_composite_uniform_buf: wgpu::Buffer,
    pub(crate) gp_sampler: wgpu::Sampler,
    // K-GP4 nearest sampler for the scene depth texture.
    pub(crate) gp_depth_sampler: wgpu::Sampler,
    // K-GP3 GP light pool (storage buffer + CPU-side list).
    pub(crate) gp_light_buf: wgpu::Buffer,
    pub(crate) gp_lights: Vec<crate::pipeline::gp_strokes::GpLight>,
    // K-GP5 fill pipelines + sets.
    pub(crate) gp_fill_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_fill_holdout_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_fill_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_fill_uniform_buf: wgpu::Buffer,
    pub(crate) gp_fill_holdout_uniform_buf: wgpu::Buffer,
    pub(crate) gp_fill_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    pub(crate) gp_fill_holdout_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    // Material bitmap textures + filtering sampler for textured GP strokes & fills.
    pub(crate) gp_tex_sampler: wgpu::Sampler,
    pub(crate) gp_default_tex: wgpu::Texture,
    pub(crate) gp_default_tex_view: wgpu::TextureView,
    pub(crate) gp_layer_stroke_textures: std::collections::HashMap<u64, (wgpu::Texture, wgpu::TextureView)>,
    pub(crate) gp_layer_fill_textures: std::collections::HashMap<u64, (wgpu::Texture, wgpu::TextureView)>,
    // K-GP6 per-layer blend modes by set key.
    pub(crate) gp_layer_blends: std::collections::HashMap<u64, crate::pipeline::gp_strokes::GpBlendMode>,
    // K-GP6 mask sources + per-layer mask refs (slot uniform buffer).
    pub(crate) gp_mask_stroke_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    pub(crate) gp_mask_fill_sets: std::collections::HashMap<u64, (wgpu::Buffer, u32)>,
    pub(crate) gp_layer_masks: std::collections::HashMap<u64, (u64, bool)>,
    pub(crate) gp_layer_masks_multi: std::collections::HashMap<u64, Vec<(u64, bool)>>,
    pub(crate) gp_layer_models: std::collections::HashMap<u64, glam::Mat4>,
    pub(crate) gp_mask_uniform_buf: wgpu::Buffer,
    pub(crate) gp_mask_combine_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_mask_combine_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_mask_combine_uniform_buf: wgpu::Buffer,
    // K-GP28 3-pass SMAA perceptual resolve on gp_tex.
    pub(crate) gp_smaa_sampler: wgpu::Sampler,
    pub(crate) gp_smaa_edge_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_smaa_edge_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_smaa_weight_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_smaa_weight_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_smaa_blend_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_smaa_blend_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_smaa_uniform_buf: wgpu::Buffer,
    // K-GP16 per-layer image-space shader FX pipeline & storage.
    pub(crate) gp_fx_bgl: wgpu::BindGroupLayout,
    pub(crate) gp_fx_pipeline: wgpu::RenderPipeline,
    pub(crate) gp_fx_uniform_buf: wgpu::Buffer,
    pub(crate) gp_layer_fx: std::collections::HashMap<u64, Vec<crate::pipeline::gp_fx::GpuGpShaderFx>>,
    // K-REN2 GPU wavefront compute pipelines.
    pub(crate) wavefront_pipeline: wgpu::ComputePipeline,
    pub(crate) wavefront_bgl: wgpu::BindGroupLayout,
    pub(crate) wavefront_convert_pipeline: wgpu::ComputePipeline,
    pub(crate) wavefront_convert_bgl: wgpu::BindGroupLayout,
    // K-SIM21 GPU Texture3D sim volume raymarch pass.
    pub(crate) sim_vol_bgl: wgpu::BindGroupLayout,
    pub(crate) sim_vol_pipeline: wgpu::RenderPipeline,
    pub(crate) sim_vol_sampler: wgpu::Sampler,
    pub(crate) sim_vol_uniform_buf: wgpu::Buffer,
    pub(crate) sim_volumes: std::collections::HashMap<u64, crate::pipeline::sim_render::GpuSimVolume>,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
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
struct GbLight { pos_kind: vec4<f32>, dir_range: vec4<f32>, color_intensity: vec4<f32>, spot_params: vec4<f32>, area_params: vec4<f32>, area_up: vec4<f32> };
struct Frame { view_proj: mat4x4<f32>, view: mat4x4<f32>, camera_pos: vec4<f32>, light_dir: vec4<f32>, fog_color: vec4<f32>, light_view_proj: mat4x4<f32>, scene_params: vec4<f32>, light_meta: vec4<f32>, ibl_params: vec4<f32>, csm_meta: vec4<f32>, clip_plane: vec4<f32>, probe_meta: vec4<f32>, probe_sh: array<vec4<f32>, 9>, extra_lights: array<GbLight, 8>, csm_view_projs: array<mat4x4<f32>, 3>, extra_light_shadow_vps: array<mat4x4<f32>, 5>, probe_vol_meta: vec4<f32>, probe_points: array<vec4<f32>, 4>, probe_coeffs: array<vec4<f32>, 36> };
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
        let shadow_array_layers: Vec<wgpu::TextureView> = (0
            ..crate::csm_shadows::SHADOW_ARRAY_LAYERS)
            .map(|layer| {
                shadow_array_tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();

        // K-REN19 Gaussian splat pipeline (instanced billboards over final).
        let splat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-splat-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let splat_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gsplat-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::gsplat::GSPLAT_WGSL.into()),
        });
        let splat_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-splat-layout"),
            bind_group_layouts: &[&splat_bgl],
            push_constant_ranges: &[],
        });
        let splat_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-gsplat-pipeline"),
            layout: Some(&splat_pl_layout),
            vertex: wgpu::VertexState {
                module: &splat_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &splat_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let splat_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-splat-uniform"),
            size: std::mem::size_of::<crate::pipeline::gsplat::SplatUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-REN19 hair-curve segment pipeline (cylindrical billboards).
        let curve_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-curve-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let curve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("curves-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::curves::CURVES_WGSL.into()),
        });
        let curve_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-curve-layout"),
            bind_group_layouts: &[&curve_bgl],
            push_constant_ranges: &[],
        });
        let curve_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-curves-pipeline"),
            layout: Some(&curve_pl_layout),
            vertex: wgpu::VertexState {
                module: &curve_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &curve_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let curve_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-curve-uniform"),
            size: std::mem::size_of::<crate::pipeline::gsplat::SplatUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-GP1 Grease Pencil stroke pipeline (screen-space expansion).
        let gp_stroke_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-stroke-bgl"),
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
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // K-GP4: scene depth texture + sampler (fragment manual test).
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                // K-GP3: GP light pool storage (fragment only).
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let gp_tex_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nprv3-gp-tex-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let gp_default_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nprv3-gp-default-tex"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let gp_default_tex_view = gp_default_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let gp_depth_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nprv3-gp-depth-sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let gp_light_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-light-pool"),
            size: (crate::pipeline::gp_strokes::GP_LIGHT_MAX
                * std::mem::size_of::<crate::pipeline::gp_strokes::GpLight>())
                as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-GP5 fill pipelines (normal premultiplied + holdout reveal).
        let gp_fill_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-fill-bgl"),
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
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let gp_fill_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gp-fill-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::gp_strokes::GP_FILL_WGSL.into()),
        });
        let gp_fill_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-gp-fill-layout"),
            bind_group_layouts: &[&gp_fill_bgl],
            push_constant_ranges: &[],
        });
        let mk_fill_pipeline = |label: &'static str,
                                color: wgpu::BlendComponent,
                                alpha: wgpu::BlendComponent| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&gp_fill_pl_layout),
                vertex: wgpu::VertexState {
                    module: &gp_fill_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &gp_fill_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState { color, alpha }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let gp_fill_pipeline = mk_fill_pipeline(
            "nprv3-gp-fill-pipeline",
            wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        );
        let gp_fill_holdout_pipeline = mk_fill_pipeline(
            "nprv3-gp-fill-holdout-pipeline",
            wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
            wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        );
        let mk_fill_uniform = |label: &'static str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 128 * 256,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let gp_fill_uniform_buf = mk_fill_uniform("nprv3-gp-fill-uniform");
        let gp_fill_holdout_uniform_buf = mk_fill_uniform("nprv3-gp-fill-holdout-uniform");
        let gp_stroke_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gp-strokes-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::gp_strokes::GP_STROKE_WGSL.into()),
        });
        let gp_stroke_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-gp-stroke-layout"),
            bind_group_layouts: &[&gp_stroke_bgl],
            push_constant_ranges: &[],
        });
        let gp_stroke_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-gp-strokes-pipeline"),
            layout: Some(&gp_stroke_pl_layout),
            vertex: wgpu::VertexState {
                module: &gp_stroke_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &gp_stroke_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let gp_stroke_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-stroke-uniform"),
            size: 128 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-GP7 holdout pipeline: same GP shader in reveal mode
        // (uniform params.w = 1), additive alpha into the reveal target.
        let gp_holdout_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-gp-holdout-pipeline"),
            layout: Some(&gp_stroke_pl_layout),
            vertex: wgpu::VertexState {
                module: &gp_stroke_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &gp_stroke_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::Zero,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let gp_holdout_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-holdout-uniform"),
            size: 128 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-GP7 composite: premultiplied GP accumulation modulated by
        // (1 - reveal) over the resolved final frame.
        let gp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nprv3-gp-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let gp_composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-composite-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // K-GP28 composite params (out size + supersample scale).
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // K-GP6: destination frame copy for blend operations.
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // K-GP6: layer mask texture + per-layer mask params.
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // K-GP7: pre-GP scene snapshot for per-layer holdout restoration.
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let gp_composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gp-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(
                crate::pipeline::gp_strokes::GP_COMPOSITE_WGSL.into(),
            ),
        });
        let gp_composite_pl_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("nprv3-gp-composite-layout"),
                bind_group_layouts: &[&gp_composite_bgl],
                push_constant_ranges: &[],
            });
        let gp_composite_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-composite-uniform"),
            // K-GP6: one 16-byte slot per layer (256-byte aligned offsets).
            size: 64 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gp_mask_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-mask-uniform"),
            size: 64 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gp_composite_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("nprv3-gp-composite-pipeline"),
                layout: Some(&gp_composite_pl_layout),
                vertex: wgpu::VertexState {
                    module: &gp_composite_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &gp_composite_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        // K-GP6: replace blend — the shader computes the
                        // blended result against the destination copy.
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::Zero,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::Zero,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });

        // K-GP6: multi-mask combine pipeline (multiplies mask_view.a by mask_tmp_view.a or 1-a).
        let gp_mask_combine_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-mask-combine-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let gp_mask_combine_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gp-mask-combine-shader"),
            source: wgpu::ShaderSource::Wgsl(
                crate::pipeline::gp_strokes::GP_MASK_COMBINE_WGSL.into(),
            ),
        });
        let gp_mask_combine_pl_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("nprv3-gp-mask-combine-layout"),
                bind_group_layouts: &[&gp_mask_combine_bgl],
                push_constant_ranges: &[],
            });
        let gp_mask_combine_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("nprv3-gp-mask-combine-pipeline"),
                layout: Some(&gp_mask_combine_pl_layout),
                vertex: wgpu::VertexState {
                    module: &gp_mask_combine_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &gp_mask_combine_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::Zero,
                                dst_factor: wgpu::BlendFactor::Zero,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::Zero,
                                dst_factor: wgpu::BlendFactor::SrcAlpha,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });
        let gp_mask_combine_uniform_buf = {
            use wgpu::util::DeviceExt;
            let mut init = [[0.0f32; 4]; 2 * 16];
            init[16] = [1.0, 0.0, 0.0, 0.0];
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("nprv3-gp-mask-combine-uniform"),
                contents: bytemuck::cast_slice(&init),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };

        // K-GP28: 3-pass SMAA perceptual resolve pipelines on gp_tex.
        let gp_smaa_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nprv3-gp-smaa-sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let gp_smaa_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-smaa-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gp_smaa_edge_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-smaa-edge-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let gp_smaa_weight_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-smaa-weight-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let gp_smaa_blend_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-smaa-blend-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mk_smaa_pipeline = |label: &'static str,
                                shader_label: &'static str,
                                wgsl: &'static str,
                                bgl: &wgpu::BindGroupLayout| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(shader_label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            });
            let pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[bgl],
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let gp_smaa_edge_pipeline = mk_smaa_pipeline(
            "nprv3-gp-smaa-edge-pipeline",
            "gp-smaa-edge-shader",
            crate::pipeline::gp_strokes::GP_SMAA_EDGE_WGSL,
            &gp_smaa_edge_bgl,
        );
        let gp_smaa_weight_pipeline = mk_smaa_pipeline(
            "nprv3-gp-smaa-weight-pipeline",
            "gp-smaa-weight-shader",
            crate::pipeline::gp_strokes::GP_SMAA_WEIGHT_WGSL,
            &gp_smaa_weight_bgl,
        );
        let gp_smaa_blend_pipeline = mk_smaa_pipeline(
            "nprv3-gp-smaa-blend-pipeline",
            "gp-smaa-blend-shader",
            crate::pipeline::gp_strokes::GP_SMAA_BLEND_WGSL,
            &gp_smaa_blend_bgl,
        );

        // K-GP16 per-layer image-space shader FX pipeline.
        let gp_fx_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-gp-fx-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let gp_fx_pipeline = mk_smaa_pipeline(
            "nprv3-gp-fx-pipeline",
            "gp-fx-shader",
            crate::pipeline::gp_fx::GP_FX_WGSL,
            &gp_fx_bgl,
        );
        let gp_fx_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-gp-fx-uniform"),
            size: 256 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // K-REN2 GPU wavefront compute pipelines (trace + convert).
        let wavefront_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wavefront-bgl"),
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
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let wavefront_convert_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wavefront-convert-bgl"),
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
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let wavefront_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wavefront-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::wavefront::WAVEFRONT_WGSL.into()),
        });
        let wavefront_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("wavefront-trace"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("wavefront-layout"),
                bind_group_layouts: &[&wavefront_bgl],
                push_constant_ranges: &[],
            })),
            module: &wavefront_shader,
            entry_point: Some("trace_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let wavefront_convert_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("wavefront-convert"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("wavefront-convert-layout"),
                bind_group_layouts: &[&wavefront_convert_bgl],
                push_constant_ranges: &[],
            })),
            module: &wavefront_shader,
            entry_point: Some("convert_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        // K-SIM21 GPU TextureDimension::D3 volume raymarch pipeline.
        let sim_vol_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nprv3-sim-vol-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let sim_vol_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nprv3-sim-vol-shader"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::sim_render::SIM_VOLUME_WGSL.into()),
        });
        let sim_vol_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nprv3-sim-vol-layout"),
            bind_group_layouts: &[&sim_vol_bgl],
            push_constant_ranges: &[],
        });
        let sim_vol_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nprv3-sim-vol-pipeline"),
            layout: Some(&sim_vol_pl_layout),
            vertex: wgpu::VertexState {
                module: &sim_vol_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sim_vol_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let sim_vol_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nprv3-sim-vol-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let sim_vol_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nprv3-sim-vol-uniform"),
            size: std::mem::size_of::<crate::pipeline::sim_render::SimVolUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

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
            splat_pipeline,
            splat_bgl,
            splat_uniform_buf,
            splat_sets: std::collections::HashMap::new(),
            curve_pipeline,
            curve_bgl,
            curve_uniform_buf,
            curve_sets: std::collections::HashMap::new(),
            gp_stroke_pipeline,
            gp_stroke_bgl,
            gp_stroke_uniform_buf,
            gp_stroke_sets: std::collections::HashMap::new(),
            gp_holdout_pipeline,
            gp_holdout_uniform_buf,
            gp_holdout_sets: std::collections::HashMap::new(),
            gp_composite_pipeline,
            gp_composite_bgl,
            gp_composite_uniform_buf,
            gp_sampler,
            gp_depth_sampler,
            gp_light_buf,
            gp_lights: Vec::new(),
            gp_fill_pipeline,
            gp_fill_holdout_pipeline,
            gp_fill_bgl,
            gp_fill_uniform_buf,
            gp_fill_holdout_uniform_buf,
            gp_fill_sets: std::collections::HashMap::new(),
            gp_fill_holdout_sets: std::collections::HashMap::new(),
            gp_tex_sampler,
            gp_default_tex,
            gp_default_tex_view,
            gp_layer_stroke_textures: std::collections::HashMap::new(),
            gp_layer_fill_textures: std::collections::HashMap::new(),
            gp_layer_blends: std::collections::HashMap::new(),
            gp_mask_stroke_sets: std::collections::HashMap::new(),
            gp_mask_fill_sets: std::collections::HashMap::new(),
            gp_layer_masks: std::collections::HashMap::new(),
            gp_layer_masks_multi: std::collections::HashMap::new(),
            gp_layer_models: std::collections::HashMap::new(),
            gp_mask_uniform_buf,
            gp_mask_combine_bgl,
            gp_mask_combine_pipeline,
            gp_mask_combine_uniform_buf,
            gp_smaa_sampler,
            gp_smaa_edge_bgl,
            gp_smaa_edge_pipeline,
            gp_smaa_weight_bgl,
            gp_smaa_weight_pipeline,
            gp_smaa_blend_bgl,
            gp_smaa_blend_pipeline,
            gp_smaa_uniform_buf,
            gp_fx_bgl,
            gp_fx_pipeline,
            gp_fx_uniform_buf,
            gp_layer_fx: std::collections::HashMap::new(),
            wavefront_pipeline,
            wavefront_bgl,
            wavefront_convert_pipeline,
            wavefront_convert_bgl,
            sim_vol_bgl,
            sim_vol_pipeline,
            sim_vol_sampler,
            sim_vol_uniform_buf,
            sim_volumes: std::collections::HashMap::new(),
        }
    }
}
