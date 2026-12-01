//! HTTP handlers & shared workspace-isolated runners for 2.5D Cut-Out Puppet ingestion:
//! - `POST /api/studio/rig/cutout-slice`: keys out background + extracts transparent parts + numbered grid.
//! - `POST /api/studio/rig/cutout-bind`: binds sliced parts to 22-bone skeleton -> `cutout-rig.json`.

use aetheria_rig::{
    bind_cutout_rig, slice_cutout_sheet, CutoutBindInput, CutoutRigSpec, CutoutSliceManifest,
    CutoutSliceOptions, VectorizeOptions,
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

pub(crate) fn build_vectorize_options(
    vectorize: Option<bool>,
    max_colors: Option<usize>,
    grid_snap: Option<bool>,
    outline_width_px: Option<f32>,
) -> Option<VectorizeOptions> {
    if !vectorize.unwrap_or(false) {
        return None;
    }
    Some(VectorizeOptions {
        max_colors: max_colors.unwrap_or(0).min(32),
        grid_snap: grid_snap.unwrap_or(false),
        outline_width_px: outline_width_px.unwrap_or(1.5).clamp(0.0, 8.0),
        ..Default::default()
    })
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
        let manifest = slice_cutout_sheet(&input_full, &out_full, &opts)?;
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
) -> Result<CutoutRigSpec, String> {
    let char_full = resolve_checked(ws_root, char_rel, "characterDir")?;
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

    tokio::task::spawn_blocking(move || {
        bind_cutout_rig(
            &char_full,
            &char_name,
            prop_owned.as_deref(),
            &view_owned,
            &inputs,
        )
    })
    .await
    .map_err(|e| format!("Cutout bind worker failed: {}", e))?
}

/// `POST /api/studio/rig/cutout-slice`
pub async fn handle_rig_cutout_slice(Json(req): Json<RigCutoutSliceRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let vopts = build_vectorize_options(
        req.vectorize,
        req.max_colors,
        req.grid_snap,
        req.outline_width_px,
    );
    match run_cutout_slice_isolated(
        &ws_root,
        &req.input_image_path,
        &req.output_dir,
        req.key_color.as_deref(),
        req.tolerance,
        req.padding_px,
        vopts,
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
    )
    .await
    {
        Ok(rig_spec) => (StatusCode::OK, Json(json!({ "data": { "rig": rig_spec } }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}
