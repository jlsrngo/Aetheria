
mod core;
mod glb;

pub use glb::load_glb;

pub(crate) use glb::{load_glb_file, load_gltf_bytes};
