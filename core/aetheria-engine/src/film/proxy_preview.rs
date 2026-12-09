//! Read-only Proxy MP4 Preview status inspector.
//!
//! Legacy 2D HTML/Chrome-CDP proxy rendering has been retired in favor of the native 3D
//! `UnifiedScene` MP4 renderer (`POST /api/studio/unified/render-video`).

use super::motion::{resolve_active_dir_from_request, resolve_film_html_in_dir};
use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PROXY_MP4_REL: &str = ".aetheria/proxy_preview.mp4";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyPreviewStatus {
    pub state: String,
    pub progress: u32,
    pub message: String,
    pub stream_path: Option<String>,
    pub updated_at_ms: u64,
    pub stale: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyBuildPayload {
    pub directory: Option<String>,
}

fn file_mtime_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Returns the newest modification timestamp across `index.html` and `script/*.js` in `film_root`.
pub fn latest_source_mtime_ms(film_root: &Path) -> u64 {
    let mut newest = file_mtime_ms(&film_root.join("index.html"));
    let script_dir = film_root.join("script");
    if script_dir.is_dir() && contains_path(film_root, &script_dir) {
        if let Ok(entries) = std::fs::read_dir(&script_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && contains_path(&script_dir, &p) {
                    newest = newest.max(file_mtime_ms(&p));
                }
            }
        }
    }
    newest
}

/// Computes the current proxy preview status for `film_root`.
pub fn inspect_proxy_status(film_root: &Path) -> ProxyPreviewStatus {
    let key = film_root.to_string_lossy().to_string();
    let Ok(mp4_path) = resolve_isolated_path(&key, PROXY_MP4_REL) else {
        return ProxyPreviewStatus {
            state: "idle".to_string(),
            progress: 0,
            message: "No proxy rendered".to_string(),
            stream_path: None,
            updated_at_ms: 0,
            stale: false,
        };
    };

    if mp4_path.is_file() {
        let mp4_mtime = file_mtime_ms(&mp4_path);
        let src_mtime = latest_source_mtime_ms(film_root);
        let stale = src_mtime > mp4_mtime.saturating_add(500);
        return ProxyPreviewStatus {
            state: "ready".to_string(),
            progress: 100,
            message: if stale {
                "Proxy ready (source updated)".to_string()
            } else {
                "Proxy MP4 ready".to_string()
            },
            stream_path: Some(PROXY_MP4_REL.to_string()),
            updated_at_ms: mp4_mtime,
            stale,
        };
    }

    ProxyPreviewStatus {
        state: "idle".to_string(),
        progress: 0,
        message: "No proxy rendered".to_string(),
        stream_path: None,
        updated_at_ms: 0,
        stale: false,
    }
}

fn resolve_ws_and_film_root(
    explicit_dir: Option<&str>,
    q: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Result<(PathBuf, PathBuf), String> {
    let ws_root = if let Some(dir) = explicit_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let norm = crate::paths::normalize_workspace_path(dir);
        crate::desktop::set_active_workspace_root(&norm);
        PathBuf::from(norm)
    } else {
        resolve_active_dir_from_request(q, headers)
            .ok_or_else(|| "No active workspace directory".to_string())?
    };

    let html_path = resolve_film_html_in_dir(&ws_root)
        .ok_or_else(|| "No index.html found in active project folder".to_string())?;
    let film_root = html_path
        .parent()
        .ok_or_else(|| "Invalid index.html parent path".to_string())?
        .to_path_buf();

    if !contains_path(&ws_root, &film_root) {
        return Err("Active film root escapes workspace boundary".to_string());
    }

    Ok((ws_root, film_root))
}

/// GET /api/studio/proxy-preview
pub async fn handle_get_proxy_preview(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Ok((_, film_root)) = resolve_ws_and_film_root(None, &q, &headers) else {
        return Json(json!({
            "data": ProxyPreviewStatus {
                state: "idle".to_string(),
                progress: 0,
                message: "No active proxy preview".to_string(),
                stream_path: None,
                updated_at_ms: 0,
                stale: false,
            }
        }))
        .into_response();
    };
    Json(json!({ "data": inspect_proxy_status(&film_root) })).into_response()
}

/// POST /api/studio/proxy-preview/build
pub async fn handle_build_proxy_preview(
    Query(_q): Query<HashMap<String, String>>,
    _headers: HeaderMap,
    _payload: Option<Json<ProxyBuildPayload>>,
) -> impl IntoResponse {
    (
        StatusCode::GONE,
        Json(json!({
            "error": "Legacy 2D HTML/Chrome-CDP proxy preview build is retired. Render native 3D MP4 via POST /api/studio/unified/render-video."
        })),
    )
        .into_response()
}
