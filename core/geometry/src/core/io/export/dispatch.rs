//! Extension-based export dispatch (bytes and paths).
use crate::mesh::PolyMesh;
use crate::units::Unit;
use std::path::Path;

use super::super::ply::{write_ply, write_ply_bytes};
use super::blend::write_blend_with_unit;
use super::glb::{write_glb_bytes_with_unit, write_named_glb};
use super::obj::{write_obj, write_obj_bytes};
use super::step::{write_step_bytes_with_unit, write_step_with_unit};
use super::stl::{write_stl_binary, write_stl_binary_bytes};
use super::three_mf::{write_3mf_bytes_with_unit, write_3mf_with_unit};

/// Export by extension string (`glb`, `obj`, `ply`, `stl`, `3mf`, `step`, `stp`) into memory bytes,
/// treating model coordinates as metres.
pub fn export_mesh_bytes(mesh: &PolyMesh, ext: &str) -> Result<Vec<u8>, String> {
    export_mesh_bytes_with_unit(mesh, ext, Unit::Meter)
}

/// Export by extension string into memory bytes for a model authored in `unit`.
///
/// - `3mf` / `step` / `stp`: coordinates are kept in model units and the unit is declared in the file.
/// - `glb`: glTF is defined in metres, so positions are scaled from `unit` to metres.
/// - `obj` / `ply` / `stl`: no unit field exists; coordinates are written in model units (slicers read STL as mm).
pub fn export_mesh_bytes_with_unit(
    mesh: &PolyMesh,
    ext: &str,
    unit: Unit,
) -> Result<Vec<u8>, String> {
    match ext.trim_start_matches('.').to_lowercase().as_str() {
        "glb" => write_glb_bytes_with_unit(mesh, true, unit),
        "obj" => write_obj_bytes(mesh),
        "ply" => write_ply_bytes(mesh),
        "stl" => write_stl_binary_bytes(mesh),
        "3mf" => write_3mf_bytes_with_unit(mesh, unit),
        "step" | "stp" => write_step_bytes_with_unit(mesh, unit),
        other => Err(format!(
            "unsupported export extension '.{other}' (supported: .glb, .obj, .ply, .stl, .3mf, .step)"
        )),
    }
}

/// Export by extension (.glb, .obj, .ply, .stl, .3mf, .step, .stp, and .blend on native),
/// treating model coordinates as metres.
pub fn export_mesh(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    export_mesh_with_unit(mesh, path, Unit::Meter)
}

/// Export by extension (.glb, .obj, .ply, .stl, .3mf, .step, .stp, and .blend on native)
/// for a model authored in `unit` (see [`export_mesh_bytes_with_unit`] for per-format behaviour).
pub fn export_mesh_with_unit(mesh: &PolyMesh, path: &Path, unit: Unit) -> Result<(), String> {
    export_mesh_with_name(mesh, path, unit, "sculta_mesh")
}

pub(crate) fn export_mesh_with_name(
    mesh: &PolyMesh,
    path: &Path,
    unit: Unit,
    name: &str,
) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "glb" => write_named_glb(mesh, path, true, unit, name),
        "obj" => write_obj(mesh, path),
        "ply" => write_ply(mesh, path),
        "stl" => write_stl_binary(mesh, path),
        "3mf" => write_3mf_with_unit(mesh, path, unit),
        "step" | "stp" => write_step_with_unit(mesh, path, unit),
        #[cfg(not(target_arch = "wasm32"))]
        "blend" => write_blend_with_unit(mesh, path, unit),
        _ => {
            #[cfg(not(target_arch = "wasm32"))]
            let supported = ".glb, .obj, .ply, .stl, .3mf, .step, .blend";
            #[cfg(target_arch = "wasm32")]
            let supported = ".glb, .obj, .ply, .stl, .3mf, .step";
            Err(format!(
                "unsupported export extension '.{ext}' (supported: {supported})"
            ))
        }
    }
}
