
use std::path::Path;
use std::sync::Arc;

use crate::export::{
    export_mesh_bytes_with_unit, export_mesh_with_unit, write_named_glb_bytes, write_scene_glb_bytes_with_options,
};
use crate::instancing::{GlbSceneOptions, SceneExportNode, Trs};
use crate::math::Vec3;
use crate::mesh::{Pivot, PolyMesh, DEFAULT_SMOOTH_ANGLE_DEG};
use crate::units::Unit;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExportSettings {
    pub pivot: Pivot,
    pub smooth_deg: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlbOptions {
    pub yup: bool,
    pub unit: Unit,
    pub settings: ExportSettings,
}

impl GlbOptions {
    pub fn new(yup: bool, unit: Unit) -> Self {
        Self { yup, unit, settings: ExportSettings::default() }
    }

    pub fn with_settings(mut self, settings: ExportSettings) -> Self {
        self.settings = settings;
        self
    }
}

pub struct GlbNode<'a> {
    pub name: &'a str,
    pub mesh: &'a PolyMesh,
    pub translation: [f64; 3],
    pub extras: Option<serde_json::Value>,
}

pub fn effective_smoothing(mesh: &PolyMesh, settings: &ExportSettings) -> (Option<f64>, bool) {
    let on_default = mesh.smooth_angle_deg == Some(DEFAULT_SMOOTH_ANGLE_DEG) && mesh.weighted_normals;
    match settings.smooth_deg {
        Some(a) if on_default => (Some(a).filter(|a| *a > 0.0), true),
        _ => (mesh.smooth_angle_deg.filter(|a| *a > 0.0), mesh.weighted_normals),
    }
}

pub fn effective_pivot(mesh: &PolyMesh, settings: &ExportSettings) -> Vec3 {
    mesh.pivot.unwrap_or(settings.pivot).resolve(mesh)
}

fn prepare_mesh(mesh: &PolyMesh, settings: &ExportSettings) -> Option<(PolyMesh, Vec3)> {
    let pivot = effective_pivot(mesh, settings);
    let (angle, weighted) = effective_smoothing(mesh, settings);
    let moved = pivot.x.abs() > 1e-12 || pivot.y.abs() > 1e-12 || pivot.z.abs() > 1e-12;
    let own = (mesh.smooth_angle_deg.filter(|a| *a > 0.0), mesh.weighted_normals);
    if !moved && own == (angle, weighted) {
        return None;
    }
    let mut m = mesh.clone();
    if moved {
        m.translate(Vec3::new(-pivot.x, -pivot.y, -pivot.z));
    }
    m.smooth_angle_deg = angle;
    m.weighted_normals = weighted;
    Some((m, if moved { pivot } else { Vec3::ZERO }))
}

pub fn prepare_part(mesh: &Arc<PolyMesh>, settings: &ExportSettings) -> (Arc<PolyMesh>, Vec3) {
    match prepare_mesh(mesh, settings) {
        Some((m, pivot)) => (Arc::new(m), pivot),
        None => (Arc::clone(mesh), Vec3::ZERO),
    }
}

pub fn patch_glb_json(glb: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Result<Vec<u8>, String> {
    if glb.len() < 20 || &glb[0..4] != b"glTF" || &glb[16..20] != b"JSON" {
        return Err("not a binary glTF file".into());
    }
    let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json_end = 20usize.checked_add(json_len).filter(|e| *e <= glb.len()).ok_or("truncated glTF JSON chunk")?;
    let mut root: serde_json::Value =
        serde_json::from_slice(&glb[20..json_end]).map_err(|e| format!("glTF JSON: {e}"))?;
    edit(&mut root);
    let mut json = serde_json::to_vec(&root).map_err(|e| format!("glTF JSON: {e}"))?;
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let rest = &glb[json_end..];
    let total = 20 + json.len() + rest.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&glb[0..8]);
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(rest);
    Ok(out)
}

