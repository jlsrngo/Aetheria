//! HTTP handlers for quantitative motion QA (`POST /api/studio/rig/qa`) and
//! pure-Rust `video2dsprite` clip ingestion (`POST /api/studio/rig/sprite-ingest`).

use aetheria_render::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, render_travel_qa_strip_png, RigFilmSpec,
    RigRenderer, RigScene,
};
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

use super::{load_spec_isolated, resolve_workspace_root};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigQaRequest {
    pub workspace_dir: Option<String>,
    pub project: Option<String>,
    pub spec_path: Option<String>,
    pub spec: Option<RigFilmSpec>,
    pub sample_fps: Option<u32>,
    /// Optional workspace-relative PNG path (e.g. `output/rig-qa-strip.png`) to emit a contact-travel review sheet.
    pub write_strip_path: Option<String>,
    pub t_start: Option<f32>,
    pub t_end: Option<f32>,
    pub strip_cols: Option<u32>,
    pub strip_rows: Option<u32>,
}

/// `POST /api/studio/rig/qa` — runs quantitative motion QA (`ikFootDriftMaxM`, `ikClampFrames`,
/// `groundPenetrationMaxM`, `seamJumpRatio`, `contralateralWalkOk`) and optionally renders an
/// isolated contact-travel review sheet PNG with green/amber foot-plant markers.
pub async fn handle_rig_qa(Json(req): Json<RigQaRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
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

    // Guard optional review strip path strictly inside isolated workspace before heavy work
    let strip_target: Option<(String, PathBuf)> = if let Some(raw) = req
        .write_strip_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let ws_str = ws_root.to_string_lossy().to_string();
        match resolve_isolated_path(&ws_str, raw) {
            Ok(p) if contains_path(&ws_root, &p) => Some((raw.to_string(), p)),
            Ok(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "writeStripPath escapes isolated workspace" })),
                )
                    .into_response();
            }
            Err(e) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response()
            }
        }
    } else {
        None
    };

    let sample_fps = req.sample_fps;
    let t_start = req.t_start;
    let t_end = req.t_end;
    let strip_cols = req.strip_cols.unwrap_or(4);
    let strip_rows = req.strip_rows.unwrap_or(2);

    let res = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let mut scene = RigScene::new(spec, Some(proj_root))?;
        let report = evaluate_rig_motion_qa(&scene, sample_fps);
        let qa_v2 = evaluate_rig_channel_qa(&scene, sample_fps);
        let mut strip_saved: Option<String> = None;

        if let Some((rel, full_path)) = strip_target {
            if let Some(parent) = full_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating QA strip dir: {}", e))?;
            }
            let mut renderer = RigRenderer::new()?;
            renderer.apply_spec_render_settings(
                scene.spec.render_profile.as_deref(),
                scene.spec.painterly_strength,
                aetheria_render::RenderProfile::NprV2,
            );
            let dur = scene.spec.duration_sec();
            let png = render_travel_qa_strip_png(
                &mut scene,
                &mut renderer,
                t_start.unwrap_or(0.0),
                t_end.unwrap_or(dur),
                strip_cols,
                strip_rows,
                320,
                180,
            )?;
            std::fs::write(&full_path, png)
                .map_err(|e| format!("Failed writing QA strip '{}': {}", rel, e))?;
            strip_saved = Some(rel);
        }

        Ok(json!({
            "report": report,
            "qaV2": qa_v2,
            "stripPath": strip_saved,
        }))
    })
    .await;

    match res {
        Ok(Ok(data)) => (StatusCode::OK, Json(json!({ "data": data }))).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Rig QA task panicked: {}", e) })),
        )
            .into_response(),
    }
}
