//! glTF 2.0 `.glb` / `.gltf` loader (PBR, KHR extensions, embedded textures).

mod core;
mod glb;

pub use glb::load_glb;

pub(crate) use glb::{load_glb_file, load_gltf_bytes};
