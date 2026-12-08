//! Headless `wgpu` 4x MSAA toon/outline/2.5D offscreen renderer with fast RGBA readback.

use crate::camera::Camera3D;
use crate::mesh::{MeshData, Vertex};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const OUTLINE_WGSL: &str = include_str!("shaders/outline.wgsl");
pub const TOON_WGSL: &str = include_str!("shaders/toon.wgsl");
pub const SHADOW_25D_WGSL: &str = include_str!("shaders/shadow_25d.wgsl");
pub const SHADOW_DEPTH_WGSL: &str = include_str!("shaders/shadow_depth.wgsl");
pub const KUWAHARA_WGSL: &str = include_str!("shaders/kuwahara.wgsl");

const MSAA_SAMPLES: u32 = 4;
const SHADOW_MAP_SIZE: u32 = 2048;

/// Render pipeline profile (Audit §G9): `Legacy` preserves bit-exact G7 hashes;
/// `NprV2` enables sRGB linear shading, Filmic anime tonemapping, mipmaps + 8x anisotropy,
/// and 2048x2048 3x3 PCF directional shadows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureColorSpace {
    Srgb,
    Linear,
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderProfile {
    Legacy,
    NprV2,
    NprV3,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    fog_color: [f32; 4],
    light_view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ObjectUniform {
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    shadow_color: [f32; 4],
    outline_color: [f32; 4],
    params: [f32; 4],
    rim_color: [f32; 4],
    mtoon_params: [f32; 4],
    uv_transform: [f32; 4],
    /// `[has_normal, normal_scale, ao_strength, has_orm]`
    material_flags: [f32; 4],
    /// `[er, eg, eb, has_emissive]`
    emissive_factor: [f32; 4],
    /// `[has_height, height_scale, alpha_cutoff, surface_mode]`
    extra_material: [f32; 4],
    /// `[roughness_factor, metallic_factor, alpha_blend_flag, has_scalar_pbr]`
    pbr_factors: [f32; 4],
    /// `[hx, hy, hz, active]` world-space head forward direction for 3D face SDF.
    head_forward: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawKind {
    /// Solid 3D toon mesh (outline pass + 2-band cel shading pass).
    Toon,
    /// Solid 3D toon mesh without ink outline (e.g. ground floor plane).
    ToonNoOutline,
    /// Textured MToon anime cel-shaded 3D mesh (`.glb` / `.vrm`) with ink outline & alpha cutout.
    MToon,
    /// Textured MToon anime cel-shaded 3D mesh without backface outline (e.g. inner eye/lashes/hair).
    MToonNoOutline,
    /// Curved 2D face patch alpha-blended onto the front of a 3D head.
    FacePatch,
    /// Double-sided 2.5D cut-out puppet layer (`z_order` controls deterministic back-to-front draw order).
    CutoutPart(i32),
    /// Soft radial contact shadow quad on the floor.
    ContactShadow,
    /// 2.5D Ghibli parallax backdrop card (textured alpha quad).
    Backdrop25d,
}

#[derive(Debug, Clone)]
pub struct DrawItem {
    pub mesh_key: u64,
    pub model: Mat4,
    pub base_color: [f32; 4],
    pub shadow_color: [f32; 4],
    pub outline_color: [f32; 4],
    pub outline_width: f32,
    pub rim_strength: f32,
    pub fog_strength: f32,
    pub texture_key: Option<u64>,
    pub kind: DrawKind,
    /// `[r, g, b, fresnel_power]` for MToon rim lighting (`Default`: `[1.0, 0.96, 0.90, 3.0]`).
    pub rim_color: [f32; 4],
    /// `[shade_shift, shade_toony, rim_lift, use_custom_mtoon]` (`Default`: `[0.0, 0.90, 0.0, 0.0]`).
    pub mtoon_params: [f32; 4],
    /// `[scale_x, scale_y, offset_x, offset_y]` (`Default`: `[1.0, 1.0, 0.0, 0.0]`).
    pub uv_transform: [f32; 4],
    /// Optional explicit G-Buffer component ID for `NprV3` Tier 3 boundary outlines (`0` = auto draw index).
    pub object_id: u32,
    pub normal_texture_key: Option<u64>,
    pub orm_texture_key: Option<u64>,
    pub emissive_texture_key: Option<u64>,
    pub height_texture_key: Option<u64>,
    pub normal_scale: f32,
    pub ao_strength: f32,
    pub height_scale: f32,
    pub alpha_cutoff: f32,
    pub surface_mode: u8,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub pbr_factors: [f32; 4],
    pub emissive_factor: [f32; 3],
    /// `[hx, hy, hz, active]` world-space head forward vector (`active > 0.5` enables 3D face SDF orientation).
    pub head_forward: [f32; 4],
}

impl Default for DrawItem {
    fn default() -> Self {
        Self {
            mesh_key: 0,
            model: Mat4::IDENTITY,
            base_color: [1.0, 1.0, 1.0, 1.0],
            shadow_color: [0.8, 0.8, 0.85, 1.0],
            outline_color: [0.14, 0.10, 0.12, 1.0],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: None,
            kind: DrawKind::Toon,
            rim_color: [1.0, 0.96, 0.90, 3.0],
            mtoon_params: [0.0, 0.90, 0.0, 0.0],
            uv_transform: [1.0, 1.0, 0.0, 0.0],
            object_id: 0,
            normal_texture_key: None,
            orm_texture_key: None,
            emissive_texture_key: None,
            height_texture_key: None,
            normal_scale: 1.0,
            ao_strength: 1.0,
            height_scale: 0.0,
            alpha_cutoff: -1.0,
            surface_mode: 0,
            double_sided: false,
            alpha_blend: false,
            pbr_factors: [1.0, 1.0, 0.0, 0.0],
            emissive_factor: [0.0, 0.0, 0.0],
            head_forward: [0.0, 0.0, 1.0, 0.0],
        }
    }
}

pub(crate) struct GpuMesh {
    pub(crate) vbuf: wgpu::Buffer,
    pub(crate) ibuf: wgpu::Buffer,
    pub(crate) index_count: u32,
    pub(crate) center: Vec3,
}

struct GpuTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    bind_group_legacy: wgpu::BindGroup,
    bind_group_v2: wgpu::BindGroup,
}

struct RenderTargets {
    width: u32,
    height: u32,
    msaa_view: wgpu::TextureView,
    resolve_tex: wgpu::Texture,
    resolve_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    readback_buf: wgpu::Buffer,
    padded_bytes_per_row: u32,
}

pub struct RigRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_summary: String,
    shadow_depth_pipeline: wgpu::RenderPipeline,
    shadow_depth_nocull_pipeline: wgpu::RenderPipeline,
    outline_pipeline: wgpu::RenderPipeline,
    toon_pipeline: wgpu::RenderPipeline,
    toon_nocull_pipeline: wgpu::RenderPipeline,
    toon_blend_pipeline: wgpu::RenderPipeline,
    toon_blend_nocull_pipeline: wgpu::RenderPipeline,
    face_pipeline: wgpu::RenderPipeline,
    cutout_pipeline: wgpu::RenderPipeline,
    shadow_25d_pipeline: wgpu::RenderPipeline,
    frame_bgl: wgpu::BindGroupLayout,
    shadow_frame_bgl: wgpu::BindGroupLayout,
    object_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    sampler_legacy: wgpu::Sampler,
    sampler_v2: wgpu::Sampler,
    data_sampler: wgpu::Sampler,
    _shadow_map_tex: wgpu::Texture,
    shadow_map_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    _default_albedo_tex: wgpu::Texture,
    default_albedo_view: wgpu::TextureView,
    _default_normal_tex: wgpu::Texture,
    default_normal_view: wgpu::TextureView,
    _default_orm_tex: wgpu::Texture,
    default_orm_view: wgpu::TextureView,
    _default_emissive_tex: wgpu::Texture,
    default_emissive_view: wgpu::TextureView,
    _default_height_tex: wgpu::Texture,
    default_height_view: wgpu::TextureView,
    default_tex_bg_legacy: wgpu::BindGroup,
    default_tex_bg_v2: wgpu::BindGroup,
    meshes: HashMap<u64, GpuMesh>,
    textures: HashMap<u64, GpuTexture>,
    material_bgs: HashMap<
        (
            Option<u64>,
            Option<u64>,
            Option<u64>,
            Option<u64>,
            Option<u64>,
            bool,
        ),
        wgpu::BindGroup,
    >,
    targets: Option<RenderTargets>,
    gbuffer: crate::gbuffer_pass::GbufferPipeline,
    painterly_strength: f32,
    render_profile: RenderProfile,
    npr_v3_settings: Option<crate::schema::NprV3Settings>,
}

