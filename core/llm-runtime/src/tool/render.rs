//! Native 3D Video Render Tool for Nexus AI Agent (`UnifiedScene` -> `wgpu`/`jolteon-cpu` -> FFmpeg MP4/AAC).
//!
//! Renders a registered 3D `UnifiedScene` directly into an H.264/AAC `.mp4` on disk inside the
//! active workspace (zero Chrome/Edge CDP, zero HTML/JS).

use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;

pub use super::render_command::{
    optimal_render_concurrency, resolve_render_output_path, RenderOptions, DEFAULT_COMPOSITION,
};
use crate::paths::{contains_path, resolve_workspace_root};
use crate::session::message::emit_event;
use crate::tool::path_guard::resolve_isolated_path;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedAudioTrackInput {
    pub path: String,
    #[serde(default)]
    pub start_s: f32,
    #[serde(default = "default_track_volume")]
    pub volume: f32,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub duck: Option<bool>,
    #[serde(default)]
    pub loudnorm: Option<bool>,
}

fn default_track_volume() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedRenderVideoRequest {
    pub scene_id: String,
    pub output_path: String,
    pub workspace_dir: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub duration_s: Option<f32>,
    pub backend: Option<String>,
    #[serde(default)]
    pub path_traced: bool,
    pub spp: Option<u32>,
    #[serde(default)]
    pub camera_orbit_deg: f32,
    pub camera_end_orbit_deg: Option<f32>,
    pub camera_pitch_deg: Option<f32>,
    pub camera_distance: Option<f32>,
    pub camera_pan: Option<[f32; 2]>,
    #[serde(default)]
    pub audio_tracks: Vec<UnifiedAudioTrackInput>,
    #[serde(default)]
    pub sequencer: Option<scene_core::sequencer::ShotSequencer>,
    #[serde(default)]
    pub compositor: Option<scene_core::compositor::CompositorStack>,
    /// Branching compositor DAG applied per frame (K-CMP18).
    #[serde(default)]
    pub compositor_dag: Option<scene_core::compositor::CompositorDag>,
    /// Production mastering settings (K-CMP17.1/K-CMP18).
    #[serde(default)]
    pub mastering: Option<scene_core::video_export::MasteringSettings>,
    #[serde(default)]
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
    // K-REN23 production render controls.
    /// Engine selector: `eevee_gpu` | `cycles_cpu` | `cycles_gpu` (pending K-REN2).
    #[serde(default)]
    pub engine: Option<String>,
    pub denoise: Option<String>,
    pub seed: Option<u32>,
    pub adaptive_threshold: Option<f32>,
    pub max_bounces: Option<u32>,
    pub time_limit_s: Option<f32>,
    pub border: Option<[f32; 4]>,
    pub tonemap: Option<String>,
    pub exposure_ev: Option<f32>,
}

/// Resolves the LLM `engine` selector to `(backend, path_traced)` (K-REN23).
/// `cycles_gpu` fails loudly until the GPU wavefront backend lands (K-REN2)
/// instead of silently falling back to a different engine.
pub fn resolve_render_engine(
    engine: Option<&str>,
    backend: Option<&str>,
    path_traced: bool,
) -> Result<(Option<String>, bool), String> {
    let Some(engine) = engine.map(str::trim).filter(|e| !e.is_empty()) else {
        return Ok((backend.map(str::to_string), path_traced));
    };
    match engine.to_ascii_lowercase().as_str() {
        "eevee_gpu" | "wgpu" | "aetheria_wgpu" => Ok((None, false)),
        "cycles_cpu" | "cycles" | "jolteon" | "jolteon_cpu" => Ok((Some("jolteon".to_string()), true)),
        "cycles_gpu" => Err(
            "[CHECK] engine 'cycles_gpu' (GPU wavefront path tracing, K-REN2) is not available yet; use 'cycles_cpu' or 'eevee_gpu'"
                .to_string(),
        ),
        other => Err(format!(
            "[CHECK] unknown render engine '{other}' (use eevee_gpu|cycles_cpu|cycles_gpu)"
        )),
    }
}

