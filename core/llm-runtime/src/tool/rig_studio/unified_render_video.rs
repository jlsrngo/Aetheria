//! `unified_render_video` action.
use serde_json::{json, Value};

use super::args::forma_str_arg;

pub(crate) fn execute_unified_render_video_action(workspace_dir: &str, args: &Value) -> Value {
    let Some(scene_id) = forma_str_arg(args, "sceneId") else {
        return json!({ "ok": false, "error": "[CHECK] `unified_render_video` requires `sceneId`" });
    };
    let output_path = forma_str_arg(args, "outputPath")
        .unwrap_or("output/unified_3d.mp4")
        .to_string();
    let audio_tracks: Vec<crate::tool::render::UnifiedAudioTrackInput> = args
        .get("audioTracks")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let req = crate::tool::render::UnifiedRenderVideoRequest {
        scene_id: scene_id.to_string(),
        output_path,
        workspace_dir: Some(workspace_dir.to_string()),
        width: args.get("width").and_then(Value::as_u64).map(|v| v as u32),
        height: args.get("height").and_then(Value::as_u64).map(|v| v as u32),
        fps: args.get("fps").and_then(Value::as_u64).map(|v| v as u32),
        duration_s: args
            .get("duration")
            .or_else(|| args.get("durationS"))
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        backend: forma_str_arg(args, "backend").map(str::to_string),
        path_traced: args
            .get("pathTraced")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        spp: args.get("spp").and_then(Value::as_u64).map(|v| v as u32),
        camera_orbit_deg: args
            .get("cameraOrbitDeg")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        camera_end_orbit_deg: args
            .get("cameraEndOrbitDeg")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_pitch_deg: args
            .get("cameraPitchDeg")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_distance: args
            .get("cameraDistance")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_pan: None,
        audio_tracks,
        sequencer: args
            .get("sequencer")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        compositor: args
            .get("compositor")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        compositor_dag: args
            .get("compositorDag")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        mastering: args
            .get("mastering")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        lipsync_rms_track: args
            .get("lipsyncRmsTrack")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        engine: forma_str_arg(args, "engine").map(str::to_string),
        denoise: forma_str_arg(args, "denoise").map(str::to_string),
        seed: args.get("seed").and_then(Value::as_u64).map(|v| v as u32),
        adaptive_threshold: args.get("adaptiveThreshold").and_then(Value::as_f64).map(|v| v as f32),
        max_bounces: args.get("maxBounces").and_then(Value::as_u64).map(|v| v as u32),
        time_limit_s: args.get("timeLimitS").and_then(Value::as_f64).map(|v| v as f32),
        border: args.get("border").and_then(|v| {
            let vals: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
            (vals.len() == 4).then(|| [vals[0] as f32, vals[1] as f32, vals[2] as f32, vals[3] as f32])
        }),
        tonemap: forma_str_arg(args, "tonemap").map(str::to_string),
        exposure_ev: args.get("exposureEv").and_then(Value::as_f64).map(|v| v as f32),
    };

    match crate::tool::render::render_registered_scene_video_sync(req) {
        Ok(res) => json!({
            "ok": true,
            "data": res
        }),
        Err((_, err)) => json!({
            "ok": false,
            "error": err
        }),
    }
}
