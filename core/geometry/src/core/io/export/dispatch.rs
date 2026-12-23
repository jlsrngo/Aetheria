use crate::mesh::PolyMesh;
use crate::units::Unit;
use std::path::Path;

use crate::core::io::alembic::{
    export_usda_animation, write_alembic_ogawa_bytes, write_alembic_ogawa_file, AlembicExportOptions,
    AlembicObjectSample,
};

use super::super::fbx::write_fbx_binary_bytes_with_unit;
use super::super::ply::{write_ply, write_ply_bytes};
use super::blend::write_blend_with_unit;
use super::glb::{write_glb_bytes_with_unit, write_named_glb};
use super::obj::{write_obj, write_obj_bytes};
use super::step::{write_step_bytes_with_unit, write_step_with_unit};
use super::stl::{write_stl_binary, write_stl_binary_bytes};
use super::three_mf::{write_3mf_bytes_with_unit, write_3mf_with_unit};

fn single_sample(mesh: &PolyMesh) -> AlembicObjectSample<'_> {
    AlembicObjectSample {
        name: "mesh",
        xform_frames: Vec::new(),
        mesh_frames: vec![mesh],
    }
}

pub fn export_mesh_bytes(mesh: &PolyMesh, ext: &str) -> Result<Vec<u8>, String> {
    export_mesh_bytes_with_unit(mesh, ext, Unit::Meter)
}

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
        "fbx" => write_fbx_binary_bytes_with_unit(mesh, unit),
        "abc" => write_alembic_ogawa_bytes(
            &[single_sample(mesh)],
            AlembicExportOptions {
                meters_per_unit: unit.meters_per_unit(),
                ..Default::default()
            },
        ),
        "usda" | "usd" => {
            let usd_opts = AlembicExportOptions {
                meters_per_unit: unit.meters_per_unit(),
                ..Default::default()
            };
            export_usda_animation(&[single_sample(mesh)], usd_opts).map(|txt| txt.into_bytes())
        }
        other => Err(format!(
            "unsupported export extension '.{other}' (supported: .glb, .obj, .ply, .stl, .3mf, .step, .stp, .abc, .usda, .usd, .fbx)"
        )),
    }
}

pub fn export_mesh(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    export_mesh_with_unit(mesh, path, Unit::Meter)
}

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
        "fbx" => {
            let bytes = write_fbx_binary_bytes_with_unit(mesh, unit)?;
            std::fs::write(path, bytes).map_err(|e| format!("write .fbx file failed: {e}"))
        }
        "abc" => write_alembic_ogawa_file(
            path,
            &[single_sample(mesh)],
            AlembicExportOptions {
                meters_per_unit: unit.meters_per_unit(),
                ..Default::default()
            },
        ),
        "usda" | "usd" => {
            let usd_opts = AlembicExportOptions {
                meters_per_unit: unit.meters_per_unit(),
                ..Default::default()
            };
            let txt = export_usda_animation(&[single_sample(mesh)], usd_opts)?;
            std::fs::write(path, txt).map_err(|e| format!("write .usda file failed: {e}"))
        }
        #[cfg(not(target_arch = "wasm32"))]
        "blend" => write_blend_with_unit(mesh, path, unit),
        _ => {
            #[cfg(not(target_arch = "wasm32"))]
            let supported = ".glb, .obj, .ply, .stl, .3mf, .step, .stp, .abc, .usda, .usd, .fbx, .blend";
            #[cfg(target_arch = "wasm32")]
            let supported = ".glb, .obj, .ply, .stl, .3mf, .step, .stp, .abc, .usda, .usd, .fbx";
            Err(format!(
                "unsupported export extension '.{ext}' (supported: {supported})"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abc_and_usda_export_roundtrip_preserves_volume() {
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for ext in ["abc", "usda", "fbx"] {
            let bytes = export_mesh_bytes(&mesh, ext).unwrap();
            assert!(!bytes.is_empty(), "{ext} export must produce bytes");
            let back = crate::core::io::import::import_mesh_bytes_with_options(
                &bytes,
                ext,
                &crate::core::io::import::ImportOptions::default(),
            )
            .unwrap();
            let inv = crate::invariants::MeshInvariants::compute(&back);
            assert!(
                (inv.volume.abs() - 8.0).abs() < 1e-6,
                "{ext} roundtrip volume {} != 8",
                inv.volume
            );
        }
    }
}
