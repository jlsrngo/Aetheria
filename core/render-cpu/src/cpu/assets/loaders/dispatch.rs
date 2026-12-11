//! Image decoding and extension-based scene dispatch.
use crate::cpu::encode::decode_png_rgba;
use crate::cpu::jpeg::decode_jpeg_rgba;
use crate::ir::Scene;

use super::gltf::{load_glb, load_glb_file, load_gltf_bytes};
use super::obj::load_obj;
use super::stl::load_stl;
use super::usda::load_usda;

/// Auto-detect and decode PNG or baseline JPEG bytes into `(width, height, rgba8)`.
pub fn decode_image_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        decode_png_rgba(bytes)
    } else if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        decode_jpeg_rgba(bytes)
    } else {
        Err("image: unsupported format (expected PNG or baseline JPEG)".into())
    }
}

/// Dispatch loader by extension (`.glb`, `.gltf`, `.obj`, `.stl`, `.usda`, `.blend`).
pub fn load_scene_bytes(
    scene: &mut Scene,
    bytes: &[u8],
    ext: &str,
    alias: &str,
) -> Result<Vec<usize>, String> {
    if scene.meshes.is_empty() && scene.objects.is_empty() && scene.textures.is_empty() {
        let mut fresh = Scene::default();
        let objects = decode_scene_bytes(&mut fresh, bytes, ext, alias)?;
        fresh.env = scene.env.clone();
        *scene = fresh;
        return Ok(objects);
    }
    let mut candidate = scene.clone();
    let objects = decode_scene_bytes(&mut candidate, bytes, ext, alias)?;
    *scene = candidate;
    Ok(objects)
}

fn decode_scene_bytes(
    scene: &mut Scene,
    bytes: &[u8],
    ext: &str,
    alias: &str,
) -> Result<Vec<usize>, String> {
    match ext.to_ascii_lowercase().as_str() {
        "glb" => load_glb(scene, bytes, alias),
        "gltf" => {
            if bytes.starts_with(b"glTF") {
                load_glb(scene, bytes, alias)
            } else {
                load_gltf_bytes(scene, bytes, None, alias)
            }
        }
        "obj" => load_obj(scene, bytes, alias),
        "stl" => load_stl(scene, bytes, alias),
        "usda" => load_usda(scene, bytes, alias),
        "blend" => crate::cpu::blend::load_blend_sdna(scene, bytes, alias),
        other => Err(format!(
            "unsupported format '.{other}' (expected .glb, .gltf, .obj, .stl, .usda, .blend)"
        )),
    }
}

/// Load a scene from a filesystem path (streams `.glb` chunks directly from disk without buffering the
/// entire file in RAM; supports `.gltf` with external `.bin`/`.jpg`/`.png` resources!).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_scene_path(
    scene: &mut Scene,
    path: &std::path::Path,
    alias: &str,
) -> Result<Vec<usize>, String> {
    if scene.meshes.is_empty() && scene.objects.is_empty() && scene.textures.is_empty() {
        let mut fresh = Scene::default();
        fresh.env = scene.env.clone();
        let objects = decode_scene_path(&mut fresh, path, alias)?;
        *scene = fresh;
        return Ok(objects);
    }
    let mut candidate = scene.clone();
    let objects = decode_scene_path(&mut candidate, path, alias)?;
    *scene = candidate;
    Ok(objects)
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_scene_path(
    scene: &mut Scene,
    path: &std::path::Path,
    alias: &str,
) -> Result<Vec<usize>, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("glb")
        .to_ascii_lowercase();
    if ext == "blend" && crate::cpu::blender_bridge::available() {
        return crate::cpu::blender_bridge::load(scene, path, alias);
    }
    if ext == "glb" {
        return load_glb_file(scene, path, alias);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
    if ext == "gltf" && !bytes.starts_with(b"glTF") {
        load_gltf_bytes(scene, &bytes, path.parent(), alias)
    } else {
        decode_scene_bytes(scene, &bytes, &ext, alias)
    }
}