pub fn add_glb_provenance(glb: &[u8], unit: Unit, node_extras: &[(&str, serde_json::Value)]) -> Result<Vec<u8>, String> {
    patch_glb_json(glb, |root| {
        let asset = &mut root["asset"];
        asset["generator"] = serde_json::json!(concat!("sculta-core ", env!("CARGO_PKG_VERSION")));
        if !asset["extras"].is_object() {
            asset["extras"] = serde_json::json!({});
        }
        asset["extras"]["sculta_unit"] = serde_json::json!(unit.symbol());
        asset["extras"]["sculta_version"] = serde_json::json!(env!("CARGO_PKG_VERSION"));
        if node_extras.is_empty() {
            return;
        }
        let Some(nodes) = root["nodes"].as_array_mut() else { return };
        for (name, extras) in node_extras {
            let named = |n: &serde_json::Value| n["name"].as_str() == Some(*name);
            let idx = nodes
                .iter()
                .position(|n| named(n) && n.get("mesh").is_some())
                .or_else(|| nodes.iter().position(named));
            if let Some(i) = idx {
                nodes[i]["extras"] = extras.clone();
            }
        }
    })
}

pub fn write_glb_nodes(nodes: &[GlbNode], opts: &GlbOptions) -> Result<Vec<u8>, String> {
    let prepared: Vec<(Arc<PolyMesh>, Vec3)> = nodes
        .iter()
        .map(|n| match prepare_mesh(n.mesh, &opts.settings) {
            Some((m, pivot)) => (Arc::new(m), pivot),
            None => (Arc::new(n.mesh.clone()), Vec3::ZERO),
        })
        .collect();
    let wrapped: Vec<SceneExportNode<'_>> = nodes
        .iter()
        .zip(&prepared)
        .map(|(n, (mesh, pivot))| SceneExportNode {
            name: n.name,
            group: None,
            mesh,
            trs: Trs::from_translation(Vec3::new(
                n.translation[0] + pivot.x,
                n.translation[1] + pivot.y,
                n.translation[2] + pivot.z,
            )),
        })
        .collect();
    let scene_opts = GlbSceneOptions { yup: opts.yup, deduplicate: false, preserve_node_names: true, ..Default::default() };
    let glb = write_scene_glb_bytes_with_options(&wrapped, opts.unit, scene_opts)?;
    let extras: Vec<(&str, serde_json::Value)> =
        nodes.iter().filter_map(|n| n.extras.clone().map(|e| (n.name, e))).collect();
    add_glb_provenance(&glb, opts.unit, &extras)
}

pub fn write_glb_bytes_opts(mesh: &PolyMesh, opts: &GlbOptions) -> Result<Vec<u8>, String> {
    write_glb_bytes_opts_named(mesh, opts, "sculta_mesh")
}

pub fn write_glb_bytes_opts_named(mesh: &PolyMesh, opts: &GlbOptions, name: &str) -> Result<Vec<u8>, String> {
    let glb = match prepare_mesh(mesh, &opts.settings) {
        None => write_named_glb_bytes(mesh, opts.yup, opts.unit, name)?,
        Some((m, pivot)) if pivot == Vec3::ZERO => write_named_glb_bytes(&m, opts.yup, opts.unit, name)?,
        Some(_) => {
            let node = GlbNode { name, mesh, translation: [0.0, 0.0, 0.0], extras: None };
            return write_glb_nodes(std::slice::from_ref(&node), opts).map_err(|e| {
                if e.starts_with("scene had no") { "cannot export empty mesh to GLB".to_string() } else { e }
            });
        }
    };
    add_glb_provenance(&glb, opts.unit, &[])
}

pub fn export_mesh_bytes_opts(mesh: &PolyMesh, ext: &str, opts: &GlbOptions) -> Result<Vec<u8>, String> {
    match ext.trim_start_matches('.').to_lowercase().as_str() {
        "glb" => write_glb_bytes_opts(mesh, opts),
        _ => export_mesh_bytes_with_unit(mesh, ext, opts.unit),
    }
}

pub fn export_mesh_with_options(mesh: &PolyMesh, path: &Path, opts: &GlbOptions) -> Result<(), String> {
    export_mesh_with_options_named(mesh, path, opts, "sculta_mesh")
}

pub fn export_mesh_with_options_named(mesh: &PolyMesh, path: &Path, opts: &GlbOptions, name: &str) -> Result<(), String> {
    let ext = path.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "glb" => {
            let bytes = write_glb_bytes_opts_named(mesh, opts, name)?;
            std::fs::write(path, bytes).map_err(|e| format!("create {}: {e}", path.display()))
        }
        #[cfg(not(target_arch = "wasm32"))]
        "blend" => crate::export::write_blend_from_glb_bytes(&write_glb_bytes_opts(mesh, opts)?, path),
        _ => export_mesh_with_unit(mesh, path, opts.unit),
    }
}
