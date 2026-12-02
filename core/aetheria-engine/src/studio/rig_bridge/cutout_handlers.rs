//! HTTP handlers & shared workspace-isolated runners for 2.5D Cut-Out Puppet ingestion:
//! - `POST /api/studio/rig/cutout-slice`: keys out background + extracts transparent parts + numbered grid.
//! - `POST /api/studio/rig/cutout-bind`: binds sliced parts to 22-bone skeleton -> `cutout-rig.json`.

use aetheria_rig::{
    bind_cutout_rig, slice_cutout_sheet_with_atlas, CutoutBindInput, CutoutRigSpec,
    CutoutSliceManifest, CutoutSliceOptions, PaletteEdits, VectorizeOptions,
};
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

use super::{parse_key_rgb_opt, resolve_workspace_root};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigCutoutSliceRequest {
    pub workspace_dir: Option<String>,
    pub input_image_path: String,
    pub output_dir: String,
    pub key_color: Option<String>,
    pub tolerance: Option<f32>,
    pub padding_px: Option<u32>,
    #[serde(default)]
    pub vectorize: Option<bool>,
    #[serde(default)]
    pub max_colors: Option<usize>,
    #[serde(default)]
    pub grid_snap: Option<bool>,
    #[serde(default)]
    pub outline_width_px: Option<f32>,
    #[serde(default)]
    pub pinned_colors: Option<Vec<String>>,
    #[serde(default)]
    pub excluded_colors: Option<Vec<String>>,
    #[serde(default)]
    pub palette_edits: Option<PaletteEdits>,
    #[serde(default)]
    pub atlas_max_size: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigCutoutBindRequest {
    pub workspace_dir: Option<String>,
    pub character_dir: String,
    pub name: Option<String>,
    pub proportions: Option<String>,
    pub view: Option<String>,
    /// Accepts either `{ "1": "Head", "2": "SpineUpper" }` map OR `[{ "part": "1", "target": "Head", ... }]` array.
    pub bindings: Value,
    #[serde(default)]
    pub part_tree: Option<Vec<aetheria_rig::PartTreeNodeSpec>>,
    #[serde(default)]
    pub skins: Option<Vec<aetheria_rig::CutoutSkinSpec>>,
    #[serde(default)]
    pub skin_presets: Option<Vec<aetheria_rig::SkinPresetSpec>>,
}

fn resolve_checked(ws_root: &Path, rel: &str, label: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err(format!("Missing required `{}` path", label));
    }
    let ws_str = ws_root.to_string_lossy().to_string();
    let full = resolve_isolated_path(&ws_str, trimmed)?;
    if !contains_path(ws_root, &full) {
        return Err(format!("{} '{}' escapes isolated workspace", label, trimmed));
    }
    Ok(full)
}

fn parse_hex_rgb(raw: &str) -> Result<[u8; 3], String> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "[PERIKSA] Invalid palette hex color '{}'; expected `#RRGGBB`",
            raw
        ));
    }
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| format!("[PERIKSA] Bad hex '{}'", raw))?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| format!("[PERIKSA] Bad hex '{}'", raw))?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| format!("[PERIKSA] Bad hex '{}'", raw))?;
    Ok([r, g, b])
}

pub(crate) fn build_vectorize_options(
    vectorize: Option<bool>,
    max_colors: Option<usize>,
    grid_snap: Option<bool>,
    outline_width_px: Option<f32>,
    pinned_colors: Option<&[String]>,
    excluded_colors: Option<&[String]>,
    base_edits: Option<PaletteEdits>,
) -> Result<Option<VectorizeOptions>, String> {
    let has_palette_inputs = pinned_colors.is_some_and(|v| !v.is_empty())
        || excluded_colors.is_some_and(|v| !v.is_empty())
        || base_edits.is_some();
    if !vectorize.unwrap_or(has_palette_inputs) {
        return Ok(None);
    }

    let palette_edits = if has_palette_inputs {
        let mut edits = base_edits.unwrap_or_default();
        if let Some(pins) = pinned_colors {
            for s in pins {
                edits.pinned_rgb.push(parse_hex_rgb(s)?);
            }
        }
        if let Some(ex) = excluded_colors {
            for s in ex {
                edits.excluded_rgb.push(parse_hex_rgb(s)?);
            }
        }
        Some(edits)
    } else {
        None
    };

    Ok(Some(VectorizeOptions {
        max_colors: max_colors.unwrap_or(0).min(32),
        grid_snap: grid_snap.unwrap_or(false),
        outline_width_px: outline_width_px.unwrap_or(1.5).clamp(0.0, 8.0),
        palette_edits,
        ..Default::default()
    }))
}

