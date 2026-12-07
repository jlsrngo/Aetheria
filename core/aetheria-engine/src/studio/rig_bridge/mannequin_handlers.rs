//! HTTP handlers for interactive Mannequin joint projection and isolated `rig-film.json` load/save.

use aetheria_render::{RigFilmSpec, RigScene};
use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

use super::{load_spec_isolated, resolve_workspace_root, RigPreviewPostRequest};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigSpecQuery {
    pub workspace_dir: Option<String>,
    pub spec_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigSpecSaveRequest {
    pub workspace_dir: Option<String>,
    pub spec_path: Option<String>,
    pub spec: RigFilmSpec,
}

/// `POST /api/studio/rig/joints` — projects all skeleton joints & custom pointers into screen UV + 3D coords.
pub async fn handle_rig_joints(Json(req): Json<RigPreviewPostRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(_) if req.spec.is_some() => std::env::temp_dir(),
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let (spec, proj_root) = match load_spec_isolated(
        &ws_root,
        req.project.as_deref(),
        req.spec_path.as_deref(),
        req.spec,
        false,
    ) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let w = req.w.unwrap_or(640).clamp(64, 1920);
    let h = req
        .h
        .unwrap_or_else(|| {
            ((w as f32 * spec.height as f32) / spec.width.max(1) as f32).round() as u32
        })
        .clamp(64, 1920);
    let t = req.t.max(0.0);

    match RigScene::new(spec, Some(proj_root)) {
        Ok(scene) => {
            let actors = scene.evaluate_projected_joints(t, w, h);
            (
                StatusCode::OK,
                Json(json!({ "data": { "t": t, "width": w, "height": h, "actors": actors } })),
            )
                .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// `GET /api/studio/rig/spec` — loads `rig-film.json` from the active isolated workspace (or returns mannequin starter spec).
pub async fn handle_rig_spec_get(Query(q): Query<RigSpecQuery>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(q.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let rel = q
        .spec_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("rig-film.json");
    let ws_str = ws_root.to_string_lossy().to_string();
    let full = match resolve_isolated_path(&ws_str, rel) {
        Ok(p) if contains_path(&ws_root, &p) => p,
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Spec path escapes isolated workspace" })),
            )
                .into_response();
        }
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    if full.is_file() {
        match tokio::fs::read_to_string(&full).await {
            Ok(raw) => match serde_json::from_str::<RigFilmSpec>(&raw) {
                Ok(spec) => (
                    StatusCode::OK,
                    Json(json!({ "data": { "exists": true, "path": rel, "spec": spec } })),
                )
                    .into_response(),
                Err(e) => (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid JSON in '{}': {}", rel, e) })),
                )
                    .into_response(),
            },
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Failed to read '{}': {}", rel, e) })),
            )
                .into_response(),
        }
    } else {
        let mut starter = aetheria_render::demo_12s_film_spec();
        if let Some(a) = starter.actors.first_mut() {
            a.preset = "mannequin".into();
            a.style_override = None;
        }
        (
            StatusCode::OK,
            Json(json!({ "data": { "exists": false, "path": rel, "spec": starter } })),
        )
            .into_response()
    }
}

/// `POST /api/studio/rig/spec` — saves `rig-film.json` inside the isolated workspace so the LLM can read & extend it.
pub async fn handle_rig_spec_save(Json(req): Json<RigSpecSaveRequest>) -> impl IntoResponse {
    if let Err(e) = req.spec.validate() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    }
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let rel = req
        .spec_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("rig-film.json");
    let ws_str = ws_root.to_string_lossy().to_string();
    let full = match resolve_isolated_path(&ws_str, rel) {
        Ok(p) if contains_path(&ws_root, &p) => p,
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Spec path escapes isolated workspace" })),
            )
                .into_response();
        }
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    if let Some(parent) = full.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let pretty = match serde_json::to_string_pretty(&req.spec) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Serialize rig spec failed: {}", e) })),
            )
                .into_response();
        }
    };
    match tokio::fs::write(&full, pretty).await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({
                "data": {
                    "saved": true,
                    "path": rel,
                    "fullPath": full.to_string_lossy().to_string(),
                }
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to save '{}': {}", rel, e) })),
        )
            .into_response(),
    }
}
