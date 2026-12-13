//! Local pure-Rust Native 3D Video rendering Tauri command (`UnifiedScene` -> `wgpu`/`jolteon-cpu` -> FFmpeg MP4/AAC).

/// Renders a registered 3D `UnifiedScene` directly to MP4 via `aetheria-render` / `jolteon-cpu` + FFmpeg.
#[tauri::command]
pub async fn render_nexus_video(
    props_json: Option<String>,
    output_path: Option<String>,
) -> Result<serde_json::Value, String> {
    let parsed_props: serde_json::Value = props_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));

    let scene_id = parsed_props
        .get("sceneId")
        .or_else(|| parsed_props.get("scene_id"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Legacy 2D HTML/Chrome-CDP video render is retired. Pass `sceneId` (from UnifiedScene) in `props_json` to render native 3D MP4.".to_string()
        })?
        .to_string();

    let workspace_dir = parsed_props
        .get("workspaceDir")
        .or_else(|| parsed_props.get("directory"))
        .and_then(serde_json::Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(aetheria_engine::desktop::get_active_workspace_root);

    let effective_ws = workspace_dir
        .as_deref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| aetheria_engine::paths::aetheria_dot_dir().join("scratch"));

    let resolved_output = aetheria_engine::tool::render::resolve_render_output_path(
        &effective_ws,
        output_path.as_deref(),
    )?;
    let rel_out = resolved_output
        .strip_prefix(&effective_ws)
        .unwrap_or(&resolved_output)
        .to_string_lossy()
        .replace('\\', "/");

    let req = aetheria_engine::studio::unified_scene_bridge::UnifiedRenderVideoRequest {
        scene_id,
        output_path: rel_out,
        workspace_dir,
        width: parsed_props
            .get("width")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32),
        height: parsed_props
            .get("height")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32),
        fps: parsed_props
            .get("fps")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32),
        duration_s: parsed_props
            .get("durationSec")
            .or_else(|| parsed_props.get("duration"))
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        backend: parsed_props
            .get("backend")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        path_traced: false,
        spp: parsed_props.get("spp").and_then(serde_json::Value::as_u64).map(|v| v as u32),
        camera_orbit_deg: parsed_props
            .get("cameraOrbitDeg")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(25.0) as f32,
        camera_end_orbit_deg: parsed_props
            .get("cameraEndOrbitDeg")
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32),
        camera_pitch_deg: None,
        camera_distance: None,
        camera_pan: None,
        audio_tracks: Vec::new(),
        sequencer: None,
        compositor: None,
        compositor_dag: parsed_props
            .get("compositorDag")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        mastering: parsed_props
            .get("mastering")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        lipsync_rms_track: None,
        engine: parsed_props.get("engine").and_then(serde_json::Value::as_str).map(str::to_string),
        denoise: parsed_props.get("denoise").and_then(serde_json::Value::as_str).map(str::to_string),
        seed: parsed_props.get("seed").and_then(serde_json::Value::as_u64).map(|v| v as u32),
        adaptive_threshold: parsed_props.get("adaptiveThreshold").and_then(serde_json::Value::as_f64).map(|v| v as f32),
        max_bounces: parsed_props.get("maxBounces").and_then(serde_json::Value::as_u64).map(|v| v as u32),
        time_limit_s: parsed_props.get("timeLimitS").and_then(serde_json::Value::as_f64).map(|v| v as f32),
        border: parsed_props.get("border").and_then(|v| {
            let vals: Vec<f64> = v.as_array()?.iter().filter_map(serde_json::Value::as_f64).collect();
            (vals.len() == 4).then(|| [vals[0] as f32, vals[1] as f32, vals[2] as f32, vals[3] as f32])
        }),
        tonemap: parsed_props.get("tonemap").and_then(serde_json::Value::as_str).map(str::to_string),
        exposure_ev: parsed_props.get("exposureEv").and_then(serde_json::Value::as_f64).map(|v| v as f32),
    };

    let done = tokio::task::spawn_blocking(move || {
        aetheria_engine::studio::unified_scene_bridge::render_registered_scene_video_sync(req)
    })
    .await
    .map_err(|e| format!("3D MP4 render task panicked: {}", e))?
    .map_err(|(_status, msg)| msg)?;

    Ok(serde_json::json!({
        "success": true,
        "stdout": format!(
            "Rendered {} frames ({}x{} @ {}fps) to {}",
            done.frame_count, done.width, done.height, done.fps, done.output_path
        ),
        "outputPath": done.output_path
    }))
}
