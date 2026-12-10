//! Aetheria Render — Pure GPU (`wgpu`) Renderer (`docs/RENDER.md`).
//!
//! Strictly consumes prepared GPU-ready data (`MeshData`, RGBA textures, `Camera3D`, `DrawItem`,
//! `NprV3Settings`) and outputs rendered RGBA8/PNG frames.
//!
//! Zero domain-kernel dependencies: does NOT depend on Sculta, Hullyeah, BoneDry, Jolteon,
//! Motion Core, Material Core, or glTF/VRM loaders.

pub mod camera;
pub mod gbuffer_pass;
pub mod mesh;
pub mod oklab;
pub mod render_settings;
pub mod renderer;

pub use camera::Camera3D;
pub use mesh::{compute_uv_tangents, MeshData, Vertex};
pub use render_settings::{
    derive_cel_shadow, parse_hex_rgba, parse_strict_hex_rgb, GpuExtraLight, GpuLightKind,
    NprV3Settings,
};
pub use render_settings as schema;
pub use renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace};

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
