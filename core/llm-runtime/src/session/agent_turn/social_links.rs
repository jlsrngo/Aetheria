//! Local Video Attachment Probing & Keyframe Extraction via FFmpeg.
//!
//! Provides lightweight duration/dimension probing, audio track extraction, sample frame
//! extraction, and 4x4 storyboard contact-sheet rendering for locally attached videos.

use base64::prelude::*;
use std::path::Path;

pub const RELATIVE_REFERENCE_POSITIONS: [f64; 4] = [0.10, 0.35, 0.60, 0.85];

pub(crate) fn compute_relative_sample_timestamps(duration_secs: f64) -> Vec<(f64, String)> {
    let safe_dur = if duration_secs.is_finite() && duration_secs > 0.5 {
        duration_secs
    } else {
        8.0
    };
    let max_t = (safe_dur - 0.05).max(0.1);
    RELATIVE_REFERENCE_POSITIONS
        .iter()
        .map(|ratio| {
            let t = ((safe_dur * ratio).min(max_t) * 100.0).round() / 100.0;
            let mins = (t as u64) / 60;
            let secs = t - (mins as f64 * 60.0);
            (*ratio, format!("00:{:02}:{:05.2}", mins, secs))
        })
        .collect()
}

pub(crate) fn extract_audio_track_ffmpeg(
    ffmpeg_bin: Option<&Path>,
    mp4_path: &Path,
    wav_path: &Path,
) {
    let Some(ff_cmd) = ffmpeg_bin else {
        return;
    };
    let mut ff_audio = std::process::Command::new(ff_cmd);
    crate::paths::configure_hidden_std_command(&mut ff_audio);
    let _ = ff_audio
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &mp4_path.to_string_lossy(),
            "-vn",
            "-acodec",
            "pcm_s16le",
            "-ar",
            "24000",
            "-ac",
            "1",
            &wav_path.to_string_lossy(),
        ])
        .output();
}

pub(crate) fn extract_sample_frames_ffmpeg(
    ffmpeg_bin: Option<&Path>,
    ref_dir: &Path,
    mp4_path: &Path,
    prefix: &str,
    duration_secs: f64,
    image_urls: &mut Vec<String>,
) -> Vec<Vec<u8>> {
    let mut extracted = Vec::new();
    let Some(ff_cmd) = ffmpeg_bin else {
        return extracted;
    };
    let sample_points = compute_relative_sample_timestamps(duration_secs);
    for (idx, (_ratio, ts)) in sample_points.iter().enumerate() {
        let frame_name = format!("ref_{}_frame_{}.jpg", prefix, idx + 1);
        let frame_jpg = ref_dir.join(&frame_name);
        let mut ff_frame = std::process::Command::new(ff_cmd);
        crate::paths::configure_hidden_std_command(&mut ff_frame);
        let ok = ff_frame
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                ts.as_str(),
                "-i",
                &mp4_path.to_string_lossy(),
                "-frames:v",
                "1",
                "-q:v",
                "4",
                &frame_jpg.to_string_lossy(),
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            if let Ok(jpg_bytes) = std::fs::read(&frame_jpg) {
                if !jpg_bytes.is_empty() {
                    let b64 = BASE64_STANDARD.encode(&jpg_bytes);
                    image_urls.push(format!("data:image/jpeg;base64,{}", b64));
                    extracted.push(jpg_bytes);
                }
            }
        }
    }
    extracted
}

pub(crate) async fn extract_compact_contact_sheet_ffmpeg(
    ffmpeg_bin: Option<&Path>,
    mp4_path: &Path,
    sheet_path: &Path,
    duration_secs: f64,
) -> Option<String> {
    let ff_cmd = ffmpeg_bin?;
    let safe_dur = if duration_secs.is_finite() && duration_secs > 0.4 {
        duration_secs
    } else {
        8.0
    };
    let sample_fps = (16.0 / safe_dur).clamp(0.25, 16.0);
    let vf = format!("fps={:.4},scale=360:-2,tile=4x4", sample_fps);

    let mut cmd = tokio::process::Command::new(ff_cmd);
    crate::paths::configure_hidden_tokio_command(&mut cmd);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(mp4_path)
        .args(["-vf", &vf, "-frames:v", "1", "-q:v", "3"])
        .arg(sheet_path);

    let ok = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
        .await
        .ok()
        .and_then(Result::ok)
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        return None;
    }
    let bytes = tokio::fs::read(sheet_path).await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(format!(
        "data:image/jpeg;base64,{}",
        BASE64_STANDARD.encode(&bytes)
    ))
}

fn parse_ffmpeg_duration_stderr(stderr: &str) -> Option<f64> {
    let idx = stderr.find("Duration:")?;
    let after = stderr[idx + "Duration:".len()..].trim_start();
    let token = after.split(&[',', ' ', '\r', '\n'][..]).next()?.trim();
    let parts: Vec<&str> = token.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let hours: f64 = parts[0].parse().ok()?;
    let mins: f64 = parts[1].parse().ok()?;
    let secs: f64 = parts[2].parse().ok()?;
    let total = hours * 3600.0 + mins * 60.0 + secs;
    if total.is_finite() && total > 0.05 {
        Some((total * 100.0).round() / 100.0)
    } else {
        None
    }
}

pub(crate) fn probe_video_duration_secs(ffmpeg_bin: &Path, video_path: &Path) -> Option<f64> {
    let mut cmd = std::process::Command::new(ffmpeg_bin);
    crate::paths::configure_hidden_std_command(&mut cmd);
    let out = cmd
        .args(["-hide_banner", "-i"])
        .arg(video_path)
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    parse_ffmpeg_duration_stderr(&stderr)
}

fn probe_video_dimensions_sync(ffmpeg_bin: &Path, video_path: &Path) -> Option<(u32, u32)> {
    let ffprobe_name = if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    };
    let ffprobe_path = ffmpeg_bin
        .parent()
        .map(|p| p.join(ffprobe_name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| std::path::PathBuf::from(ffprobe_name));
    let mut cmd = std::process::Command::new(ffprobe_path);
    crate::paths::configure_hidden_std_command(&mut cmd);
    let out = cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=s=x:p=0",
        ])
        .arg(video_path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (w_s, h_s) = text.trim().split_once('x')?;
    let w = w_s.trim().parse::<u32>().ok().filter(|&n| n >= 16)?;
    let h = h_s.trim().parse::<u32>().ok().filter(|&n| n >= 16)?;
    Some((w, h))
}

pub(crate) async fn probe_video_meta_async(
    ffmpeg_bin: Option<&Path>,
    mp4_path: &Path,
) -> (f64, Option<(u32, u32)>) {
    let Some(ff) = ffmpeg_bin.map(Path::to_path_buf) else {
        return (10.0, None);
    };
    let mp4 = mp4_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let dur = probe_video_duration_secs(&ff, &mp4).unwrap_or(10.0);
        let dims = probe_video_dimensions_sync(&ff, &mp4);
        (dur, dims)
    })
    .await
    .unwrap_or((10.0, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_paired_relative_sample_timestamps() {
        let pts = compute_relative_sample_timestamps(10.0);
        assert_eq!(
            pts,
            vec![
                (0.10, "00:00:01.00".to_string()),
                (0.35, "00:00:03.50".to_string()),
                (0.60, "00:00:06.00".to_string()),
                (0.85, "00:00:08.50".to_string()),
            ]
        );
    }
}