/// Shared workspace-isolated runner reused by both `/api/studio/rig/cutout-slice` and `rig_studio`.
pub(crate) async fn run_cutout_slice_isolated(
    ws_root: &Path,
    input_rel: &str,
    out_rel: &str,
    key_color: Option<&str>,
    tolerance: Option<f32>,
    padding_px: Option<u32>,
    vectorize_opts: Option<VectorizeOptions>,
    atlas_max_size: Option<u32>,
) -> Result<(CutoutSliceManifest, Option<Vec<u8>>), String> {
    let input_full = resolve_checked(ws_root, input_rel, "inputImagePath")?;
    if !input_full.is_file() {
        return Err(format!("Input cut-out image not found: {}", input_rel.trim()));
    }
    let out_full = resolve_checked(ws_root, out_rel, "outputDir")?;
    let opts = CutoutSliceOptions {
        key_rgb: parse_key_rgb_opt(key_color),
        tolerance: tolerance.unwrap_or(0.11).clamp(0.05, 0.65),
        padding_px: padding_px.unwrap_or(4).min(24),
        min_area_px: None,
        vectorize: vectorize_opts,
    };

    tokio::task::spawn_blocking(move || {
        let manifest = slice_cutout_sheet_with_atlas(&input_full, &out_full, &opts, atlas_max_size)?;
        let grid_bytes = std::fs::read(out_full.join(&manifest.grid_preview)).ok();
        Ok((manifest, grid_bytes))
    })
    .await
    .map_err(|e| format!("Cutout slice worker failed: {}", e))?
}

/// Parses either a compact `{ "1": "Head" }` map, nested map `{ "3": { "target": "UpperArmL", ... } }`,
/// or a full `[{ "part": "1", "target": "Head", ... }]` array into `Vec<CutoutBindInput>`.
pub(crate) fn parse_bindings_value(val: &Value) -> Result<Vec<CutoutBindInput>, String> {
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .map(|item| {
                serde_json::from_value::<CutoutBindInput>(item.clone())
                    .map_err(|e| format!("Invalid cutout binding item: {}", e))
            })
            .collect();
    }
    if let Some(obj) = val.as_object() {
        let mut out = Vec::with_capacity(obj.len());
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        for k in keys {
            let v = &obj[k];
            if let Some(target_str) = v.as_str() {
                out.push(CutoutBindInput {
                    part: k.clone(),
                    target: target_str.to_string(),
                    ..Default::default()
                });
            } else if v.is_object() {
                let mut merged = v.clone();
                if let Some(mobj) = merged.as_object_mut() {
                    mobj.entry("part".to_string()).or_insert_with(|| Value::String(k.clone()));
                }
                let parsed = serde_json::from_value::<CutoutBindInput>(merged)
                    .map_err(|e| format!("Invalid cutout binding for '{}': {}", k, e))?;
                out.push(parsed);
            } else {
                return Err(format!("Binding value for '{}' must be a BoneId string or object", k));
            }
        }
        return Ok(out);
    }
    Err("`bindings` must be a JSON object map or array of part objects".to_string())
}

