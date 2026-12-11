//! Pure-Rust zero-dependency mesh import/export, interchange, and software preview rendering.

mod detect;
mod glb;
mod godot;
mod mujoco;
mod normals;
mod obj;
mod prelude;
mod preview;
mod stl;
mod strings;
mod textures;
mod urdf;
mod usd;

pub use detect::detect_mesh_format;
pub use glb::{export_glb, export_glb_quantized, export_glb_with_options, parse_glb};
pub use godot::export_godot_tscn;
pub use mujoco::export_mujoco_mjcf;
pub use obj::{export_obj, parse_obj};
pub use preview::{export_studio_png, export_svg_sheet, export_zebra_png};
pub use stl::{export_stl_binary, parse_stl};
pub use textures::{export_albedo_png, export_ao_png, export_normal_png, export_orm_png};
pub use urdf::export_urdf;
pub use usd::{export_usda, export_usdz};

pub(crate) use normals::baked_corner_normals;
pub(crate) use textures::encode_png;
