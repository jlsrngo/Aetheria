//! Decoupled assembly pipeline (`scene_core::assembly`, K-WF14):
//! Image Sequence (Tahap 8) → Compositor (`R_DOCOMP`) → VSE
//! (`R_SEQUENCER`) → final master video, without re-rendering 3D
//! and without the pipe exporter's hard 120 s duration cap.

use crate::compositor::{DagEvalBackend, DagEvalContext, FloatImage};
use crate::sequencer::strips::{Strip, StripKind, StripStack};
use crate::video_export::{
    AudioTrackSpec, ImageSequenceFormat, MasteringContainer, MasteringSettings,
    UnifiedVideoRenderResult,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Lists numbered sequence frames in `directory` for `format`,
/// sorted by frame number (K-WF14). Non-matching files are ignored;
/// an empty result is `[CHECK]`.
pub fn list_sequence_frames(
    directory: &Path,
    format: ImageSequenceFormat,
) -> Result<Vec<(i32, PathBuf)>, String> {
    let ext = format.extension();
    let read = std::fs::read_dir(directory).map_err(|e| {
        format!("[CHECK] sequence directory {} unreadable: {e}", directory.display())
    })?;
    let mut out: Vec<(i32, PathBuf)> = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some(ext) {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if let Ok(n) = stem.parse::<i32>() {
            out.push((n, path));
        }
    }
    out.sort();
    if out.is_empty() {
        return Err(format!(
            "[CHECK] no .{ext} sequence frames found in {}",
            directory.display()
        ));
    }
    Ok(out)
}

/// Loads one sequence frame (PNG via image crate, EXR via the DAG
/// image loader, DPX via image crate fallback) (K-WF14).
pub fn load_sequence_frame(path: &Path, format: ImageSequenceFormat) -> Result<FloatImage, String> {
    match format {
        ImageSequenceFormat::Exr => {
            crate::compositor::dag::load_image_file("assembly", &path.to_string_lossy())
        }
        _ => {
            let img = image::open(path)
                .map_err(|e| format!("[CHECK] sequence frame {} decode failed: {e}", path.display()))?;
            let rgba = img.to_rgba32f();
            let (w, h) = (rgba.width(), rgba.height());
            Ok(FloatImage {
                width: w,
                height: h,
                data: rgba.into_raw(),
            })
        }
    }
}

/// Builds a VSE stack from sequence runs (K-WF14 `R_SEQUENCER`):
/// consecutive frame numbers merge into one Image strip each;
/// timeline frames normalize so the first frame lands at 0.
pub fn build_vse_stack(
    frames: &[(i32, PathBuf)],
    channel: i32,
) -> Result<StripStack, String> {
    if frames.is_empty() {
        return Err("[CHECK] cannot build VSE stack from zero frames".into());
    }
    let base = frames[0].0;
    let mut stack = StripStack::new();
    let mut run_start = frames[0].0;
    let mut prev = frames[0].0;
    let mut run_paths: Vec<PathBuf> = vec![frames[0].1.clone()];
    let flush = |stack: &mut StripStack, start: i32, end: i32, paths: &[PathBuf]| -> Result<(), String> {
        let mut strip = Strip::new(
            format!("seq_{start}"),
            format!("sequence {start}..={end}"),
            StripKind::Image,
            channel,
            start - base,
            end - base,
        );
        // Carry the run's file list in the strip text for traceability.
        strip.text = paths
            .iter()
            .map(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(",");
        stack.add_strip(strip)
    };
    for &(n, ref p) in &frames[1..] {
        if n == prev + 1 {
            run_paths.push(p.clone());
        } else {
            flush(&mut stack, run_start, prev, &run_paths)?;
            run_start = n;
            run_paths = vec![p.clone()];
        }
        prev = n;
    }
    flush(&mut stack, run_start, prev, &run_paths)?;
    Ok(stack)
}

/// Assembly request (K-WF14).
#[derive(Debug, Clone)]
pub struct AssemblyRequest {
    pub sequence_dir: PathBuf,
    pub format: ImageSequenceFormat,
    pub fps: u32,
    pub mastering: MasteringSettings,
    pub dag: Option<crate::compositor::CompositorDag>,
    pub audio_tracks: Vec<AudioTrackSpec>,
    pub output_path: PathBuf,
}

fn float_to_rgba8(img: &FloatImage) -> Vec<u8> {
    img.data
        .iter()
        .map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// Assembles the master video from an on-disk image sequence
/// (K-WF14): optional compositor DAG per frame, mastering codec/
/// container from `MasteringSettings`, audio tracks muxed like the
/// 3D exporter. No 120 s cap — frame count comes from the sequence.
pub fn assemble_master_video(req: &AssemblyRequest) -> Result<UnifiedVideoRenderResult, String> {
    let t0 = Instant::now();
    req.mastering.validate()?;
    if req.mastering.two_pass {
        return Err("[CHECK] two-pass mastering requires file-based passes (not the assembly pipe)".into());
    }
    match req.output_path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case(req.mastering.extension()) => {}
        other => {
            return Err(format!(
                "[CHECK] output extension {:?} does not match mastering container '{}'",
                other,
                req.mastering.extension()
            ))
        }
    }
    let fps = req.fps.clamp(1, 240);
    let frames = list_sequence_frames(&req.sequence_dir, req.format)?;
    let first = load_sequence_frame(&frames[0].1, req.format)?;
    if first.width == 0 || first.height == 0 {
        return Err("[CHECK] first sequence frame has zero dimensions".into());
    }
    let (width, height) = (first.width, first.height);
    for tr in &req.audio_tracks {
        if !tr.path.is_file() {
            return Err(format!("[CHECK] audio track file does not exist: {}", tr.path.display()));
        }
    }
    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("[CHECK] cannot create output directory: {e}"))?;
    }
    let ffmpeg_bin = crate::ffmpeg_util::locate_ffmpeg_binary()
        .ok_or_else(|| "[CHECK] FFmpeg binary not found; cannot assemble master video".to_string())?;
    let mut cmd = Command::new(&ffmpeg_bin);
    crate::ffmpeg_util::configure_hidden_std_command(&mut cmd);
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
        &format!("{width}x{height}"),
        "-framerate",
        &fps.to_string(),
        "-i",
        "pipe:0",
    ]);
    for tr in &req.audio_tracks {
        cmd.arg("-i").arg(&tr.path);
    }
    if !req.audio_tracks.is_empty() {
        let mut fc_parts = Vec::new();
        let mut mix_inputs = Vec::new();
        for (idx, tr) in req.audio_tracks.iter().enumerate() {
            let delay_ms = (tr.start_s.max(0.0) * 1000.0).round() as u64;
            let vol = tr.volume.clamp(0.0, 2.0);
            fc_parts.push(format!("[{}:a]adelay={delay_ms}|{delay_ms},volume={vol:.3}[a{idx}]", idx + 1));
            mix_inputs.push(format!("[a{idx}]"));
        }
        if req.audio_tracks.len() == 1 {
            cmd.args(["-filter_complex", &fc_parts[0]]);
            cmd.args(["-map", "0:v:0", "-map", "[a0]"]);
        } else {
            fc_parts.push(format!(
                "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[aout]",
                mix_inputs.join(""),
                req.audio_tracks.len()
            ));
            cmd.args(["-filter_complex", &fc_parts.join(";")]);
            cmd.args(["-map", "0:v:0", "-map", "[aout]"]);
        }
        let audio_codec = match req.mastering.container {
            MasteringContainer::Webm => "libopus",
            _ => "aac",
        };
        cmd.args(["-c:a", audio_codec, "-b:a", "192k", "-shortest"]);
    } else {
        cmd.args(["-map", "0:v:0", "-an"]);
    }
    cmd.args(&req.mastering.ffmpeg_video_args(None, None)?);
    if req.mastering.container == MasteringContainer::Mp4 {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(&req.output_path);
    cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("[CHECK] FFmpeg spawn for assembly failed: {e}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "[CHECK] assembly FFmpeg stdin unavailable".to_string())?;

    let mut pipe_err: Option<String> = None;
    for (i, (n, path)) in frames.iter().enumerate() {
        let img = match load_sequence_frame(path, req.format) {
            Ok(img) => img,
            Err(e) => {
                pipe_err = Some(format!("frame {n} load failed: {e}"));
                break;
            }
        };
        if img.width != width || img.height != height {
            pipe_err = Some(format!(
                "[CHECK] frame {n} dimensions {}x{} differ from first {}x{}",
                img.width, img.height, width, height
            ));
            break;
        }
        let graded = match &req.dag {
            Some(dag) => {
                let ctx = DagEvalContext {
                    frame: *n as i64,
                    time_s: *n as f32 / fps as f32,
                    passes: BTreeMap::from([("Combined".to_string(), img)]),
                    strip: None,
                };
                match dag.evaluate_final_image(&ctx, DagEvalBackend::Cpu) {
                    Ok(g) => g,
                    Err(e) => {
                        pipe_err = Some(format!("frame {n} compositor failed: {e}"));
                        break;
                    }
                }
            }
            None => img,
        };
        if stdin.write_all(&float_to_rgba8(&graded)).is_err() {
            pipe_err = Some(format!("frame {n} pipe write failed (ffmpeg exited early)"));
            break;
        }
        let _ = i;
    }
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|e| format!("[CHECK] FFmpeg assembly wait failed: {e}"))?;
    if let Some(e) = pipe_err {
        return Err(format!("[CHECK] assembly failed: {e}"));
    }
    if !output.status.success() {
        return Err(format!(
            "[CHECK] FFmpeg assembly exited {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let file_bytes = std::fs::metadata(&req.output_path).map(|m| m.len()).unwrap_or(0);
    Ok(UnifiedVideoRenderResult {
        output_path: req.output_path.to_string_lossy().into_owned(),
        width,
        height,
        fps,
        frame_count: frames.len() as u32,
        duration_s: frames.len() as f32 / fps as f32,
        file_bytes,
        audio_tracks_muxed: req.audio_tracks.len(),
        backend: "assembly".to_string(),
        encoder: req.mastering.encoder_name().to_string(),
        render_ms: t0.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_frame(dir: &Path, n: i32, r: f32) {
        let img = FloatImage {
            width: 2,
            height: 2,
            data: vec![
                r, 0.0, 0.0, 1.0, 0.0, r, 0.0, 1.0, 0.0, 0.0, r, 1.0, 0.5, 0.5, 0.5, 1.0,
            ],
        };
        crate::video_export::write_image_file(
            &frame_path(dir, n),
            ImageSequenceFormat::Png16,
            &img,
        )
        .unwrap();
    }

    fn frame_path(dir: &Path, n: i32) -> PathBuf {
        dir.join(format!("{n:06}.png"))
    }

    #[test]
    fn list_and_stack_runs() {
        let dir = std::env::temp_dir().join(format!("aetheria_asm_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in [1, 2, 3, 5, 6] {
            write_frame(&dir, n, 0.5);
        }
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let frames = list_sequence_frames(&dir, ImageSequenceFormat::Png16).unwrap();
        assert_eq!(frames.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec![1, 2, 3, 5, 6]);
        let stack = build_vse_stack(&frames, 1).unwrap();
        assert_eq!(stack.strips.len(), 2, "two runs: 1-3 and 5-6");
        assert_eq!((stack.strips[0].start_frame, stack.strips[0].end_frame), (0, 2));
        assert_eq!((stack.strips[1].start_frame, stack.strips[1].end_frame), (4, 5));
        assert!(stack.strips[0].text.contains("000001.png"));
        assert!(list_sequence_frames(&dir, ImageSequenceFormat::Exr).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn assemble_master_video_end_to_end() {
        let Some(ffmpeg) = crate::ffmpeg_util::locate_ffmpeg_binary() else {
            eprintln!("ffmpeg unavailable; assembly e2e skipped");
            return;
        };
        let _ = ffmpeg;
        let dir = std::env::temp_dir().join(format!("aetheria_asm_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in [1, 2, 3] {
            write_frame(&dir, n, 0.25 * n as f32);
        }
        let out = dir.join("master.mp4");
        let req = AssemblyRequest {
            sequence_dir: dir.clone(),
            format: ImageSequenceFormat::Png16,
            fps: 12,
            mastering: MasteringSettings::default(),
            dag: None,
            audio_tracks: Vec::new(),
            output_path: out.clone(),
        };
        let res = assemble_master_video(&req).unwrap();
        assert_eq!(res.frame_count, 3);
        assert_eq!(res.encoder, "libx264");
        assert!(res.file_bytes > 1000, "master too small: {}", res.file_bytes);
        // Extension/container mismatch is [CHECK].
        let mut bad = req.clone();
        bad.output_path = dir.join("master.mkv");
        assert!(assemble_master_video(&bad).unwrap_err().contains("extension"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
