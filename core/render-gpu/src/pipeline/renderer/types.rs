//! Shader sources, GPU uniform/data-model types, and the `RigRenderer` state.
use super::prelude::*;

pub const OUTLINE_WGSL: &str = include_str!("../../shaders/outline.wgsl");
pub const TOON_WGSL: &str = include_str!("../../shaders/toon.wgsl");
pub const SHADOW_25D_WGSL: &str = include_str!("../../shaders/shadow_25d.wgsl");
pub const SHADOW_DEPTH_WGSL: &str = include_str!("../../shaders/shadow_depth.wgsl");

pub(crate) const MSAA_SAMPLES: u32 = 4;
pub(crate) const SHADOW_MAP_SIZE: u32 = 2048;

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
pub(crate) struct FrameUniform {
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) camera_pos: [f32; 4],
    pub(crate) light_dir: [f32; 4],
    pub(crate) fog_color: [f32; 4],
    pub(crate) light_view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct ObjectUniform {
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) base_color: [f32; 4],
    pub(crate) shadow_color: [f32; 4],
    pub(crate) outline_color: [f32; 4],
    pub(crate) params: [f32; 4],
    pub(crate) rim_color: [f32; 4],
    pub(crate) mtoon_params: [f32; 4],
    pub(crate) uv_transform: [f32; 4],
    /// `[has_normal, normal_scale, ao_strength, has_orm]`
    pub(crate) material_flags: [f32; 4],
    /// `[er, eg, eb, has_emissive]`
    pub(crate) emissive_factor: [f32; 4],
    /// `[has_height, height_scale, alpha_cutoff, surface_mode]`
    pub(crate) extra_material: [f32; 4],
    /// `[roughness_factor, metallic_factor, alpha_blend_flag, has_scalar_pbr]`
    pub(crate) pbr_factors: [f32; 4],
    /// `[hx, hy, hz, active]` world-space head forward direction for 3D face SDF.
    pub(crate) head_forward: [f32; 4],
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

pub(crate) struct GpuTexture {
    pub(crate) _texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) bind_group_legacy: wgpu::BindGroup,
    pub(crate) bind_group_v2: wgpu::BindGroup,
}

pub(crate) struct RenderTargets {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) msaa_view: wgpu::TextureView,
    pub(crate) resolve_tex: wgpu::Texture,
    pub(crate) resolve_view: wgpu::TextureView,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) readback_buf: wgpu::Buffer,
    pub(crate) padded_bytes_per_row: u32,
}

pub struct RigRenderer {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) adapter_summary: String,
    pub(crate) shadow_depth_pipeline: wgpu::RenderPipeline,
    pub(crate) shadow_depth_nocull_pipeline: wgpu::RenderPipeline,
    pub(crate) outline_pipeline: wgpu::RenderPipeline,
    pub(crate) toon_pipeline: wgpu::RenderPipeline,
    pub(crate) toon_nocull_pipeline: wgpu::RenderPipeline,
    pub(crate) toon_blend_pipeline: wgpu::RenderPipeline,
    pub(crate) toon_blend_nocull_pipeline: wgpu::RenderPipeline,
    pub(crate) face_pipeline: wgpu::RenderPipeline,
    pub(crate) cutout_pipeline: wgpu::RenderPipeline,
    pub(crate) shadow_25d_pipeline: wgpu::RenderPipeline,
    pub(crate) frame_bgl: wgpu::BindGroupLayout,
    pub(crate) shadow_frame_bgl: wgpu::BindGroupLayout,
    pub(crate) object_bgl: wgpu::BindGroupLayout,
    pub(crate) tex_bgl: wgpu::BindGroupLayout,
    pub(crate) sampler_legacy: wgpu::Sampler,
    pub(crate) sampler_v2: wgpu::Sampler,
    pub(crate) data_sampler: wgpu::Sampler,
    pub(crate) _shadow_map_tex: wgpu::Texture,
    pub(crate) shadow_map_view: wgpu::TextureView,
    pub(crate) shadow_sampler: wgpu::Sampler,
    pub(crate) _default_albedo_tex: wgpu::Texture,
    pub(crate) default_albedo_view: wgpu::TextureView,
    pub(crate) _default_normal_tex: wgpu::Texture,
    pub(crate) default_normal_view: wgpu::TextureView,
    pub(crate) _default_orm_tex: wgpu::Texture,
    pub(crate) default_orm_view: wgpu::TextureView,
    pub(crate) _default_emissive_tex: wgpu::Texture,
    pub(crate) default_emissive_view: wgpu::TextureView,
    pub(crate) _default_height_tex: wgpu::Texture,
    pub(crate) default_height_view: wgpu::TextureView,
    pub(crate) default_tex_bg_legacy: wgpu::BindGroup,
    pub(crate) default_tex_bg_v2: wgpu::BindGroup,
    pub(crate) meshes: HashMap<u64, GpuMesh>,
    pub(crate) textures: HashMap<u64, GpuTexture>,
    pub(crate) material_bgs: HashMap<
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
    pub(crate) targets: Option<RenderTargets>,
    pub(crate) gbuffer: crate::gbuffer_pass::GbufferPipeline,
    pub(crate) compiled_wgsl_materials: HashMap<String, wgpu::ShaderModule>,
    pub(crate) painterly_strength: f32,
    pub(crate) render_profile: RenderProfile,
    pub(crate) npr_v3_settings: Option<crate::schema::NprV3Settings>,
}