impl RigRenderer {
    /// Initializes a headless `wgpu` device (prefers hardware DX12/Vulkan, falls back to software adapter).
    pub fn new() -> Result<Self, String> {
        pollster::block_on(Self::new_async())
    }

    async fn new_async() -> Result<Self, String> {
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
                    "No compatible wgpu adapter (hardware or software) found".to_string()
                })?,
        };

        let info = adapter.get_info();
        let adapter_summary = format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("aetheria-render-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|e| format!("Failed to create wgpu device on {}: {}", adapter_summary, e))?;

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rig-frame-bgl"),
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
            ],
        });

        let object_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rig-object-bgl"),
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

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rig-tex-bgl"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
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
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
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

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 44,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let outline_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("outline-wgsl"),
            source: wgpu::ShaderSource::Wgsl(OUTLINE_WGSL.into()),
        });
        let toon_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("toon-wgsl"),
            source: wgpu::ShaderSource::Wgsl(TOON_WGSL.into()),
        });
        let shadow_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shadow-25d-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_25D_WGSL.into()),
        });
        let shadow_depth_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shadow-depth-wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_DEPTH_WGSL.into()),
        });

        let shadow_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rig-shadow-frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let outline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("outline-pl"),
            bind_group_layouts: &[&frame_bgl, &object_bgl],
            push_constant_ranges: &[],
        });
        let shadow_depth_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow-depth-pl"),
            bind_group_layouts: &[&shadow_frame_bgl, &object_bgl, &tex_bgl],
            push_constant_ranges: &[],
        });
        let make_shadow_depth_pipeline = |label: &str, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&shadow_depth_layout),
                vertex: wgpu::VertexState {
                    module: &shadow_depth_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shadow_depth_mod,
                    entry_point: Some("fs_main"),
                    targets: &[],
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
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 1.5,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let shadow_depth_pipeline =
            make_shadow_depth_pipeline("rig-shadow-depth-pipeline", Some(wgpu::Face::Back));
        let shadow_depth_nocull_pipeline =
            make_shadow_depth_pipeline("rig-shadow-depth-nocull-pipeline", None);
        let tex_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("toon-pl"),
            bind_group_layouts: &[&frame_bgl, &object_bgl, &tex_bgl],
            push_constant_ranges: &[],
        });

        let color_format = wgpu::TextureFormat::Rgba8Unorm;
        let depth_format = wgpu::TextureFormat::Depth32Float;

        let outline_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("outline-pipeline"),
            layout: Some(&outline_layout),
            vertex: wgpu::VertexState {
                module: &outline_mod,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &outline_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Front), // Inverted hull: draw backfaces only
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let toon_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("toon-pipeline"),
            layout: Some(&tex_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &toon_mod,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &toon_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let toon_nocull_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("toon-nocull-pipeline"),
                layout: Some(&tex_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &toon_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &toon_mod,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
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
                    format: depth_format,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: MSAA_SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            });

        let make_toon_blend_pipeline = |label: &str, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&tex_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &toon_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &toon_mod,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: MSAA_SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            })
        };
        let toon_blend_pipeline =
            make_toon_blend_pipeline("toon-blend-pipeline", Some(wgpu::Face::Back));
        let toon_blend_nocull_pipeline =
            make_toon_blend_pipeline("toon-blend-nocull-pipeline", None);

        let face_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("face-patch-pipeline"),
            layout: Some(&tex_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &toon_mod,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &toon_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let _kuwahara_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kuwahara-anisotropic-wgsl"),
            source: wgpu::ShaderSource::Wgsl(KUWAHARA_WGSL.into()),
        });

        let cutout_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cutout-25d-pipeline"),
            layout: Some(&tex_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &toon_mod,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &toon_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // Double-sided so mirror_x and rotating 2.5D puppet cards never vanish
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let shadow_25d_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow-25d-pipeline"),
            layout: Some(&tex_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shadow_mod,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shadow_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
                format: depth_format,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let sampler_legacy = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rig-linear-sampler-legacy"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: 0.0,
            anisotropy_clamp: 1,
            ..Default::default()
        });
        let sampler_v2 = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rig-aniso8-mipmap-sampler-v2"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let shadow_map_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-shadow-map-2048"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_map_view = shadow_map_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rig-shadow-cmp-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        // 1x1 white fallback texture for untextured draws
        let data_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rig-data-linear-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let (default_albedo_tex, default_albedo_view, _) = Self::create_texture_with_mips(
            &device,
            &queue,
            1,
            1,
            &[255, 255, 255, 255],
            TextureColorSpace::Srgb,
        );
        let (default_normal_tex, default_normal_view, _) = Self::create_texture_with_mips(
            &device,
            &queue,
            1,
            1,
            &[128, 128, 255, 255],
            TextureColorSpace::Linear,
        );
        let (default_orm_tex, default_orm_view, _) = Self::create_texture_with_mips(
            &device,
            &queue,
            1,
            1,
            &[255, 179, 0, 255],
            TextureColorSpace::Linear,
        );
        let (default_emissive_tex, default_emissive_view, _) = Self::create_texture_with_mips(
            &device,
            &queue,
            1,
            1,
            &[0, 0, 0, 255],
            TextureColorSpace::Srgb,
        );
        let (default_height_tex, default_height_view, _) = Self::create_texture_with_mips(
            &device,
            &queue,
            1,
            1,
            &[128, 128, 128, 255],
            TextureColorSpace::Linear,
        );
        let default_tex_bg_legacy = Self::create_material_bind_group(
            &device,
            &tex_bgl,
            &default_albedo_view,
            &sampler_legacy,
            &default_normal_view,
            &default_orm_view,
            &default_emissive_view,
            &default_height_view,
            &data_sampler,
        );
        let default_tex_bg_v2 = Self::create_material_bind_group(
            &device,
            &tex_bgl,
            &default_albedo_view,
            &sampler_v2,
            &default_normal_view,
            &default_orm_view,
            &default_emissive_view,
            &default_height_view,
            &data_sampler,
        );

        let gbuffer = crate::gbuffer_pass::GbufferPipeline::new(&device, &tex_bgl, &vertex_layout);

        Ok(Self {
            device,
            queue,
            adapter_summary,
            shadow_depth_pipeline,
            shadow_depth_nocull_pipeline,
            outline_pipeline,
            toon_pipeline,
            toon_nocull_pipeline,
            toon_blend_pipeline,
            toon_blend_nocull_pipeline,
            face_pipeline,
            cutout_pipeline,
            shadow_25d_pipeline,
            frame_bgl,
            shadow_frame_bgl,
            object_bgl,
            tex_bgl,
            sampler_legacy,
            sampler_v2,
            data_sampler,
            _shadow_map_tex: shadow_map_tex,
            shadow_map_view,
            shadow_sampler,
            _default_albedo_tex: default_albedo_tex,
            default_albedo_view,
            _default_normal_tex: default_normal_tex,
            default_normal_view,
            _default_orm_tex: default_orm_tex,
            default_orm_view,
            _default_emissive_tex: default_emissive_tex,
            default_emissive_view,
            _default_height_tex: default_height_tex,
            default_height_view,
            default_tex_bg_legacy,
            default_tex_bg_v2,
            meshes: HashMap::new(),
            textures: HashMap::new(),
            material_bgs: HashMap::new(),
            targets: None,
            gbuffer,
            painterly_strength: 0.0,
            render_profile: RenderProfile::Legacy,
            npr_v3_settings: None,
        })
    }

    pub fn adapter_summary(&self) -> &str {
        &self.adapter_summary
    }

    /// Sets the render profile (`Legacy` for bit-exact G7 compatibility, `NprV2` for sRGB + Filmic +
    /// mipmap/aniso8x + 2048 PCF directional shadows).
    pub fn set_render_profile(&mut self, profile: RenderProfile) {
        self.render_profile = profile;
    }

    /// Sets opt-in painterly NPR shader & variable-width sketchy ink strength in `[0.0, 1.0]`.
    /// Default `0.0` preserves bit-exact G7 cel-shading compatibility.
    pub fn render_profile(&self) -> RenderProfile {
        self.render_profile
    }

    pub fn set_npr_v3_settings(&mut self, settings: Option<crate::schema::NprV3Settings>) {
        self.npr_v3_settings = settings;
    }

    pub fn set_painterly_strength(&mut self, strength: f32) {
        self.painterly_strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Applies film-level `render_profile` & `painterly_strength` settings with a caller-chosen
    /// fallback (`NprV2` for production preview/render/qa, `Legacy` for G7 unit invariance).
    pub fn apply_spec_render_settings(
        &mut self,
        render_profile: Option<&str>,
        painterly_strength: Option<f32>,
        default_profile: RenderProfile,
    ) {
        let profile = match render_profile.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => match s.to_ascii_lowercase().as_str() {
                "legacy" => RenderProfile::Legacy,
                "npr_v2" | "nprv2" | "v2" => RenderProfile::NprV2,
                "npr_v3" | "nprv3" | "v3" => RenderProfile::NprV3,
                _ => default_profile,
            },
            None => default_profile,
        };
        self.set_render_profile(profile);
        let default_painterly = if profile == RenderProfile::Legacy {
            0.0
        } else {
            0.22
        };
        self.set_painterly_strength(painterly_strength.unwrap_or(default_painterly));
    }

    pub fn has_mesh(&self, key: u64) -> bool {
        self.meshes.contains_key(&key)
    }

    pub fn upload_mesh(&mut self, key: u64, mesh: &MeshData) {
        let vbuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-vbuf"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let ibuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-ibuf"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let center = if mesh.vertices.is_empty() {
            Vec3::ZERO
        } else {
            let mut mn = Vec3::splat(f32::INFINITY);
            let mut mx = Vec3::splat(f32::NEG_INFINITY);
            for v in &mesh.vertices {
                let p = Vec3::from_array(v.pos);
                mn = mn.min(p);
                mx = mx.max(p);
            }
            if mn.is_finite() && mx.is_finite() {
                (mn + mx) * 0.5
            } else {
                Vec3::ZERO
            }
        };
        self.meshes.insert(
            key,
            GpuMesh {
                vbuf,
                ibuf,
                index_count: mesh.indices.len() as u32,
                center,
            },
        );
    }

    pub fn has_texture(&self, key: u64) -> bool {
        self.textures.contains_key(&key)
    }

    pub fn texture_format(&self, key: u64) -> Option<wgpu::TextureFormat> {
        self.textures.get(&key).map(|t| t.format)
    }

    pub fn upload_rgba_texture(&mut self, key: u64, width: u32, height: u32, rgba: &[u8]) {
        self.upload_rgba_texture_with_space(key, width, height, rgba, TextureColorSpace::Srgb);
    }

    pub fn upload_rgba_texture_with_space(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) {
        let gpu_tex = Self::create_gpu_texture(
            &self.device,
            &self.queue,
            &self.tex_bgl,
            &self.sampler_legacy,
            &self.sampler_v2,
            &self.data_sampler,
            &self.default_normal_view,
            &self.default_orm_view,
            &self.default_emissive_view,
            &self.default_height_view,
            width,
            height,
            rgba,
            color_space,
        );
        self.textures.insert(key, gpu_tex);
        self.material_bgs.clear();
    }

    fn downsample_rgba_box(
        src: &[u8],
        sw: u32,
        sh: u32,
        color_space: TextureColorSpace,
    ) -> (u32, u32, Vec<u8>) {
        let dw = (sw / 2).max(1);
        let dh = (sh / 2).max(1);
        let mut dst = vec![0u8; (dw * dh * 4) as usize];
        let srgb_to_lin = |v: u8| -> f32 {
            let c = v as f32 / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let lin_to_srgb = |c: f32| -> u8 {
            let c = c.clamp(0.0, 1.0);
            let s = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        for y in 0..dh {
            let sy0 = (y * 2).min(sh - 1);
            let sy1 = (sy0 + 1).min(sh - 1);
            for x in 0..dw {
                let sx0 = (x * 2).min(sw - 1);
                let sx1 = (sx0 + 1).min(sw - 1);
                let idx = [
                    ((sy0 * sw + sx0) * 4) as usize,
                    ((sy0 * sw + sx1) * 4) as usize,
                    ((sy1 * sw + sx0) * 4) as usize,
                    ((sy1 * sw + sx1) * 4) as usize,
                ];
                let di = ((y * dw + x) * 4) as usize;
                match color_space {
                    TextureColorSpace::Srgb => {
                        for c in 0..3 {
                            let avg = idx.iter().map(|&i| srgb_to_lin(src[i + c])).sum::<f32>() * 0.25;
                            dst[di + c] = lin_to_srgb(avg);
                        }
                        let a_sum: u32 = idx.iter().map(|&i| src[i + 3] as u32).sum();
                        dst[di + 3] = ((a_sum + 2) / 4) as u8;
                    }
                    TextureColorSpace::Linear => {
                        for c in 0..4 {
                            let sum: u32 = idx.iter().map(|&i| src[i + c] as u32).sum();
                            dst[di + c] = ((sum + 2) / 4) as u8;
                        }
                    }
                    TextureColorSpace::Normal => {
                        let mut nx = 0.0f32;
                        let mut ny = 0.0f32;
                        let mut nz = 0.0f32;
                        for &i in &idx {
                            nx += src[i] as f32 / 255.0 * 2.0 - 1.0;
                            ny += src[i + 1] as f32 / 255.0 * 2.0 - 1.0;
                            nz += src[i + 2] as f32 / 255.0 * 2.0 - 1.0;
                        }
                        let len = (nx * nx + ny * ny + nz * nz).sqrt();
                        let (ux, uy, uz) = if len > 1e-4 {
                            (nx / len, ny / len, nz / len)
                        } else {
                            (0.0, 0.0, 1.0)
                        };
                        dst[di] = ((ux * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        dst[di + 1] = ((uy * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        dst[di + 2] = ((uz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                        let a_sum: u32 = idx.iter().map(|&i| src[i + 3] as u32).sum();
                        dst[di + 3] = ((a_sum + 2) / 4) as u8;
                    }
                }
            }
        }
        (dw, dh, dst)
    }

    fn create_texture_with_mips(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureFormat) {
        let w = width.max(1);
        let h = height.max(1);
        let mip_levels = (w.max(h) as f32).log2().floor() as u32 + 1;
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let format = match color_space {
            TextureColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            TextureColorSpace::Linear | TextureColorSpace::Normal => wgpu::TextureFormat::Rgba8Unorm,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-rgba-tex"),
            size,
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let mut cur_w = w;
        let mut cur_h = h;
        let mut cur_data = rgba.to_vec();
        for level in 0..mip_levels {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &cur_data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * cur_w),
                    rows_per_image: Some(cur_h),
                },
                wgpu::Extent3d {
                    width: cur_w,
                    height: cur_h,
                    depth_or_array_layers: 1,
                },
            );
            if level + 1 < mip_levels {
                let (nw, nh, next_data) =
                    Self::downsample_rgba_box(&cur_data, cur_w, cur_h, color_space);
                cur_w = nw;
                cur_h = nh;
                cur_data = next_data;
            }
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view, format)
    }

    #[allow(clippy::too_many_arguments)]
    fn create_material_bind_group(
        device: &wgpu::Device,
        tex_bgl: &wgpu::BindGroupLayout,
        albedo_view: &wgpu::TextureView,
        albedo_sampler: &wgpu::Sampler,
        normal_view: &wgpu::TextureView,
        orm_view: &wgpu::TextureView,
        emissive_view: &wgpu::TextureView,
        height_view: &wgpu::TextureView,
        data_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-mat-bg"),
            layout: tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(albedo_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(orm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(emissive_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(data_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(height_view),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn create_gpu_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tex_bgl: &wgpu::BindGroupLayout,
        sampler_legacy: &wgpu::Sampler,
        sampler_v2: &wgpu::Sampler,
        data_sampler: &wgpu::Sampler,
        default_normal_view: &wgpu::TextureView,
        default_orm_view: &wgpu::TextureView,
        default_emissive_view: &wgpu::TextureView,
        default_height_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        rgba: &[u8],
        color_space: TextureColorSpace,
    ) -> GpuTexture {
        let (texture, view, format) =
            Self::create_texture_with_mips(device, queue, width, height, rgba, color_space);
        let bind_group_legacy = Self::create_material_bind_group(
            device,
            tex_bgl,
            &view,
            sampler_legacy,
            default_normal_view,
            default_orm_view,
            default_emissive_view,
            default_height_view,
            data_sampler,
        );
        let bind_group_v2 = Self::create_material_bind_group(
            device,
            tex_bgl,
            &view,
            sampler_v2,
            default_normal_view,
            default_orm_view,
            default_emissive_view,
            default_height_view,
            data_sampler,
        );
        GpuTexture {
            _texture: texture,
            view,
            format,
            bind_group_legacy,
            bind_group_v2,
        }
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        if let Some(ref t) = self.targets {
            if t.width == width && t.height == height {
                return;
            }
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let msaa_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-msaa-color"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let resolve_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-resolve-color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rig-depth"),
            size,
            mip_level_count: 1,
            sample_count: MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = ((unpadded + align - 1) / align) * align;
        let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rig-readback-buf"),
            size: (padded_bytes_per_row as u64) * (height as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.targets = Some(RenderTargets {
            width,
            height,
            msaa_view: msaa_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_view: resolve_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            resolve_tex,
            depth_view: depth_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            readback_buf,
            padded_bytes_per_row,
        });
    }

    /// Renders `items` into a tightly packed `width * height * 4` RGBA8 byte vector.
    pub fn render_frame_rgba(
        &mut self,
        width: u32,
        height: u32,
        clear_color: [f32; 4],
        light_dir: Vec3,
        camera: &Camera3D,
        items: &[DrawItem],
    ) -> Result<Vec<u8>, String> {
        let width = width.max(16);
        let height = height.max(16);

        let is_v2 = self.render_profile == RenderProfile::NprV2;
        if self.render_profile != RenderProfile::NprV3 {
            self.ensure_targets(width, height);
        }
        let use_v2_samplers = self.render_profile != RenderProfile::Legacy;
        for item in items {
            if item.normal_texture_key.is_some()
                || item.orm_texture_key.is_some()
                || item.emissive_texture_key.is_some()
                || item.height_texture_key.is_some()
            {
                let key = (
                    item.texture_key,
                    item.normal_texture_key,
                    item.orm_texture_key,
                    item.emissive_texture_key,
                    item.height_texture_key,
                    use_v2_samplers,
                );
                if !self.material_bgs.contains_key(&key) {
                    let a_view = item
                        .texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_albedo_view);
                    let n_view = item
                        .normal_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_normal_view);
                    let o_view = item
                        .orm_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_orm_view);
                    let e_view = item
                        .emissive_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_emissive_view);
                    let h_view = item
                        .height_texture_key
                        .and_then(|k| self.textures.get(&k))
                        .map(|t| &t.view)
                        .unwrap_or(&self.default_height_view);
                    let a_samp = if use_v2_samplers {
                        &self.sampler_v2
                    } else {
                        &self.sampler_legacy
                    };
                    let bg = Self::create_material_bind_group(
                        &self.device,
                        &self.tex_bgl,
                        a_view,
                        a_samp,
                        n_view,
                        o_view,
                        e_view,
                        h_view,
                        &self.data_sampler,
                    );
                    self.material_bgs.insert(key, bg);
                }
            }
        }

        let item_bgs: Vec<&wgpu::BindGroup> = items
            .iter()
            .map(|item| {
                if item.normal_texture_key.is_some()
                    || item.orm_texture_key.is_some()
                    || item.emissive_texture_key.is_some()
                    || item.height_texture_key.is_some()
                {
                    let key = (
                        item.texture_key,
                        item.normal_texture_key,
                        item.orm_texture_key,
                        item.emissive_texture_key,
                        item.height_texture_key,
                        use_v2_samplers,
                    );
                    if let Some(bg) = self.material_bgs.get(&key) {
                        return bg;
                    }
                }
                item.texture_key
                    .and_then(|k| self.textures.get(&k))
                    .map(|t| {
                        if use_v2_samplers {
                            &t.bind_group_v2
                        } else {
                            &t.bind_group_legacy
                        }
                    })
                    .unwrap_or(if use_v2_samplers {
                        &self.default_tex_bg_v2
                    } else {
                        &self.default_tex_bg_legacy
                    })
            })
            .collect();

        let l_norm = light_dir.normalize_or_zero();
        let l_dir = if l_norm.length_squared() > 1e-6 {
            l_norm
        } else {
            Vec3::new(0.5, 0.8, 0.5).normalize()
        };
        let shadow_eye = camera.target + l_dir * 6.5;
        let shadow_up = if l_dir.y.abs() > 0.96 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let light_view = Mat4::look_at_rh(shadow_eye, camera.target, shadow_up);
        let light_proj = Mat4::orthographic_rh(-2.6, 2.6, -2.6, 2.6, 0.2, 16.0);
        let light_vp = light_proj * light_view;

        if self.render_profile == RenderProfile::NprV3 {
            let aspect = width as f32 / height as f32;
            let frame_u = FrameUniform {
                view_proj: camera.view_proj(aspect).to_cols_array_2d(),
                camera_pos: [camera.eye.x, camera.eye.y, camera.eye.z, 2.0],
                light_dir: [l_dir.x, l_dir.y, l_dir.z, self.painterly_strength],
                fog_color: clear_color,
                light_view_proj: light_vp.to_cols_array_2d(),
            };
            let frame_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("rig-shadow-frame-ubuf"),
                    contents: bytemuck::bytes_of(&frame_u),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let shadow_frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rig-shadow-frame-bg"),
                layout: &self.shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                }],
            });
            return self.gbuffer.render_nprv3(
                &self.device,
                &self.queue,
                &self.shadow_depth_pipeline,
                &self.shadow_depth_nocull_pipeline,
                &shadow_frame_bg,
                &self.shadow_map_view,
                &self.shadow_sampler,
                &self.default_tex_bg_v2,
                &self.meshes,
                &item_bgs,
                width,
                height,
                clear_color,
                l_dir,
                self.painterly_strength,
                camera,
                light_vp,
                self.npr_v3_settings.as_ref(),
                items,
            );
        }

        let aspect = width as f32 / height as f32;
        let frame_u = FrameUniform {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            camera_pos: [
                camera.eye.x,
                camera.eye.y,
                camera.eye.z,
                if is_v2 { 2.0 } else { 1.0 },
            ],
            light_dir: [l_dir.x, l_dir.y, l_dir.z, self.painterly_strength],
            fog_color: clear_color,
            light_view_proj: light_vp.to_cols_array_2d(),
        };
        let frame_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-frame-ubuf"),
                contents: bytemuck::bytes_of(&frame_u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-frame-bg"),
            layout: &self.frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                },
            ],
        });

        let shadow_frame_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-shadow-frame-bg"),
            layout: &self.shadow_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            }],
        });

        let align = self
            .device
            .limits()
            .min_uniform_buffer_offset_alignment
            .max(256) as usize;
        let obj_size = std::mem::size_of::<ObjectUniform>();
        let stride = ((obj_size + align - 1) / align) * align;
        let total_items = items.len().max(1);
        let mut obj_bytes = vec![0u8; total_items * stride];
        for (i, item) in items.iter().enumerate() {
            let use_tex =
                if matches!(item.kind, DrawKind::CutoutPart(_)) && item.texture_key.is_some() {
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
            let has_n = if item.normal_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_o = if item.orm_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_e = if item.emissive_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let has_h = if item.height_texture_key.is_some() {
                1.0
            } else {
                0.0
            };
            let u = ObjectUniform {
                model: item.model.to_cols_array_2d(),
                base_color: item.base_color,
                shadow_color: item.shadow_color,
                outline_color: item.outline_color,
                params: [
                    item.outline_width,
                    item.rim_strength,
                    use_tex,
                    item.fog_strength,
                ],
                rim_color: item.rim_color,
                mtoon_params: item.mtoon_params,
                uv_transform: item.uv_transform,
                material_flags: [has_n, item.normal_scale, item.ao_strength, has_o],
                emissive_factor: [
                    item.emissive_factor[0],
                    item.emissive_factor[1],
                    item.emissive_factor[2],
                    has_e,
                ],
                extra_material: [
                    has_h,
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
            };
            let start = i * stride;
            obj_bytes[start..start + obj_size].copy_from_slice(bytemuck::bytes_of(&u));
        }
        let obj_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rig-obj-ubuf"),
                contents: &obj_bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let obj_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rig-obj-bg"),
            layout: &self.object_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &obj_buf,
                    offset: 0,
                    size: std::num::NonZeroU64::new(obj_size as u64),
                }),
            }],
        });

        let targets = self
            .targets
            .as_ref()
            .ok_or_else(|| "Render targets not initialized".to_string())?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rig-encoder"),
            });

        // Pass 0 (NprV2 only): Render 2048x2048 directional shadow map for opaque solids
        if is_v2 {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rig-shadow-depth-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_map_view,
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
                    &self.shadow_depth_nocull_pipeline
                } else {
                    &self.shadow_depth_pipeline
                });
                spass.set_bind_group(0, &shadow_frame_bg, &[]);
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
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        spass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        spass.set_bind_group(2, item_bgs[i], &[]);
                        spass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        spass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        spass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        let default_tbg = if is_v2 {
            &self.default_tex_bg_v2
        } else {
            &self.default_tex_bg_legacy
        };

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rig-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa_view,
                    resolve_target: Some(&targets.resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_color[0] as f64,
                            g: clear_color[1] as f64,
                            b: clear_color[2] as f64,
                            a: clear_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // 1. 2.5D Backdrop cards first (far background)
            rpass.set_pipeline(&self.shadow_25d_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::Backdrop25d {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 2. Opaque Toon & MToon Anime textured solids (with & without outlines)
            for ds in [false, true] {
                rpass.set_pipeline(if ds {
                    &self.toon_nocull_pipeline
                } else {
                    &self.toon_pipeline
                });
                rpass.set_bind_group(0, &frame_bg, &[]);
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
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        let tbg = item_bgs[i];
                        rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        rpass.set_bind_group(2, tbg, &[]);
                        rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }

            // 3. Inverted-hull ink outlines on Toon & MToon solids
            rpass.set_pipeline(&self.outline_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.alpha_blend
                    || !matches!(item.kind, DrawKind::Toon | DrawKind::MToon)
                    || item.outline_width <= 0.0002
                {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 4. Soft radial contact shadows on floor
            rpass.set_pipeline(&self.shadow_25d_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::ContactShadow {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, default_tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 5. Curved 2D face patches alpha-blended onto 3D heads
            rpass.set_pipeline(&self.face_pipeline);
            rpass.set_bind_group(0, &frame_bg, &[]);
            for (i, item) in items.iter().enumerate() {
                if item.kind != DrawKind::FacePatch {
                    continue;
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 5b. Alpha-blended Toon / MToon meshes sorted back-to-front relative to camera (F-14)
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
                    let gm = self.meshes.get(&item.mesh_key)?;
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
                    rpass.set_pipeline(if item.double_sided {
                        &self.toon_blend_nocull_pipeline
                    } else {
                        &self.toon_blend_pipeline
                    });
                    rpass.set_bind_group(0, &frame_bg, &[]);
                    active_ds = Some(item.double_sided);
                }
                if let Some(gm) = self.meshes.get(&item.mesh_key) {
                    let tbg = item_bgs[i];
                    rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                    rpass.set_bind_group(2, tbg, &[]);
                    rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                    rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                }
            }

            // 6. Double-sided 2.5D Cut-Out Puppet layers (GreasePencil-style z_order + back-to-front sort)
            let mut cutout_indices: Vec<(usize, i32, f32)> = items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if let DrawKind::CutoutPart(z_order) = item.kind {
                        let dist2 = item.model.w_axis.truncate().distance_squared(camera.eye);
                        Some((i, z_order, dist2))
                    } else {
                        None
                    }
                })
                .collect();
            if !cutout_indices.is_empty() {
                cutout_indices.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
                rpass.set_pipeline(&self.cutout_pipeline);
                rpass.set_bind_group(0, &frame_bg, &[]);
                for (i, _, _) in cutout_indices {
                    let item = &items[i];
                    if let Some(gm) = self.meshes.get(&item.mesh_key) {
                        let tbg = item_bgs[i];
                        rpass.set_bind_group(1, &obj_bg, &[(i * stride) as u32]);
                        rpass.set_bind_group(2, tbg, &[]);
                        rpass.set_vertex_buffer(0, gm.vbuf.slice(..));
                        rpass.set_index_buffer(gm.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..gm.index_count, 0, 0..1);
                    }
                }
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.resolve_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = targets.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("GPU readback channel error: {}", e))?
            .map_err(|e| format!("GPU readback map failed: {:?}", e))?;

        let mapped = slice.get_mapped_range();
        let row_bytes = (width * 4) as usize;
        let padded = targets.padded_bytes_per_row as usize;
        let mut rgba = vec![0u8; row_bytes * height as usize];
        for y in 0..height as usize {
            let src = &mapped[y * padded..y * padded + row_bytes];
            rgba[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(src);
        }
        drop(mapped);
        targets.readback_buf.unmap();
        Ok(rgba)
    }
}
