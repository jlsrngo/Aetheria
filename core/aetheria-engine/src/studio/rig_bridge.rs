//! Thin bridge connecting `aetheria-engine` studio routes to `aetheria-rig` (headless `wgpu`)
//! and local FFmpeg RGBA stdin piping, enforcing strict workspace path isolation.

use aetheria_rig::{
    evaluate_rig_motion_qa, list_character_presets, render_travel_qa_strip_png,
    supported_expressions, write_sprite_clip_package, RgbaFrame, RigFilmSpec, RigRenderer,
    RigScene, SpriteIngestOptions,
};
use axum::{
    extract::Query,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::paths::{contains_path, locate_ffmpeg_binary, now_ms};
use crate::tool::path_guard::resolve_isolated_path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigRenderRequest {
    pub workspace_dir: Option<String>,
    pub project: Option<String>,
    /// Optional relative path to `rig-film.json` inside the active workspace.
    pub spec_path: Option<String>,
    /// Optional inline `RigFilmSpec` JSON payload (used if `spec_path` is omitted).
    pub spec: Option<RigFilmSpec>,
    pub output_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigPreviewQuery {
    pub workspace_dir: Option<String>,
    pub project: Option<String>,
    pub spec_path: Option<String>,
    #[serde(default)]
    pub t: f32,
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub demo: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigPreviewPostRequest {
    pub workspace_dir: Option<String>,
    pub project: Option<String>,
    pub spec_path: Option<String>,
    pub spec: Option<RigFilmSpec>,
    #[serde(default)]
    pub t: f32,
    pub w: Option<u32>,
    pub h: Option<u32>,
}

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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigSpriteIngestRequest {
    pub workspace_dir: Option<String>,
    /// Workspace-relative input video/GIF path (e.g. `raw/aria-run.mp4`).
    pub input_video_path: String,
    /// Workspace-relative output folder for packaged `sprite-clip.json` + transparent PNG frames.
    pub output_dir: String,
    pub clip_name: Option<String>,
    /// `"loop"` (auto-loop seam picker) or `"one_shot"`.
    pub mode: Option<String>,
    pub fps: Option<u32>,
    pub max_width: Option<u32>,
    pub world_height_m: Option<f32>,
    /// `"auto"` or `#RRGGBB` chroma key hex.
    pub key_color: Option<String>,
    pub tolerance: Option<f32>,
    pub min_loop_frames: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RigRenderResult {
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub total_frames: usize,
    pub duration_sec: f32,
    pub render_ms: u64,
    pub ms_per_frame: f64,
    pub adapter: String,
    pub encoder: String,
}

fn resolve_workspace_root(explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(ws) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(ws);
        if p.is_dir() {
            return Ok(p);
        }
        return Err(format!("Workspace directory does not exist: {}", ws));
    }
    crate::desktop::get_active_workspace_root()
        .map(PathBuf::from)
        .ok_or_else(|| "No active workspace configured".to_string())
}

fn load_spec_isolated(
    ws_root: &Path,
    project: Option<&str>,
    spec_path: Option<&str>,
    inline_spec: Option<RigFilmSpec>,
    allow_demo_fallback: bool,
) -> Result<(RigFilmSpec, PathBuf), String> {
    let ws_str = ws_root.to_string_lossy().to_string();
    if let Some(spec) = inline_spec {
        spec.validate()?;
        let base_dir = if let Some(proj) = project.map(str::trim).filter(|s| !s.is_empty()) {
            resolve_isolated_path(&ws_str, &format!("projects/{}", proj))?
        } else {
            ws_root.to_path_buf()
        };
        return Ok((spec, base_dir));
    }

    if let Some(rel) = spec_path.map(str::trim).filter(|s| !s.is_empty()) {
        let full = resolve_isolated_path(&ws_str, rel)?;
        if !contains_path(ws_root, &full) {
            return Err("Path escapes isolated workspace".to_string());
        }
        let raw = std::fs::read_to_string(&full)
            .map_err(|e| format!("Failed to read rig spec '{}': {}", rel, e))?;
        let spec: RigFilmSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid rig-film.json '{}': {}", rel, e))?;
        spec.validate()?;
        let base_dir = full.parent().unwrap_or(ws_root).to_path_buf();
        return Ok((spec, base_dir));
    }

    if let Some(proj) = project.map(str::trim).filter(|s| !s.is_empty()) {
        let full = resolve_isolated_path(&ws_str, &format!("projects/{}/rig-film.json", proj))?;
        if full.is_file() {
            let raw = std::fs::read_to_string(&full)
                .map_err(|e| format!("Failed to read project rig-film.json: {}", e))?;
            let spec: RigFilmSpec = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid project rig-film.json: {}", e))?;
            spec.validate()?;
            let base_dir = full.parent().unwrap_or(ws_root).to_path_buf();
            return Ok((spec, base_dir));
        }
    }

    if allow_demo_fallback {
        return Ok((aetheria_rig::demo_12s_film_spec(), ws_root.to_path_buf()));
    }
    Err("Missing rig film spec (provide `spec` or `specPath` inside workspace)".to_string())
}

/// Renders 1 preview frame at `t_sec` into PNG bytes using headless `wgpu`.
pub fn render_rig_preview_png_sync(
    spec: RigFilmSpec,
    project_root: Option<PathBuf>,
    t_sec: f32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let w = width.clamp(64, 1920);
    let h = height.clamp(64, 1920);
    let mut renderer = RigRenderer::new()?;
    let mut scene = RigScene::new(spec, project_root)?;
    let rgba = scene.render_frame_rgba(&mut renderer, t_sec, w, h)?;
    aetheria_rig::encode_rgba_png(w, h, rgba)
}

/// Renders an entire `RigFilmSpec` directly via headless `wgpu` -> FFmpeg raw RGBA pipe into MP4.
pub fn render_rig_film_mp4_sync(
    spec: RigFilmSpec,
    project_root: Option<PathBuf>,
    output_path: &Path,
) -> Result<RigRenderResult, String> {
    spec.validate()?;
    let ffmpeg_bin = locate_ffmpeg_binary()
        .ok_or_else(|| "FFmpeg binary not found on system or bundled tools".to_string())?;

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory: {}", e))?;
    }

    let t0 = Instant::now();
    let width = spec.width;
    let height = spec.height;
    let fps = spec.fps;
    let duration_sec = spec.duration_sec();
    let total_frames = ((duration_sec * fps as f32).round() as usize).max(1);

    let mut renderer = RigRenderer::new()?;
    let adapter = renderer.adapter_summary().to_string();
    let audio_vo_path = spec
        .audio
        .as_ref()
        .and_then(|a| a.vo.as_deref())
        .and_then(|rel| {
            let base = project_root.as_deref()?;
            let cand = base.join(rel);
            if cand.is_file() && contains_path(base, &cand) {
                Some(cand)
            } else {
                None
            }
        });
    let mut scene = RigScene::new(spec, project_root)?;

    let encoder = "libx264";
    let mut cmd = Command::new(&ffmpeg_bin);
    cmd.arg("-y")
        .arg("-f")
        .arg("rawvideo")
        .arg("-pix_fmt")
        .arg("rgba")
        .arg("-s")
        .arg(format!("{}x{}", width, height))
        .arg("-r")
        .arg(fps.to_string())
        .arg("-i")
        .arg("-");
    if let Some(ref vo_p) = audio_vo_path {
        cmd.arg("-i").arg(vo_p);
    }
    cmd.arg("-c:v")
        .arg(encoder)
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-preset")
        .arg("veryfast")
        .arg("-crf")
        .arg("20");
    if audio_vo_path.is_some() {
        cmd.arg("-c:a").arg("aac").arg("-b:a").arg("128k").arg("-shortest");
    }
    cmd.arg("-movflags")
        .arg("+faststart")
        .arg(output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn FFmpeg for rig render: {}", e))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Failed to acquire FFmpeg stdin pipe".to_string())?;
    let stderr_pipe = child.stderr.take();

    for frame_idx in 0..total_frames {
        let t_sec = frame_idx as f32 / fps as f32;
        let rgba = scene.render_frame_rgba(&mut renderer, t_sec, width, height)?;
        if let Err(e) = stdin.write_all(&rgba) {
            let mut err_buf = String::new();
            if let Some(mut p) = stderr_pipe {
                let _ = p.read_to_string(&mut err_buf);
            }
            return Err(format!(
                "FFmpeg stdin write failed at frame {}: {} | {}",
                frame_idx, e, err_buf
            ));
        }
    }
    drop(stdin);

    let out = child
        .wait_with_output()
        .map_err(|e| format!("FFmpeg wait failed: {}", e))?;
    if !out.status.success() {
        let err_txt = String::from_utf8_lossy(&out.stderr);
        return Err(format!("FFmpeg exited with {}: {}", out.status, err_txt));
    }

    let render_ms = t0.elapsed().as_millis() as u64;
    Ok(RigRenderResult {
        output_path: output_path.to_string_lossy().to_string(),
        width,
        height,
        fps,
        total_frames,
        duration_sec,
        render_ms,
        ms_per_frame: render_ms as f64 / total_frames as f64,
        adapter,
        encoder: encoder.to_string(),
    })
}

/// `GET /api/studio/rig/presets` — returns available character presets, stage presets, and 39 expressions.
pub async fn handle_rig_presets() -> impl IntoResponse {
    Json(json!({
        "data": {
            "characters": list_character_presets(),
            "expressions": supported_expressions(),
            "stages": [
                { "id": "taman_ghibli_sore", "label": "Taman Ghibli Sore" },
                { "id": "kafe_hangat", "label": "Kafe Hangat" },
                { "id": "jalan_senja", "label": "Jalan Senja" },
                { "id": "studio_putih", "label": "Studio Putih Bersih" }
            ],
            "actionsBase": ["idle", "walk", "run", "sneak", "sit_front", "stand_up", "jump_land", "turn", "turn_360", "stand_then_turn_360"],
            "actionsUpper": ["wave", "point", "shrug", "think_chin", "hold_prop", "talk_gesture"],
            "demoSpec": aetheria_rig::demo_12s_film_spec()
        }
    }))
}

/// `GET /api/studio/rig/preview` — renders 1 frame PNG on GPU for fast UI scrubbing & QC.
pub async fn handle_rig_preview(Query(q): Query<RigPreviewQuery>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(q.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(_) if q.demo.unwrap_or(false) => std::env::temp_dir(),
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
    };

    let (spec, proj_root) = match load_spec_isolated(
        &ws_root,
        q.project.as_deref(),
        q.spec_path.as_deref(),
        None,
        q.demo.unwrap_or(false),
    ) {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
    };

    let w = q.w.unwrap_or(640).clamp(64, 1920);
    let h = q.h.unwrap_or_else(|| ((w as f32 * spec.height as f32) / spec.width.max(1) as f32).round() as u32).clamp(64, 1920);
    let t = q.t.max(0.0);

    match tokio::task::spawn_blocking(move || render_rig_preview_png_sync(spec, Some(proj_root), t, w, h)).await {
        Ok(Ok(png)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "no-store")],
            png,
        )
            .into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Preview worker join error: {}", e) })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/rig/preview` — renders 1 frame PNG from an inline `spec` or workspace `specPath`.
pub async fn handle_rig_preview_post(Json(req): Json<RigPreviewPostRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(_) if req.spec.is_some() => std::env::temp_dir(),
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
    };

    let (spec, proj_root) = match load_spec_isolated(
        &ws_root,
        req.project.as_deref(),
        req.spec_path.as_deref(),
        req.spec,
        false,
    ) {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
    };

    let w = req.w.unwrap_or(640).clamp(64, 1920);
    let h = req
        .h
        .unwrap_or_else(|| ((w as f32 * spec.height as f32) / spec.width.max(1) as f32).round() as u32)
        .clamp(64, 1920);
    let t = req.t.max(0.0);

    match tokio::task::spawn_blocking(move || render_rig_preview_png_sync(spec, Some(proj_root), t, w, h)).await {
        Ok(Ok(png)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "no-store")],
            png,
        )
            .into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Preview worker join error: {}", e) })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/rig/render` — renders full MP4 directly via `wgpu` -> FFmpeg into isolated `output/`.
pub async fn handle_rig_render(Json(req): Json<RigRenderRequest>) -> impl IntoResponse {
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

    let out_name = req
        .output_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| if s.ends_with(".mp4") { s.to_string() } else { format!("{}.mp4", s) })
        .unwrap_or_else(|| format!("rig-{}.mp4", now_ms()));

    let ws_str = ws_root.to_string_lossy().to_string();
    let output_path = match resolve_isolated_path(&ws_str, &format!("output/{}", out_name)) {
        Ok(p) if contains_path(&ws_root, &p) => p,
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Output path escapes isolated workspace" })),
            )
                .into_response();
        }
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };

    match tokio::task::spawn_blocking(move || render_rig_film_mp4_sync(spec, Some(proj_root), &output_path)).await {
        Ok(Ok(res)) => (StatusCode::OK, Json(json!({ "data": res }))).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Render worker join error: {}", e) })),
        )
            .into_response(),
    }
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
        .unwrap_or_else(|| ((w as f32 * spec.height as f32) / spec.width.max(1) as f32).round() as u32)
        .clamp(64, 1920);
    let t = req.t.max(0.0);

    match RigScene::new(spec, Some(proj_root)) {
        Ok(scene) => {
            let actors = scene.evaluate_projected_joints(t, w, h);
            (StatusCode::OK, Json(json!({ "data": { "t": t, "width": w, "height": h, "actors": actors } }))).into_response()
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
        let mut starter = aetheria_rig::demo_12s_film_spec();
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
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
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
        let mut strip_saved: Option<String> = None;

        if let Some((rel, full_path)) = strip_target {
            if let Some(parent) = full_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating QA strip dir: {}", e))?;
            }
            let mut renderer = RigRenderer::new()?;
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

fn parse_key_rgb_opt(raw: Option<&str>) -> Option<[u8; 3]> {
    let s = raw?.trim().trim_start_matches('#');
    if s.eq_ignore_ascii_case("auto") || s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

fn decode_video_to_rgba_frames(
    ffmpeg: &Path,
    input_video: &Path,
    fps: u32,
    target_w: u32,
    target_h: u32,
) -> Result<Vec<RgbaFrame>, String> {
    let vf = format!(
        "fps={},scale={}:{}:flags=lanczos",
        fps.clamp(6, 30),
        target_w,
        target_h
    );
    let out = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-i",
            &input_video.to_string_lossy(),
            "-vf",
            &vf,
            "-frames:v",
            "160",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed spawning ffmpeg for sprite ingest: {}", e))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("FFmpeg decode failed: {}", stderr.trim()));
    }
    let frame_bytes = (target_w * target_h * 4) as usize;
    if frame_bytes == 0 || out.stdout.len() < frame_bytes {
        return Err("FFmpeg decoded 0 RGBA frames from input video".to_string());
    }
    let count = out.stdout.len() / frame_bytes;
    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let s = i * frame_bytes;
        frames.push(RgbaFrame {
            width: target_w,
            height: target_h,
            rgba: out.stdout[s..s + frame_bytes].to_vec(),
        });
    }
    Ok(frames)
}

/// `POST /api/studio/rig/sprite-ingest` — pure-Rust `video2dsprite` pipeline:
/// decodes a short action video via local FFmpeg, performs border-connected soft-matte keying +
/// de-spill, aligns ground baseline, auto-picks the cleanest seamless loop window, estimates
/// contact-foot stride speed, and writes `sprite-clip.json` + transparent PNGs + `review-sheet.png`.
pub async fn handle_rig_sprite_ingest(Json(req): Json<RigSpriteIngestRequest>) -> impl IntoResponse {
    let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let ws_str = ws_root.to_string_lossy().to_string();

    let input_full = match resolve_isolated_path(&ws_str, req.input_video_path.trim()) {
        Ok(p) if contains_path(&ws_root, &p) && p.is_file() => p,
        Ok(p) if !contains_path(&ws_root, &p) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "inputVideoPath escapes isolated workspace" })),
            )
                .into_response();
        }
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Input video not found: {}", req.input_video_path) })),
            )
                .into_response();
        }
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };

    let out_rel = req.output_dir.trim().to_string();
    let out_full = match resolve_isolated_path(&ws_str, &out_rel) {
        Ok(p) if contains_path(&ws_root, &p) => p,
        Ok(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "outputDir escapes isolated workspace" })),
            )
                .into_response();
        }
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };

    let Some(ffmpeg) = locate_ffmpeg_binary() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "FFmpeg binary not found for sprite video decoding" })),
        )
            .into_response();
    };

    let fps = req.fps.unwrap_or(24).clamp(6, 30);
    let max_w = req.max_width.unwrap_or(320).clamp(64, 640);
    let target_w = (max_w / 2) * 2;
    let target_h = ((target_w as f32 * 9.0 / 16.0).round() as u32 / 2 * 2).max(64);

    let opts = SpriteIngestOptions {
        name: req
            .clip_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("sprite_clip")
            .to_string(),
        mode: req
            .mode
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("loop")
            .to_string(),
        fps,
        world_height_m: req.world_height_m.unwrap_or(1.65).clamp(0.4, 4.0),
        key_rgb: parse_key_rgb_opt(req.key_color.as_deref()),
        tolerance: req.tolerance.unwrap_or(0.22).clamp(0.05, 0.70),
        min_loop_frames: req.min_loop_frames.unwrap_or(10).clamp(4, 96),
    };

    let res = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let raw_frames = decode_video_to_rgba_frames(&ffmpeg, &input_full, fps, target_w, target_h)?;
        let manifest = write_sprite_clip_package(raw_frames, &opts, &out_full)?;
        Ok(json!({
            "manifest": manifest,
            "manifestPath": format!("{}/sprite-clip.json", out_rel.trim_end_matches('/')),
            "reviewSheetPath": format!("{}/review-sheet.png", out_rel.trim_end_matches('/')),
        }))
    })
    .await;

    match res {
        Ok(Ok(data)) => (StatusCode::OK, Json(json!({ "data": data }))).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Sprite ingest task panicked: {}", e) })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fase2_renders_12s_720p_demo_mp4_via_wgpu_ffmpeg_pipe() {
        let Some(_) = locate_ffmpeg_binary() else {
            println!("[fase2_skip] ffmpeg not found");
            return;
        };
        let out_mp4 = std::env::var("AETHERIA_RIG_DEMO_MP4")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join(format!("aetheria_rig_demo12s_{}.mp4", now_ms())));
        let cleanup = std::env::var("AETHERIA_RIG_DEMO_MP4").is_err();

        let spec = aetheria_rig::demo_12s_film_spec();
        let res = render_rig_film_mp4_sync(spec, None, &out_mp4).expect("12s demo mp4 render");
        println!(
            "[fase2_demo] adapter={} | {}x{} @ {}fps ({} frames, {:.1}s) rendered in {} ms ({:.2} ms/frame) -> {}",
            res.adapter,
            res.width,
            res.height,
            res.fps,
            res.total_frames,
            res.duration_sec,
            res.render_ms,
            res.ms_per_frame,
            res.output_path
        );
        assert_eq!(res.total_frames, 288);
        assert!(out_mp4.is_file());
        let bytes = std::fs::metadata(&out_mp4).expect("mp4 meta").len();
        assert!(bytes > 50_000, "expected non-trivial mp4 size, got {} bytes", bytes);
        if cleanup {
            let _ = std::fs::remove_file(&out_mp4);
        }
    }
}
