//! Native 3D Video Exporter (`UnifiedScene` -> `aetheria-render` / `jolteon-cpu` -> FFmpeg MP4 + Audio/SFX).
//!
//! Closes the production gap between Aetheria's 6 core 3D engines and final video delivery:
//! loops deterministically across `0..duration_s` at `fps`, evaluates `UnifiedScene` (FK/IK/DQS,
//! Motion Core, JoltPhysics, XPBD cloth, Material Core), renders RGBA frames directly via `wgpu`
//! (`aetheria-render`) or CPU OpenPBR (`jolteon-cpu`), and pipes raw RGBA frames straight into
//! FFmpeg alongside optional generic audio/SFX tracks (`.wav`/`.mp3`) — with ZERO HTML/JS or
//! headless browser CDP dependency.

use crate::unified_scene::{RenderBackend, UnifiedScene};
use render_gpu::camera::Camera3D;
use render_gpu::renderer::RigRenderer;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// One generic audio track (voiceover, SFX, or BGM) muxed onto the 3D rendered video timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackSpec {
    /// Absolute, workspace-isolated path to an existing audio file (`.wav`, `.mp3`, `.m4a`, `.ogg`).
    pub path: PathBuf,
    /// Timeline start offset in seconds (`>= 0.0`).
    #[serde(default)]
    pub start_s: f32,
    /// Linear gain multiplier (`0.0..=2.0`, default `1.0`).
    #[serde(default = "default_audio_volume")]
    pub volume: f32,
}

fn default_audio_volume() -> f32 {
    1.0
}

/// Parameters for rendering an animated `UnifiedScene` directly to an H.264 MP4 video file.
#[derive(Debug, Clone)]
pub struct UnifiedVideoRenderRequest {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_s: f32,
    pub backend: RenderBackend,
    pub clear_color: [f32; 4],
    pub light_dir: Vec3,
    pub camera_start: Camera3D,
    /// Optional end camera for smooth camera orbit/dolly interpolation across `0..duration_s`.
    pub camera_end: Option<Camera3D>,
    /// Optional voice/SFX/BGM audio tracks muxed directly onto the output MP4.
    pub audio_tracks: Vec<AudioTrackSpec>,
    /// Absolute, workspace-isolated destination `.mp4` path.
    pub output_path: PathBuf,
}

/// Summary metadata returned after native 3D MP4 encoding succeeds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedVideoRenderResult {
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frame_count: u32,
    pub duration_s: f32,
    pub file_bytes: u64,
    pub audio_tracks_muxed: usize,
    pub backend: String,
    pub encoder: String,
    pub render_ms: u64,
}

fn lerp_camera(a: &Camera3D, b: &Camera3D, u: f32) -> Camera3D {
    let t = u.clamp(0.0, 1.0);
    // Smoothstep easing for natural camera motion
    let s = t * t * (3.0 - 2.0 * t);
    Camera3D {
        eye: a.eye.lerp(b.eye, s),
        target: a.target.lerp(b.target, s),
        up: a.up.lerp(b.up, s).normalize_or_zero(),
        fov_deg: a.fov_deg + (b.fov_deg - a.fov_deg) * s,
        near: a.near + (b.near - a.near) * s,
        far: a.far + (b.far - a.far) * s,
        ortho_height: a.ortho_height,
        roll_deg: a.roll_deg + (b.roll_deg - a.roll_deg) * s,
    }
}

