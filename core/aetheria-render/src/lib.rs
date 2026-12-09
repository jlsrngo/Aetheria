//! Aetheria Render — Sole GPU (`wgpu`) Renderer, glTF/VRM Loader & Official 6-Engine Bridges.
//!
//! Responsibilities (`docs/RENDER.md` & `docs/RUNTIME-AUTHORITY.md`):
//! - GPU-facing `wgpu` toon / MToon / NprV2 / NprV3 renderer (`renderer`, `gbuffer_pass`, `mesh`, `camera`)
//! - Official engine bridges:
//!   - Sculta / Forma geometry (`parametric::forma_bridge`)
//!   - Hullyeah mesh conditioning (`parametric::hullyeah_bridge`)
//!   - BoneDry / Rig Core skinning & arbitrary-rig GLB export (`rig_core_bridge`)
//!   - Jolteon BVH4 spatial ray-picking & offline CPU OpenPBR oracle (`jolteon_bridge`)
//! - glTF 2.0 / VRM inspection (`gltf_model`, `vrm_extensions`, `vrm_spring`) and data-driven lookdev (`world_catalog`, `face_atlas`, `oklab`, `schema`)
//!
//! Zero legacy `RigScene` / `RigFilmSpec` 3D procedural animation or duplicate geometry/physics/IK solvers.

pub mod camera;
pub mod face_atlas;
pub mod gbuffer_pass;
pub mod gltf_model;
pub mod jolteon_bridge;
pub mod mesh;
pub mod oklab;
pub mod parametric;
pub mod renderer;
pub mod rig_core_bridge;
pub mod schema;
pub mod skeleton;
pub mod vrm_extensions;
pub mod vrm_spring;
pub mod world_catalog;

pub use camera::Camera3D;
pub use face_atlas::{FaceLook, FaceState, GlassesStyle, Viseme};
pub use gltf_model::LoadedGltfModel;
pub use mesh::{MeshData, Vertex};
pub use renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace};
pub use schema::{derive_cel_shadow, parse_hex_rgba, parse_strict_hex_rgb, NprV3Settings};
pub use skeleton::{BoneId, RigProportionsOverride};
pub use world_catalog::{
    resolve_style_pack, StyleFaceSpec, StylePackCatalog, StylePackSpec, STYLE_SCHEMA_V1,
};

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