/// Shared synchronous 3D -> FFmpeg MP4 video exporter for both HTTP `/api/studio/unified/render-video`
/// and LLM tools (`render_video` / `rig_studio`), enforcing strict workspace isolation.
pub fn render_registered_scene_video_sync(
    req: UnifiedRenderVideoRequest,
) -> Result<scene_core::video_export::UnifiedVideoRenderResult, (StatusCode, String)> {
    let ws_root = resolve_workspace_root(req.workspace_dir.as_deref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let ws_str = ws_root.to_string_lossy().to_string();

    let rel_out = req.output_path.trim();
    if rel_out.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "[CHECK] outputPath is required for 3D MP4 export".to_string(),
        ));
    }
    let output_path = resolve_isolated_path(&ws_str, rel_out)
        .ok()
        .filter(|p| contains_path(&ws_root, p))
        .ok_or_else(|| {
            (
                StatusCode::FORBIDDEN,
                format!("Export path '{}' escapes isolated workspace", rel_out),
            )
        })?;

    let mut audio_tracks = Vec::with_capacity(req.audio_tracks.len());
    for tr in &req.audio_tracks {
        let p = resolve_isolated_path(&ws_str, tr.path.trim())
            .ok()
            .filter(|p| contains_path(&ws_root, p))
            .ok_or_else(|| {
                (
                    StatusCode::FORBIDDEN,
                    format!("Audio track path '{}' escapes isolated workspace", tr.path),
                )
            })?;
        audio_tracks.push(scene_core::video_export::AudioTrackSpec {
            path: p,
            start_s: tr.start_s,
            volume: tr.volume,
            kind: tr.kind.clone(),
            duck: tr.duck,
            loudnorm: tr.loudnorm,
        });
    }

    let (backend, path_traced) = resolve_render_engine(req.engine.as_deref(), req.backend.as_deref(), req.path_traced)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    scene_core::scene_registry::render_registered_scene_video_on_disk(
        scene_core::scene_registry::RegisteredVideoExportParams {
            scene_id: req.scene_id,
            output_path,
            width: req.width,
            height: req.height,
            fps: req.fps,
            duration_s: req.duration_s,
            backend,
            path_traced,
            spp: req.spp,
            denoise: req.denoise.clone(),
            seed: req.seed,
            adaptive_threshold: req.adaptive_threshold,
            max_bounces: req.max_bounces,
            time_limit_s: req.time_limit_s,
            border: req.border,
            tonemap: req.tonemap.clone(),
            exposure_ev: req.exposure_ev,
            camera_orbit_deg: req.camera_orbit_deg,
            camera_end_orbit_deg: req.camera_end_orbit_deg,
            camera_pitch_deg: req.camera_pitch_deg,
            camera_distance: req.camera_distance,
            camera_pan: req.camera_pan,
            audio_tracks,
            sequencer: req.sequencer,
            compositor: req.compositor,
            compositor_dag: req.compositor_dag,
            mastering: req.mastering,
            lipsync_rms_track: req.lipsync_rms_track,
        },
    )
    .map_err(|(code, msg)| {
        let status = match code {
            404 => StatusCode::NOT_FOUND,
            403 => StatusCode::FORBIDDEN,
            500 => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, msg)
    })
}

