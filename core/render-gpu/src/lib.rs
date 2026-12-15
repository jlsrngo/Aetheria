//! Aetheria Render — Pure GPU (`wgpu`) Renderer (`docs/RENDER.md`).
//!
//! Strictly consumes prepared GPU-ready data (`MeshData`, RGBA textures, `Camera3D`, `DrawItem`,
//! `NprV3Settings`) and outputs rendered RGBA8/PNG frames.
//!
//! Zero domain-kernel dependencies: does NOT depend on Sculta, Hullyeah, Rigging,
//! Motion Core, Material Core, or glTF/VRM loaders.
//!
//! Grouped by concern: [`pipeline`] (renderers & settings), [`scene`] (camera/mesh data),
//! and [`color`] (Oklab math); WGSL sources live in `src/shaders/`. Every module is also
//! re-exported at the crate root so existing `render_gpu::<module>` paths stay stable.

pub mod color;
pub mod pipeline;
pub mod scene;

pub use color::oklab;
pub use pipeline::{
    compositor_pass, csm_shadows, curves, gbuffer_pass, gp_strokes, gsplat, light_probes,
    render_settings, renderer, sim_render, ssgi_ssr, volumetric, wavefront,
};
pub use sim_render::SimVolumeGrid;
pub use wavefront::{WavefrontRenderParams, WavefrontTriangle};
pub use curves::{polyline_segments, CurveSegmentData};
pub use gp_strokes::{
    gp_decode_aspect, gp_decode_hardness, gp_decode_miter_limit, gp_decode_uvrot,
    gp_hardness_mask, gp_light_array, gp_lights_from_settings, gp_perceptual_to_scene,
    gp_scene_to_perceptual, gp_segment_mask, gp_dot_segments,
    gp_fill_vertex_soup, gp_stroke_segments, gp_thickness_modulate, GpBlendMode, GpFillVertex,
    GpLight,
    GpPointInput, GpStrokeSegmentData, GP_FILL_WGSL, GP_FILL_HOLDOUT, GP_FILL_ORDER3D,
    GP_FILL_USE_LIGHTS, GP_STROKE_WGSL, GP_STROKE_ORDER3D, GP_STROKE_HOLDOUT,
    GP_STROKE_USE_LIGHTS,
};
pub use scene::{camera, mesh};

pub use camera::Camera3D;
pub use light_probes::{IrradianceProbeSh, PlanarReflectionDesc, SphereProbeDesc};
pub use mesh::{compute_uv_tangents, MeshData, Vertex};
pub use render_settings::{
    derive_cel_shadow, kelvin_gains, kelvin_to_rgb, parse_hex_rgba, parse_strict_hex_rgb,
    GpuExtraLight, GpuLightKind, NprV3Settings,
};
pub use render_settings as schema;
pub use gbuffer_pass::GpuPassBuffers;
pub use renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace};
pub use ssgi_ssr::SsgiSsrSettings;
pub use volumetric::GpuVolumeSettings;

/// Encodes an RGBA8 pixel buffer (`width * height * 4`) to PNG bytes.
pub fn encode_rgba_png(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut png_bytes: Vec<u8> = Vec::with_capacity((width * height) as usize);
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    let img = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Failed to wrap rendered RGBA frame".to_string())?;
    img.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {}", e))?;
    Ok(png_bytes)
}

/// Decodes any supported raster image (PNG, JPEG, WebP, etc.) into `(width, height, rgba8)`.
pub fn decode_rgba_image(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Image decode failed: {}", e))?
        .to_rgba8();
    let w = img.width();
    let h = img.height();
    Ok((w, h, img.into_raw()))
}
