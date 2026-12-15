//! WGSL sources, uniform layouts, and G-buffer render targets.
use super::prelude::*;

pub const TOON_GBUFFER_WGSL: &str = include_str!("../../shaders/toon_gbuffer.wgsl");
pub const GBUFFER_OUTLINE_WGSL: &str = include_str!("../../shaders/gbuffer_outline.wgsl");
pub const MEDOID_RESOLVE_WGSL: &str = include_str!("../../shaders/medoid_resolve.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct GbLightUniform {
    pub(crate) pos_kind: [f32; 4],
    pub(crate) dir_range: [f32; 4],
    pub(crate) color_intensity: [f32; 4],
    pub(crate) spot_params: [f32; 4],
    /// K-REN12: x = size_x (rect width / disk radius), y = size_y, z,w unused.
    pub(crate) area_params: [f32; 4],
    /// K-REN12 area up vector (xyz), w unused.
    pub(crate) area_up: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct GbFrameUniform {
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) view: [[f32; 4]; 4],
    pub(crate) camera_pos: [f32; 4],
    pub(crate) light_dir: [f32; 4],
    pub(crate) fog_color: [f32; 4],
    pub(crate) light_view_proj: [[f32; 4]; 4],
    pub(crate) scene_params: [f32; 4],
    pub(crate) light_meta: [f32; 4],
    pub(crate) ibl_params: [f32; 4],
    // x = csm_enabled (>0.5), y,z,w = cascade split distances (meters)
    pub(crate) csm_meta: [f32; 4],
    pub(crate) clip_plane: [f32; 4],
    pub(crate) probe_meta: [f32; 4],
    pub(crate) probe_sh: [[f32; 4]; 9],
    pub(crate) extra_lights: [GbLightUniform; 8],
    pub(crate) csm_view_projs: [[[f32; 4]; 4]; 3],
    pub(crate) extra_light_shadow_vps: [[[f32; 4]; 4]; 5],
    /// K-REN14: x = sphere probe count (0 = single-probe path), yzw unused.
    pub(crate) probe_vol_meta: [f32; 4],
    /// K-REN14 probe centres (xyz) + intensity (w), max 4.
    pub(crate) probe_points: [[f32; 4]; 4],
    /// K-REN14 per-probe SH9 coefficients (4 probes × 9).
    pub(crate) probe_coeffs: [[f32; 4]; 36],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct GbObjectUniform {
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) base_color: [f32; 4],
    pub(crate) shadow_color: [f32; 4],
    pub(crate) outline_color: [f32; 4],
    pub(crate) params: [f32; 4],
    pub(crate) rim_color: [f32; 4],
    pub(crate) mtoon_params: [f32; 4],
    pub(crate) uv_transform: [f32; 4],
    pub(crate) material_flags: [f32; 4],
    pub(crate) emissive_factor: [f32; 4],
    pub(crate) extra_material: [f32; 4],
    pub(crate) pbr_factors: [f32; 4],
    pub(crate) head_forward: [f32; 4],
    pub(crate) id_info: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct OutlineUniform {
    pub(crate) dims: [f32; 4],
    pub(crate) params: [f32; 4],
    pub(crate) ink_color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct ResolveUniform {
    pub(crate) dims: [f32; 4],
    pub(crate) post_params: [f32; 4],
    pub(crate) post_extra: [f32; 4],
    pub(crate) fx_meta: [f32; 4],
    pub(crate) planar_plane: [f32; 4],
    pub(crate) planar_opts: [f32; 4],
    pub(crate) vol_ext: [f32; 4],
    pub(crate) vol_albedo: [f32; 4],
    pub(crate) vol_emission: [f32; 4],
    pub(crate) vol_sun_dir: [f32; 4],
    pub(crate) camera_pos: [f32; 4],
    pub(crate) cam_forward: [f32; 4],
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) inv_view_proj: [[f32; 4]; 4],
    pub(crate) prev_view_proj: [[f32; 4]; 4],
    pub(crate) light_view_proj: [[f32; 4]; 4],
    pub(crate) inv_view: [[f32; 4]; 4],
    /// K-REN18: x = physical-mode flag, y = focal_px (proj scale), z = blades, w = rotation.
    pub(crate) dof_extra: [f32; 4],
    /// K-REN15: x = start_distance_m, y = steps, z = exponential-steps flag, w = unused.
    pub(crate) froxel_extra: [f32; 4],
    /// K-REN16: x = sss_strength, y = sss_radius_px, z = unused, w = unused.
    pub(crate) sss_extra: [f32; 4],
    /// K-REN13: x = fast-GI rings (1..=4), yzw unused.
    pub(crate) ssgi_extra: [f32; 4],
}

pub(crate) struct GbufferTargets {
    pub(crate) out_w: u32,
    pub(crate) out_h: u32,
    pub(crate) ssaa_scale: u32,
    pub(crate) ssaa_h: u32,
    pub(crate) shaded_view: wgpu::TextureView,
    pub(crate) normal_view: wgpu::TextureView,
    pub(crate) albedo_view: wgpu::TextureView,
    pub(crate) object_id_view: wgpu::TextureView,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) outlined_view: wgpu::TextureView,
    pub(crate) planar_refl_view: wgpu::TextureView,
    pub(crate) planar_refl_depth_view: wgpu::TextureView,
    pub(crate) final_tex: wgpu::Texture,
    pub(crate) final_view: wgpu::TextureView,
    // K-GP6: copy of the destination frame sampled by the GP composite.
    pub(crate) final_copy_tex: wgpu::Texture,
    pub(crate) final_copy_view: wgpu::TextureView,
    pub(crate) outline_bg: wgpu::BindGroup,
    pub(crate) outline_ubuf: wgpu::Buffer,
    pub(crate) resolve_ubuf: wgpu::Buffer,
    pub(crate) readback_buf: wgpu::Buffer,
    pub(crate) padded_bytes_per_row: u32,
    pub(crate) prev_view_proj: Option<Mat4>,
    // K-REN20 pass readback handles (textures kept for COPY_SRC readback).
    pub(crate) normal_tex: wgpu::Texture,
    pub(crate) albedo_tex: wgpu::Texture,
    pub(crate) object_id_tex: wgpu::Texture,
    pub(crate) last_scene_rad: f32,
    // K-REN17 TAA history (previous final frame).
    pub(crate) history_tex: wgpu::Texture,
    pub(crate) history_view: wgpu::TextureView,
    pub(crate) frame_index: u32,
    // K-GP7 GP accumulation + holdout revealage targets (output-res).
    // Texture handles are kept alive for their views.
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_tex: wgpu::Texture,
    pub(crate) gp_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) reveal_tex: wgpu::Texture,
    pub(crate) reveal_view: wgpu::TextureView,
    // K-GP7 pre-GP scene snapshot so per-layer holdouts restore the 3D scene
    // below GP without erasing layers drawn above.
    pub(crate) gp_scene_tex: wgpu::Texture,
    pub(crate) gp_scene_view: wgpu::TextureView,
    // K-GP28 3-pass SMAA intermediate targets at GP supersample resolution.
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_smaa_edge_tex: wgpu::Texture,
    pub(crate) gp_smaa_edge_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_smaa_weight_tex: wgpu::Texture,
    pub(crate) gp_smaa_weight_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_smaa_out_tex: wgpu::Texture,
    pub(crate) gp_smaa_out_view: wgpu::TextureView,
    // K-GP6 layer-mask target + per-mask scratch target (GP supersample size).
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) mask_tex: wgpu::Texture,
    pub(crate) mask_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) mask_tmp_tex: wgpu::Texture,
    pub(crate) mask_tmp_view: wgpu::TextureView,
    // K-GP16 image-space shader FX ping-pong targets (GP supersample size).
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_fx_ping_tex: wgpu::Texture,
    pub(crate) gp_fx_ping_view: wgpu::TextureView,
    #[expect(dead_code, reason = "Owns wgpu::Texture allocation backing its companion TextureView")]
    pub(crate) gp_fx_pong_tex: wgpu::Texture,
    pub(crate) gp_fx_pong_view: wgpu::TextureView,
    /// K-GP28 GP accumulation supersample scale (1 or 2).
    pub(crate) gp_scale: u32,
}

/// CPU-side EEVEE render passes read back after a frame (K-REN20), at output
/// resolution (SSAA buffers downsampled 2×2). `normalized_z` is view-space
/// depth normalized by `scene_rad` (multiply for forward depth in meters).
#[derive(Debug, Clone)]
pub struct GpuPassBuffers {
    pub width: u32,
    pub height: u32,
    /// View-space shading normals (from the normal-Z target xyz).
    pub normal: Vec<[f32; 3]>,
    /// Surface albedo RGBA8 (from the albedo G-buffer target).
    pub albedo: Vec<[u8; 4]>,
    /// Object/material instance id per pixel (0 = background).
    pub object_id: Vec<u32>,
    /// Normalized view depth (`normal.w`), in `[0, 1]`.
    pub normalized_z: Vec<f32>,
    pub scene_rad: f32,
}
