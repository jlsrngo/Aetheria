//! Zero-dependency Scene Loaders (`.glb`, `.obj`, `.stl`, `.usda`) with first-class Forma & Hullyeah interop:
//! - glTF 2.0 `.glb`: full PBR + KHR extensions (`ior`, `transmission`, `volume`, `clearcoat`, `specular`,
//!   `emissive_strength`, `sheen`, `anisotropy`, `iridescence`, `unlit`, `texture_transform`, `lights_punctual`),
//!   embedded PNG texture decoding, vertex `TANGENT` (Hullyeah normal maps), auto-flagging `UCX_*` collision hulls
//!   & `*_LOD1`/`*_LOD2` LOD meshes, Y-up -> Z-up transform.
//! - Wavefront `.obj`, Binary & ASCII `.stl`, Minimal OpenUSD `.usda`.

mod dispatch;
mod gltf;
mod json;
mod names;
mod obj;
mod stl;
mod usda;

pub use dispatch::{decode_image_rgba, load_scene_bytes, load_scene_path};
pub use gltf::load_glb;
pub use json::{parse_json, JVal};
pub use names::{detect_lod_level, is_collision_hull_name};
pub use obj::load_obj;
pub use stl::load_stl;
pub use usda::load_usda;

pub(crate) use gltf::load_glb_file;