pub fn render_video_tool_definition() -> Value {
    let audio_tracks_schema = json!({
        "type": "array",
        "description": "Optional workspace-relative audio tracks (VO/BGM/SFX) muxed via FFmpeg at 48kHz with VO->BGM sidechain ducking and EBU R128 -16 LUFS loudnorm.",
        "items": {
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "start_sec": { "type": "number" },
                "volume": { "type": "number" },
                "kind": { "type": "string", "enum": ["vo", "bgm", "sfx"] },
                "duck": { "type": "boolean" },
                "loudnorm": { "type": "boolean" }
            },
            "required": ["path"]
        }
    });
    json!({
        "type": "function",
        "function": {
            "name": "render_video",
            "description": "Renders a registered 3D UnifiedScene directly into a native H.264/AAC MP4 file on disk via wgpu/jolteon-cpu + FFmpeg (zero Chrome/Edge CDP, zero HTML/JS). ONLY call this tool when the user explicitly requests exporting a video to MP4.",
            "parameters": {
                "type": "object",
                "properties": {
                    "scene_id": {
                        "type": "string",
                        "description": "Registered UnifiedScene ID (from `rig_studio` / `POST /api/studio/unified/build`)."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Optional destination MP4 path, resolved against the active workspace (e.g. 'output/video.mp4')."
                    },
                    "width": { "type": "integer", "description": "Output video width in pixels (default 1280)." },
                    "height": { "type": "integer", "description": "Output video height in pixels (default 720)." },
                    "fps": { "type": "integer", "description": "Frames per second (default 30)." },
                    "duration": { "type": "number", "description": "Duration in seconds (defaults to scene motion duration)." },
                    "backend": { "type": "string", "description": "Render backend ('wgpu' or 'jolteon', default 'wgpu')." },
                    "engine": { "type": "string", "enum": ["eevee_gpu", "cycles_cpu", "cycles_gpu"], "description": "Production engine selector (K-REN23): eevee_gpu = real-time wgpu, cycles_cpu = Jolteon path-traced (spp up to 8192), cycles_gpu = reserved (not yet available)." },
                    "spp": { "type": "integer", "description": "Samples per pixel for the Cycles CPU backend (default 1, max 8192)." },
                    "denoise": { "type": "string", "enum": ["off", "fast_3x3", "atrous_5x5", "oidn_quality"], "description": "Denoiser mode for Cycles CPU renders." },
                    "seed": { "type": "integer", "description": "Sampling seed for deterministic Cycles renders." },
                    "adaptive_threshold": { "type": "number", "description": "Adaptive sampling relative-error threshold (0 = off)." },
                    "max_bounces": { "type": "integer", "description": "Maximum path bounces for Cycles renders." },
                    "time_limit_s": { "type": "number", "description": "Wall-clock render time limit in seconds (0/omitted = none)." },
                    "border": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "Normalized render border [x0,y0,x1,y1] in 0..=1 (Cycles CPU)." },
                    "tonemap": { "type": "string", "description": "View transform for Cycles CPU ('agx', 'agx_punchy', 'agx_high_contrast', 'pbr_neutral', 'aces_fitted', 'filmic', 'standard')." },
                    "exposure_ev": { "type": "number", "description": "Exposure compensation in EV stops for Cycles CPU renders." },
                    "camera_orbit_deg": { "type": "number", "description": "Start camera orbit angle in degrees (default 25)." },
                    "camera_end_orbit_deg": { "type": "number", "description": "Optional end camera orbit angle in degrees for smooth camera pan." },
                    "audio_tracks": audio_tracks_schema,
                    "sequencer": {
                        "type": "object",
                        "description": "Optional ShotSequencer timeline (`{ shots: [...] }`) for multi-shot cuts and cross-dissolves."
                    },
                    "compositor": {
                        "type": "object",
                        "description": "Optional CompositorStack (`{ enabled, passes }`) for bloom, color grade, and vignette."
                    },
                    "compositor_dag": {
                        "type": "object",
                        "description": "Optional branching CompositorDag (K-CMP18): `{ nodes: [{id, kind, ...}], links: [{fromNode, fromSocket, toNode, toSocket}] }` applied per frame after the 3D render (validated before rendering)."
                    },
                    "mastering": {
                        "type": "object",
                        "description": "Optional production mastering settings (K-CMP17.1/K-CMP18): `{ container: mp4|mkv|mov|webm, codec: h264|h265|av1|vp9|pro_res422|pro_res4444|dnx_hr|ffv1, bitDepth: eight|ten, crf, preset, twoPass, colorSpace: bt709|bt2020|p3display }`. Output extension must match the container."
                    }
                },
                "required": ["scene_id"]
            }
        }
    })
}

