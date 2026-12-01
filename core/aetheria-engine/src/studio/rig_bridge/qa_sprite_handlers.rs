//! HTTP handlers for quantitative motion QA (`POST /api/studio/rig/qa`) and
//! pure-Rust `video2dsprite` clip ingestion (`POST /api/studio/rig/sprite-ingest`).

use aetheria_rig::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, render_travel_qa_strip_png,
    write_sprite_clip_package, RgbaFrame, RigFilmSpec, RigRenderer, RigScene, SpriteIngestOptions,
};
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::paths::{contains_path, locate_ffmpeg_binary};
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
                aetheria_rig::RenderProfile::NprV2,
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

pub(crate) fn parse_key_rgb_opt(raw: Option<&str>) -> Option<[u8; 3]> {
    let s = raw?.trim().trim_start_matches('#');
    if s.eq_ignore_ascii_case("auto") || s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

pub(crate) fn decode_video_to_rgba_frames(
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
