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
    /// Optional multi-shot camera & transition timeline (`ShotSequencer`) overriding `scene.sequencer`.
    pub sequencer: Option<crate::sequencer::ShotSequencer>,
    /// Optional post-render lookdev pass chain (`CompositorStack`) overriding `scene.compositor`.
    pub compositor: Option<crate::compositor::CompositorStack>,
    /// Optional branching compositor DAG overriding `scene.compositor_dag` (K-CMP1.4).
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    /// Optional explicit `(time_s, rms)` envelope samples driving facial `ShapeKeyBank` lip-sync.
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
    /// Absolute, workspace-isolated destination `.mp4` path.
    pub output_path: PathBuf,
    /// K-REN23 production offline options for the JolteonCpu backend
    /// (denoise/seed/adaptive/bounces/border/time-limit/tonemap).
    pub offline_options: crate::bridges::jolteon_bridge::OfflineRenderOptions,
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

    if let Some(ref rms) = req.lipsync_rms_track {
        scene.set_lipsync_rms_track(rms.clone(), scene.lipsync_smile_bias);
    } else if scene.lipsync_rms_track.is_empty() && !req.audio_tracks.is_empty() {
        let auto_rms = extract_audio_lipsync_rms(&req.audio_tracks);
        if !auto_rms.is_empty() {
            scene.set_lipsync_rms_track(auto_rms, scene.lipsync_smile_bias);
        }
    }

    let active_seq = req
        .sequencer
        .clone()
        .or_else(|| scene.sequencer.clone())
        .filter(|s| !s.shots.is_empty());
    let active_comp = req.compositor.clone().or_else(|| scene.compositor.clone());
    // Mirror of active_comp resolution for the branching DAG (K-CMP1.4);
    // published onto the scene so the sequenced helper reads one source.
    let active_dag = req
        .compositor_dag
        .clone()
        .or_else(|| scene.compositor_dag.clone());
    if active_dag.is_some() {
        scene.compositor_dag = active_dag.clone();
    }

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
    } else if let Some(ref seq) = active_seq {
        seq.total_duration_s().clamp(0.1, 120.0)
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

        let rgba = if let Some(ref seq) = active_seq {
            match render_sequenced_frame_rgba_ex(
                scene,
                renderer.as_deref_mut(),
                seq,
                active_comp.as_ref(),
                width,
                height,
                req.backend,
                t,
                req.clear_color,
                req.light_dir,
                &req.offline_options,
            ) {
                Ok(out) => out,
                Err(e) => {
                    pipe_err = Some(format!("3D frame {frame_idx} render failed: {e}"));
                    break;
                }
            }
        } else {
            let cam = match &req.camera_end {
                Some(end_cam) => lerp_camera(&req.camera_start, end_cam, u),
                None => req.camera_start.clone(),
            };
            match scene.render_frame_with_backend_raw_ex(
                req.backend,
                renderer.as_deref_mut(),
                width,
                height,
                &cam,
                t,
                req.clear_color,
                req.light_dir,
                &req.offline_options,
            ) {
                Ok((_frame, mut buf, _summary)) => {
                    if let Some(ref comp) = active_comp {
                        if let Err(e) = comp.apply_rgba8(width, height, &mut buf) {
                            pipe_err = Some(format!("3D frame {frame_idx} compositor failed: {e}"));
                            break;
                        }
                    }
                    if let Some(ref dag) = active_dag {
                        if let Err(e) = dag.apply_to_rgba8(
                            width,
                            height,
                            &mut buf,
                            crate::compositor::DagEvalBackend::Cpu,
                        ) {
                            pipe_err = Some(format!("3D frame {frame_idx} compositor DAG failed: {e}"));
                            break;
                        }
                    }
                    buf
                }
                Err(e) => {
                    pipe_err = Some(format!("3D frame {frame_idx} render failed: {e}"));
                    break;
                }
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
    render_sequenced_frame_rgba_ex(
        scene,
        renderer,
        sequencer,
        compositor,
        width,
        height,
        backend,
        t_s,
        clear_color,
        light_dir,
        &crate::bridges::jolteon_bridge::OfflineRenderOptions::default(),
    )
}

/// K-REN23: sequenced frame render with explicit offline options.
#[allow(clippy::too_many_arguments)]
pub fn render_sequenced_frame_rgba_ex(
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
    offline_options: &crate::bridges::jolteon_bridge::OfflineRenderOptions,
) -> Result<Vec<u8>, String> {
    let sample = sequencer
        .sample_at(t_s)
        .ok_or_else(|| "ShotSequencer contains no shots".to_string())?;
    let primary_scene_t = sample.primary_shot.scene_time_offset_s + sample.primary_local_t_s;
    let (_f1, mut rgba, _s1) = scene.render_frame_with_backend_raw_ex(
        backend,
        renderer.as_deref_mut(),
        width,
        height,
        &sample.primary_camera,
        primary_scene_t,
        clear_color,
        light_dir,
        offline_options,
    )?;
    if let Some((_next_idx, next_shot, next_cam, alpha)) = sample.blend_to_next {
        let (_f2, next_rgba, _s2) = scene.render_frame_with_backend_raw_ex(
            backend,
            renderer.as_deref_mut(),
            width,
            height,
            &next_cam,
            next_shot.scene_time_offset_s,
            clear_color,
            light_dir,
            offline_options,
        )?;
        let mut mixed = vec![0u8; rgba.len()];
        crate::sequencer::blend_rgba8_frames(&rgba, &next_rgba, alpha, &mut mixed)?;
        rgba = mixed;
    }
    if let Some(comp) = compositor {
        comp.apply_rgba8(width, height, &mut rgba)?;
    }
    // K-CMP1.4: branching DAG (scene-published by the export entry point)
    // after the legacy pass chain, mirroring the single-shot path.
    if let Some(ref dag) = scene.compositor_dag {
        dag.apply_to_rgba8(
            width,
            height,
            &mut rgba,
            crate::compositor::DagEvalBackend::Cpu,
        )?;
    }
    Ok(rgba)
}

/// Pure-Rust extractor building `(time_s, rms)` lip-sync samples from companion `.levels.json`,
/// PCM16 `.wav` audio, or `.words.json` alignment files next to `AudioTrackSpec` inputs.
pub fn extract_audio_lipsync_rms(tracks: &[AudioTrackSpec]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for tr in tracks {
        let start = tr.start_s.max(0.0);
        let levels_path = tr.path.with_extension("levels.json");
        if levels_path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&levels_path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let fps = val.get("fps").and_then(|v| v.as_f64()).unwrap_or(30.0).max(1.0) as f32;
                    if let Some(arr) = val.get("levels").and_then(|v| v.as_array()) {
                        for (i, item) in arr.iter().enumerate() {
                            if let Some(lvl) = item.as_f64() {
                                out.push((start + (i as f32) / fps, (lvl as f32).clamp(0.0, 1.0)));
                            }
                        }
                        continue;
                    }
                }
            }
        }
        if tr.path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
            let wav_samples = extract_wav_pcm16_rms(&tr.path, start, 30.0);
            if !wav_samples.is_empty() {
                out.extend(wav_samples);
                continue;
            }
        }
        let words_path = tr.path.with_extension("words.json");
        if words_path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&words_path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(arr) = val.get("words").and_then(|v| v.as_array()) {
                        for w in arr {
                            let ws = w.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let we = w.get("end").and_then(|v| v.as_f64()).unwrap_or(ws as f64 + 0.1) as f32;
                            let mid = 0.5 * (ws + we);
                            out.push((start + ws.max(0.0), 0.25));
                            out.push((start + mid.max(0.0), 0.82));
                            out.push((start + we.max(ws), 0.05));
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn extract_wav_pcm16_rms(path: &Path, start_s: f32, fps: f32) -> Vec<(f32, f32)> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Vec::new();
    }
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sample_rate = 24000u32;
    let mut bits_per_sample = 16u16;
    let mut audio_format = 1u16;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(sz).min(bytes.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            let b = &bytes[body_start..body_end];
            audio_format = u16::from_le_bytes([b[0], b[1]]);
            channels = u16::from_le_bytes([b[2], b[3]]).max(1);
            sample_rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]).max(1);
            bits_per_sample = u16::from_le_bytes([b[14], b[15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[body_start..body_end]);
            break;
        }
        pos = body_start.saturating_add(sz + (sz & 1));
    }
    if audio_format != 1 || bits_per_sample != 16 {
        return Vec::new();
    }
    let Some(pcm) = data_slice else {
        return Vec::new();
    };
    let frame_stride = (channels as usize) * 2;
    let samples_per_step = ((sample_rate as f32 / fps.max(1.0)).round() as usize).max(1);
    let mut raw_rms = Vec::new();
    let total_frames = pcm.len() / frame_stride;
    for chunk_start in (0..total_frames).step_by(samples_per_step) {
        let chunk_end = (chunk_start + samples_per_step).min(total_frames);
        let mut sq = 0.0f32;
        let mut n = 0usize;
        for f in chunk_start..chunk_end {
            let off = f * frame_stride;
            let s = i16::from_le_bytes([pcm[off], pcm[off + 1]]) as f32 / 32768.0;
            sq += s * s;
            n += 1;
        }
        let rms = if n > 0 { (sq / n as f32).sqrt() } else { 0.0 };
        raw_rms.push((start_s + (chunk_start as f32) / (sample_rate as f32), rms));
    }
    let peak = raw_rms.iter().map(|&(_, r)| r).fold(0.0f32, f32::max).max(0.04);
    raw_rms
        .into_iter()
        .map(|(t, r)| (t, ((r - 0.008) / peak).clamp(0.0, 1.0)))
        .collect()
}
