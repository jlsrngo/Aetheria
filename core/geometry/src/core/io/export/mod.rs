//! Native exporters: Binary glTF 2.0 (.glb), Wavefront (.obj), Binary (.stl),
//! 3MF (.3mf), faceted STEP (.step/.stp), and Blender (.blend via optional Blender CLI bridge).
mod blend;
mod color;
mod dispatch;
mod glb;
mod obj;
mod step;
mod stl;
mod three_mf;

pub use blend::{write_blend_from_glb_bytes, write_blend_with_unit};
pub use dispatch::{
    export_mesh, export_mesh_bytes, export_mesh_bytes_with_unit, export_mesh_with_unit,
};
pub use glb::{
    material_extensions_json, write_glb, write_glb_bytes, write_glb_bytes_with_unit,
    write_glb_with_unit, write_scene_glb_bytes, write_scene_glb_bytes_with_options,
    write_scene_glb_bytes_with_unit,
};
pub use obj::{write_obj, write_obj_bytes, write_obj_with_mtl_bytes, write_scene_obj_bytes};
pub use step::{
    write_scene_step_bytes_with_unit, write_step, write_step_bytes, write_step_bytes_with_unit,
    write_step_solid_bytes_with_unit, write_step_with_unit,
};
pub use stl::{write_stl_ascii, write_stl_ascii_bytes, write_stl_binary, write_stl_binary_bytes};
pub use three_mf::{
    write_3mf, write_3mf_bytes, write_3mf_bytes_with_unit, write_3mf_with_unit,
    write_scene_3mf_bytes_with_unit,
};

pub(crate) use color::{linear_rgba_to_srgb, linear_to_srgb};
pub(crate) use glb::write_named_glb_bytes;