pub async fn execute_render_video_with_progress(
    session_id: &str,
    assistant_msg_id: &str,
    call_id: &str,
    workspace_dir: &str,
    arguments: &Value,
) -> Value {
    let scene_id = arguments
        .get("scene_id")
        .or_else(|| arguments.get("sceneId"))
        .or_else(|| arguments.get("composition_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty());

    let Some(scene_id) = scene_id else {
        return json!({
            "error": "[CHECK] 'scene_id' (from a built UnifiedScene) is required for native 3D render_video."
        });
    };

    let effective_ws = if workspace_dir.trim().is_empty() {
        crate::paths::get_active_workspace_root()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::paths::aetheria_dot_dir().join("scratch"))
    } else {
        PathBuf::from(workspace_dir)
    };
    let effective_ws_str = effective_ws.to_string_lossy().to_string();

    let raw_out = arguments
        .get("output_path")
        .or_else(|| arguments.get("outputPath"))
        .and_then(Value::as_str);
    let abs_out = match resolve_render_output_path(&effective_ws, raw_out) {
        Ok(p) => p,
        Err(err) => return json!({ "error": err }),
    };
    let rel_out = abs_out
        .strip_prefix(&effective_ws)
        .unwrap_or(&abs_out)
        .to_string_lossy()
        .replace('\\', "/");

    let width = arguments.get("width").and_then(Value::as_u64).map(|v| v as u32);
    let height = arguments.get("height").and_then(Value::as_u64).map(|v| v as u32);
    let fps = arguments.get("fps").and_then(Value::as_u64).map(|v| v as u32);
    let duration_s = arguments
        .get("duration")
        .or_else(|| arguments.get("durationSec"))
        .and_then(Value::as_f64)
        .map(|v| v as f32);
    let backend = arguments
        .get("backend")
        .and_then(Value::as_str)
        .map(str::to_string);
    let engine = arguments
        .get("engine")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Err(e) = resolve_render_engine(engine.as_deref(), backend.as_deref(), false) {
        return json!({ "error": e });
    }
    let spp = arguments.get("spp").and_then(Value::as_u64).map(|v| v as u32);
    let denoise = arguments.get("denoise").and_then(Value::as_str).map(str::to_string);
    let seed = arguments.get("seed").and_then(Value::as_u64).map(|v| v as u32);
    let adaptive_threshold = arguments.get("adaptive_threshold").or_else(|| arguments.get("adaptiveThreshold")).and_then(Value::as_f64).map(|v| v as f32);
    let max_bounces = arguments.get("max_bounces").or_else(|| arguments.get("maxBounces")).and_then(Value::as_u64).map(|v| v as u32);
    let time_limit_s = arguments.get("time_limit_s").or_else(|| arguments.get("timeLimitS")).and_then(Value::as_f64).map(|v| v as f32);
    let exposure_ev = arguments.get("exposure_ev").or_else(|| arguments.get("exposureEv")).and_then(Value::as_f64).map(|v| v as f32);
    let tonemap = arguments.get("tonemap").and_then(Value::as_str).map(str::to_string);
    let border = match arguments.get("border") {
        Some(v) => {
            let arr: Option<Vec<f64>> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect());
            match arr {
                Some(vals) if vals.len() == 4 => Some([vals[0] as f32, vals[1] as f32, vals[2] as f32, vals[3] as f32]),
                _ => return json!({ "error": "[CHECK] 'border' must be an array of 4 numbers [x0,y0,x1,y1]" }),
            }
        }
        None => None,
    };
    let orbit_deg = arguments
        .get("camera_orbit_deg")
        .or_else(|| arguments.get("cameraOrbitDeg"))
        .and_then(Value::as_f64)
        .unwrap_or(25.0) as f32;
    let end_orbit_deg = arguments
        .get("camera_end_orbit_deg")
        .or_else(|| arguments.get("cameraEndOrbitDeg"))
        .and_then(Value::as_f64)
        .map(|v| v as f32);

    let mut audio_tracks = Vec::new();
    if let Some(arr) = arguments
        .get("audio_tracks")
        .or_else(|| arguments.get("audioTracks"))
        .and_then(Value::as_array)
    {
        for item in arr {
            let Some(rel) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            audio_tracks.push(UnifiedAudioTrackInput {
                path: rel.to_string(),
                start_s: item
                    .get("start_sec")
                    .or_else(|| item.get("startSec"))
                    .or_else(|| item.get("startS"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32,
                volume: item.get("volume").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                kind: item.get("kind").and_then(Value::as_str).map(str::to_string),
                duck: item.get("duck").and_then(Value::as_bool),
                loudnorm: item.get("loudnorm").and_then(Value::as_bool),
            });
        }
    }

    emit_event(
        workspace_dir,
        "session.next.tool.progress",
        json!({
            "sessionID": session_id,
            "messageID": assistant_msg_id,
            "id": call_id,
            "callID": call_id,
            "tool": "render_video",
            "name": "render_video",
            "preview": format!("Rendering 3D scene '{}' ({}x{} @ {}fps)...", scene_id, width.unwrap_or(1280), height.unwrap_or(720), fps.unwrap_or(30)),
            "percent": 10
        }),
    );

    let sequencer: Option<scene_core::sequencer::ShotSequencer> = arguments
        .get("sequencer")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let compositor: Option<scene_core::compositor::CompositorStack> = arguments
        .get("compositor")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    // K-CMP18: branching DAG + mastering (strict parse + validate).
    let compositor_dag: Option<scene_core::compositor::CompositorDag> =
        match arguments.get("compositor_dag").or_else(|| arguments.get("compositorDag")) {
            Some(v) => match serde_json::from_value::<scene_core::compositor::CompositorDag>(v.clone()) {
                Ok(dag) => {
                    if let Err(e) = dag.validate() {
                        return json!({ "error": format!("CompositorDag validation failed: {e}") });
                    }
                    Some(dag)
                }
                Err(e) => {
                    return json!({ "error": format!("[CHECK] 'compositor_dag' parse failed: {e}") })
                }
            },
            None => None,
        };
    let mastering: Option<scene_core::video_export::MasteringSettings> =
        match arguments.get("mastering") {
            Some(v) => match serde_json::from_value::<scene_core::video_export::MasteringSettings>(v.clone()) {
                Ok(m) => {
                    if let Err(e) = m.validate() {
                        return json!({ "error": format!("Mastering validation failed: {e}") });
                    }
                    Some(m)
                }
                Err(e) => {
                    return json!({ "error": format!("[CHECK] 'mastering' parse failed: {e}") })
                }
            },
            None => None,
        };

    let req = UnifiedRenderVideoRequest {
        scene_id: scene_id.to_string(),
        output_path: rel_out,
        workspace_dir: Some(effective_ws_str),
        width,
        height,
        fps,
        duration_s,
        backend,
        path_traced: false,
        spp,
        denoise,
        seed,
        adaptive_threshold,
        max_bounces,
        time_limit_s,
        border,
        tonemap,
        exposure_ev,
        engine,
        camera_orbit_deg: orbit_deg,
        camera_end_orbit_deg: end_orbit_deg,
        camera_pitch_deg: None,
        camera_distance: None,
        camera_pan: None,
        audio_tracks,
        sequencer,
        compositor,
        compositor_dag,
        mastering,
        lipsync_rms_track: None,
    };

    let res = tokio::task::spawn_blocking(move || render_registered_scene_video_sync(req)).await;

    match res {
        Ok(Ok(done)) => {
            emit_event(
                workspace_dir,
                "session.next.tool.progress",
                json!({
                    "sessionID": session_id,
                    "messageID": assistant_msg_id,
                    "id": call_id,
                    "callID": call_id,
                    "tool": "render_video",
                    "name": "render_video",
                    "preview": format!("Rendered 3D scene '{}' ({} frames)", scene_id, done.frame_count),
                    "percent": 100,
                    "renderedFrames": done.frame_count,
                    "totalFrames": done.frame_count
                }),
            );
            json!({
                "success": true,
                "message": "3D UnifiedScene rendered to MP4 successfully via native wgpu/jolteon + FFmpeg.",
                "sceneId": scene_id,
                "outputPath": done.output_path,
                "totalFrames": done.frame_count,
                "fps": done.fps,
                "width": done.width,
                "height": done.height,
                "durationSec": done.duration_s,
                "backend": done.backend,
                "encoder": done.encoder,
                "audioTracksMuxed": done.audio_tracks_muxed,
                "fileBytes": done.file_bytes,
                "renderMs": done.render_ms
            })
        }
        Ok(Err((_status, msg))) => json!({ "error": format!("3D MP4 render failed: {}", msg) }),
        Err(join_err) => json!({ "error": format!("3D MP4 render task panicked: {}", join_err) }),
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_render_engine;
    use super::resolve_render_output_path;
    use std::path::Path;

    #[test]
    fn kmot_ren23_engine_resolution_and_gpu_rejection() {
        // No engine selector: legacy backend/path_traced pass through.
        assert_eq!(resolve_render_engine(None, Some("jolteon"), false).unwrap(), (Some("jolteon".to_string()), false));
        assert_eq!(resolve_render_engine(None, None, true).unwrap(), (None, true));
        // Named engines.
        assert_eq!(resolve_render_engine(Some("eevee_gpu"), None, true).unwrap(), (None, false));
        assert_eq!(resolve_render_engine(Some("cycles_cpu"), None, false).unwrap(), (Some("jolteon".to_string()), true));
        // cycles_gpu is an explicit [CHECK], never a silent fallback.
        let err = resolve_render_engine(Some("cycles_gpu"), None, false).unwrap_err();
        assert!(err.contains("[CHECK]") && err.contains("cycles_gpu"), "{err}");
        assert!(resolve_render_engine(Some("metropolis"), None, false).is_err());
    }

    #[test]
    fn test_resolve_render_output_path_stays_in_active_workspace() {
        let ws = Path::new("D:\\Projects\\MyVideo");
        let p1 = resolve_render_output_path(ws, Some("export/final.mp4")).unwrap();
        assert_eq!(p1, ws.join("export").join("final.mp4"));

        let p2 = resolve_render_output_path(ws, None).unwrap();
        assert!(p2.starts_with(ws.join("output")));
        assert!(p2.to_string_lossy().ends_with(".mp4"));

        assert!(resolve_render_output_path(ws, Some("../../outside.mp4")).is_err());

        #[cfg(windows)]
        let abs_evil = "C:\\Windows\\Temp\\evil.mp4";
        #[cfg(not(windows))]
        let abs_evil = "/tmp/evil.mp4";
        assert!(resolve_render_output_path(ws, Some(abs_evil)).is_err());
    }
}