/// Selects the fastest working H.264 encoder supported by `ffmpeg_bin` (cached per binary path).
pub(crate) fn select_h264_encoder(ffmpeg_bin: &Path) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    if !ffmpeg_bin.is_file() {
        return "libx264";
    }
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, &'static str>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = map.lock() {
        if let Some(&cached) = guard.get(ffmpeg_bin) {
            return cached;
        }
    }
    let mut enc_cmd = Command::new(ffmpeg_bin);
    crate::ffmpeg_util::configure_hidden_std_command(&mut enc_cmd);
    enc_cmd
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let encoders_out = enc_cmd
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let mut chosen: &'static str = "libx264";
    if !encoders_out.contains("libx264") {
        for cand in ["h264_nvenc", "h264_amf", "h264_qsv", "h264_mf"] {
            if !encoders_out.contains(cand) {
                continue;
            }
            let mut probe = Command::new(ffmpeg_bin);
            crate::ffmpeg_util::configure_hidden_std_command(&mut probe);
            probe
                .args([
                    "-hide_banner",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black:s=128x128:r=30",
                    "-frames:v",
                    "1",
                    "-vf",
                    "format=nv12",
                    "-c:v",
                    cand,
                    "-f",
                    "null",
                    "-",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if probe.status().map(|s| s.success()).unwrap_or(false) {
                chosen = cand;
                break;
            }
        }
    }
    if let Ok(mut guard) = map.lock() {
        guard.insert(ffmpeg_bin.to_path_buf(), chosen);
    }
    chosen
}

/// Renders `scene` frame-by-frame through `aetheria-render` (`wgpu`) or `jolteon-cpu` and encodes
/// a H.264/AAC `.mp4` directly via FFmpeg raw RGBA pipe (no Chrome CDP, no HTML/JS).
pub fn render_unified_scene_to_mp4(
    scene: &mut UnifiedScene,
    mut renderer: Option<&mut RigRenderer>,
    req: &UnifiedVideoRenderRequest,
) -> Result<UnifiedVideoRenderResult, String> {
    let t0 = Instant::now();

    let ffmpeg_bin = crate::ffmpeg_util::locate_ffmpeg_binary().ok_or_else(|| {
        "[CHECK] FFmpeg binary not found on PATH or bundled runtime; cannot encode 3D MP4"
            .to_string()
    })?;

    // H.264 yuv420p requires even width and height.
    let width = (req.width.clamp(64, 3840) & !1).max(64);
    let height = (req.height.clamp(64, 2160) & !1).max(64);
    let fps = req.fps.clamp(1, 60);
    let duration_s = if req.duration_s.is_finite() && req.duration_s > 0.05 {
        req.duration_s.clamp(0.1, 120.0)
    } else {
        scene.motion_duration_s.clamp(0.5, 120.0)
    };
    let frame_count = ((duration_s * fps as f32).round() as u32).max(2);

    for tr in &req.audio_tracks {
        if !tr.path.is_file() {
            return Err(format!(
                "[CHECK] Audio track file does not exist: {}",
                tr.path.display()
            ));
        }
    }

    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory: {e}"))?;
    }

    let encoder = select_h264_encoder(&ffmpeg_bin);
    let mut cmd = Command::new(&ffmpeg_bin);
    crate::ffmpeg_util::configure_hidden_std_command(&mut cmd);

    let size_arg = format!("{width}x{height}");
    let fps_arg = fps.to_string();

    // Input 0: raw RGBA frames streamed from 3D renderer over stdin
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
        "-video_size",
        &size_arg,
        "-framerate",
        &fps_arg,
        "-i",
        "pipe:0",
    ]);

    // Optional generic audio tracks (inputs 1..=N)
    for tr in &req.audio_tracks {
        cmd.arg("-i").arg(&tr.path);
    }

    // Build audio filtergraph when 1+ audio tracks are supplied
    if !req.audio_tracks.is_empty() {
        let mut fc_parts = Vec::with_capacity(req.audio_tracks.len() + 1);
        let mut mix_inputs = Vec::with_capacity(req.audio_tracks.len());
        for (idx, tr) in req.audio_tracks.iter().enumerate() {
            let input_idx = idx + 1;
            let delay_ms = (tr.start_s.max(0.0) * 1000.0).round() as u64;
            let vol = tr.volume.clamp(0.0, 2.0);
            let label = format!("a{idx}");
            fc_parts.push(format!(
                "[{input_idx}:a]adelay={delay_ms}|{delay_ms},volume={vol:.3}[{label}]"
            ));
            mix_inputs.push(format!("[{label}]"));
        }
        if req.audio_tracks.len() == 1 {
            cmd.args(["-filter_complex", &fc_parts[0]]);
            cmd.args(["-map", "0:v:0", "-map", "[a0]"]);
        } else {
            let mix = format!(
                "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[aout]",
                mix_inputs.join(""),
                req.audio_tracks.len()
            );
            fc_parts.push(mix);
            let filter_complex = fc_parts.join(";");
            cmd.args(["-filter_complex", &filter_complex]);
            cmd.args(["-map", "0:v:0", "-map", "[aout]"]);
        }
        cmd.args(["-c:a", "aac", "-b:a", "192k", "-shortest"]);
    } else {
        cmd.args(["-map", "0:v:0", "-an"]);
    }

    // Video encoder settings
    cmd.args(["-c:v", encoder]);
    if encoder == "libx264" {
        cmd.args(["-preset", "medium", "-crf", "18"]);
    }
    cmd.args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"]);
    cmd.arg(&req.output_path);

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn FFmpeg for 3D video export: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Failed to open FFmpeg stdin pipe".to_string())?;

    let expected_frame_bytes = (width as usize) * (height as usize) * 4;
    let dt = 1.0 / (fps as f32);
    let backend_label = match req.backend {
        RenderBackend::AetheriaWgpu => "wgpu".to_string(),
        RenderBackend::JolteonCpu { path_traced, spp } => {
            format!(
                "jolteon_cpu({},{spp}spp)",
                if path_traced { "path" } else { "fast" }
            )
        }
    };

    let mut pipe_err: Option<String> = None;
    for frame_idx in 0..frame_count {
        let t = (frame_idx as f32) * dt;
        let u = if frame_count > 1 {
            (frame_idx as f32) / ((frame_count - 1) as f32)
        } else {
            0.0
        };

        // Step live physics & XPBD cloth deterministically between frames if enabled
        if frame_idx > 0 {
            if scene.jolt_character.is_some() || scene.jolt_ragdoll.is_some() {
                let _ = scene.step_jolt_physics(1, dt, Vec3::ZERO);
            }
            if !scene.active_cloths.is_empty() {
                let _ = scene.step_cloth(t, 1, dt);
            }
        }

        let cam = match &req.camera_end {
            Some(end_cam) => lerp_camera(&req.camera_start, end_cam, u),
            None => req.camera_start.clone(),
        };

        let (_frame, rgba, _summary) = match scene.render_frame_with_backend(
            req.backend,
            renderer.as_deref_mut(),
            width,
            height,
            &cam,
            t,
            req.clear_color,
            req.light_dir,
        ) {
            Ok(out) => out,
            Err(e) => {
                pipe_err = Some(format!("3D frame {frame_idx} render failed: {e}"));
                break;
            }
        };

        if rgba.len() != expected_frame_bytes {
            pipe_err = Some(format!(
                "3D frame {frame_idx} byte size mismatch: got {}, expected {}",
                rgba.len(),
                expected_frame_bytes
            ));
            break;
        }

        if let Err(e) = stdin.write_all(&rgba) {
            pipe_err = Some(format!("FFmpeg stdin pipe write failed at frame {frame_idx}: {e}"));
            break;
        }
    }

    // Close stdin so FFmpeg flushes and finalizes the MP4 moov atom.
    drop(stdin);

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for FFmpeg process: {e}"))?;

    if let Some(err) = pipe_err {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(if stderr.trim().is_empty() {
            err
        } else {
            format!("{err}\nFFmpeg stderr: {}", stderr.trim())
        });
    }

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "FFmpeg 3D MP4 encoding failed (exit {:?}): {}",
            output.status.code(),
            stderr.trim()
        ));
    }

    let meta = std::fs::metadata(&req.output_path)
        .map_err(|e| format!("Rendered MP4 missing after FFmpeg exit: {e}"))?;
    if meta.len() < 128 {
        return Err(format!(
            "Rendered MP4 is unexpectedly small ({} bytes)",
            meta.len()
        ));
    }

    Ok(UnifiedVideoRenderResult {
        output_path: req.output_path.to_string_lossy().to_string(),
        width,
        height,
        fps,
        frame_count,
        duration_s: (frame_count as f32) / (fps as f32),
        file_bytes: meta.len(),
        audio_tracks_muxed: req.audio_tracks.len(),
        backend: backend_label,
        encoder: encoder.to_string(),
        render_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Evaluates a single frame through [`crate::sequencer::ShotSequencer`] + optional [`crate::compositor::CompositorStack`],
/// supporting multi-shot cuts, cross-dissolve blending, and post-render look-dev grading.
pub fn render_sequenced_frame_rgba(
    scene: &mut UnifiedScene,
    mut renderer: Option<&mut RigRenderer>,
    sequencer: &crate::sequencer::ShotSequencer,
    compositor: Option<&crate::compositor::CompositorStack>,
    width: u32,
    height: u32,
    backend: RenderBackend,
    t_s: f32,
    clear_color: [f32; 4],
    light_dir: Vec3,
) -> Result<Vec<u8>, String> {
    let sample = sequencer
        .sample_at(t_s)
        .ok_or_else(|| "ShotSequencer contains no shots".to_string())?;
    let primary_scene_t = sample.primary_shot.scene_time_offset_s + sample.primary_local_t_s;
    let (_f1, mut rgba, _s1) = scene.render_frame_with_backend(
        backend,
        renderer.as_deref_mut(),
        width,
        height,
        &sample.primary_camera,
        primary_scene_t,
        clear_color,
        light_dir,
    )?;
    if let Some((_next_idx, next_shot, next_cam, alpha)) = sample.blend_to_next {
        let (_f2, next_rgba, _s2) = scene.render_frame_with_backend(
            backend,
            renderer.as_deref_mut(),
            width,
            height,
            &next_cam,
            next_shot.scene_time_offset_s,
            clear_color,
            light_dir,
        )?;
        let mut mixed = vec![0u8; rgba.len()];
        crate::sequencer::blend_rgba8_frames(&rgba, &next_rgba, alpha, &mut mixed)?;
        rgba = mixed;
    }
    if let Some(comp) = compositor {
        comp.apply_rgba8(width, height, &mut rgba)?;
    }
    Ok(rgba)
}