/// Shared workspace-isolated runner reused by both `/api/studio/rig/cutout-bind` and `rig_studio`.
pub(crate) async fn run_cutout_bind_isolated(
    ws_root: &Path,
    char_rel: &str,
    name: Option<&str>,
    proportions: Option<&str>,
    view: Option<&str>,
    bindings_val: &Value,
    part_tree: Option<Vec<aetheria_rig::PartTreeNodeSpec>>,
    skins: Option<Vec<aetheria_rig::CutoutSkinSpec>>,
    skin_presets: Option<Vec<aetheria_rig::SkinPresetSpec>>,
) -> Result<CutoutRigSpec, String> {
    let char_full = resolve_checked(ws_root, char_rel, "characterDir")?;
    let existing = char_full.join("cutout-rig.json");
    if !contains_path(ws_root, &existing) {
        return Err("cutout-rig.json escapes isolated workspace".to_string());
    }
    let existing_spec = tokio::task::spawn_blocking(move || {
        if existing.is_file() {
            let raw = std::fs::read_to_string(&existing)
                .map_err(|e| format!("Failed reading existing cutout-rig.json: {}", e))?;
            serde_json::from_str::<CutoutRigSpec>(&raw)
                .map(Some)
                .map_err(|e| format!("Invalid existing cutout-rig.json: {}", e))
        } else {
            Ok(None)
        }
    })
    .await
    .map_err(|e| format!("Cutout bind worker failed: {}", e))??;
    let nodes = part_tree.as_deref().or_else(|| existing_spec.as_ref().map(|s| s.part_tree.as_slice())).unwrap_or(&[]);
    let skin_specs = skins.as_deref().or_else(|| existing_spec.as_ref().map(|s| s.skins.as_slice())).unwrap_or(&[]);
    let presets = skin_presets.as_deref().or_else(|| existing_spec.as_ref().map(|s| s.skin_presets.as_slice())).unwrap_or(&[]);
    aetheria_rig::validate_part_tree_and_skins(nodes, &[], skin_specs, presets)?;
    let inputs = parse_bindings_value(bindings_val)?;
    let fallback_name = char_rel
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("cutout_actor");
    let char_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_string();
    let prop_owned = proportions.map(str::to_string);
    let view_owned = view.unwrap_or("front").to_string();
    let write_dir = char_full.clone();

    let mut spec = tokio::task::spawn_blocking(move || {
        bind_cutout_rig(
            &char_full,
            &char_name,
            prop_owned.as_deref(),
            &view_owned,
            &inputs,
        )
    })
    .await
    .map_err(|e| format!("Cutout bind worker failed: {}", e))??;
    if let Some(part_tree) = part_tree { spec.part_tree = part_tree; }
    if let Some(skins) = skins { spec.skins = skins; }
    if let Some(skin_presets) = skin_presets { spec.skin_presets = skin_presets; }
    let slots: Vec<&str> = spec.views.front.iter().chain(&spec.views.side)
        .filter_map(|p| p.slot.as_deref()).collect();
    aetheria_rig::validate_part_tree_and_skins(&spec.part_tree, &slots, &spec.skins, &spec.skin_presets)?;
    let rig_path = write_dir.join("cutout-rig.json");
    if !contains_path(ws_root, &rig_path) {
        return Err("cutout-rig.json escapes isolated workspace".to_string());
    }
    let serialized = serde_json::to_string_pretty(&spec).map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || std::fs::write(&rig_path, serialized))
        .await
        .map_err(|e| format!("Cutout bind worker failed: {}", e))?
        .map_err(|e| format!("Failed writing cutout-rig.json: {}", e))?;
    Ok(spec)
}

/// `POST /api/studio/rig/cutout-slice`
pub async fn handle_rig_cutout_slice(Json(req): Json<RigCutoutSliceRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let vopts = match build_vectorize_options(
        req.vectorize,
        req.max_colors,
        req.grid_snap,
        req.outline_width_px,
        req.pinned_colors.as_deref(),
        req.excluded_colors.as_deref(),
        req.palette_edits,
    ) {
        Ok(opts) => opts,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    match run_cutout_slice_isolated(
        &ws_root,
        &req.input_image_path,
        &req.output_dir,
        req.key_color.as_deref(),
        req.tolerance,
        req.padding_px,
        vopts,
        req.atlas_max_size,
    )
    .await
    {
        Ok((manifest, _)) => (StatusCode::OK, Json(json!({ "data": { "manifest": manifest } }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// `POST /api/studio/rig/cutout-bind`
pub async fn handle_rig_cutout_bind(Json(req): Json<RigCutoutBindRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    match run_cutout_bind_isolated(
        &ws_root,
        &req.character_dir,
        req.name.as_deref(),
        req.proportions.as_deref(),
        req.view.as_deref(),
        &req.bindings,
        req.part_tree,
        req.skins,
        req.skin_presets,
    )
    .await
    {
        Ok(rig_spec) => (StatusCode::OK, Json(json!({ "data": { "rig": rig_spec } }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}
