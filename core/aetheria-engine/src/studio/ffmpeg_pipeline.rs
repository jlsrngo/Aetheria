//! FFmpeg MP4 video + multi-track scene audio muxing command builder (pure Rust CLI pipe).

use super::film_inspector::FilmMeta;
use crate::paths::contains_path;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use tokio::io::AsyncReadExt;

fn select_h264_encoder(ffmpeg_bin: &Path) -> &'static str {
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
    let mut enc_cmd = std::process::Command::new(ffmpeg_bin);
    enc_cmd
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        enc_cmd.creation_flags(CREATE_NO_WINDOW);
    }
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
            let mut probe = std::process::Command::new(ffmpeg_bin);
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
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                probe.creation_flags(CREATE_NO_WINDOW);
            }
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

fn find_scene_audio_file(film_root: &Path, ws_root: &Path, raw_audio: &str) -> Option<PathBuf> {
    let clean = raw_audio.trim().trim_start_matches('/').replace('\\', "/");
    if clean.is_empty() || clean.contains("..") {
        return None;
    }
    for root in [film_root, &film_root.join("public"), ws_root] {
        let candidate = root.join(&clean);
        if contains_path(root, &candidate) && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AudioBus {
    Vo,
    Bgm,
    Ambient,
    Sfx,
}

#[derive(Clone, Debug)]
struct AudioMixConfig {
    music_volume: f64,
    duck: bool,
    loudnorm: bool,
    bgm_by_scene: HashMap<String, String>,
}

fn load_audio_mix_config(film_root: &Path) -> AudioMixConfig {
    let mut cfg = AudioMixConfig {
        music_volume: 0.18,
        duck: true,
        loudnorm: false,
        bgm_by_scene: HashMap::new(),
    };
    let Ok(raw) = std::fs::read_to_string(film_root.join("film.json")) else {
        return cfg;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return cfg;
    };
    if let Some(mix) = val.get("audioMix").and_then(|v| v.as_object()) {
        if let Some(vol) = mix
            .get("musicVolume")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
        {
            cfg.music_volume = vol.clamp(0.02, 1.0);
        }
        if let Some(d) = mix.get("duck").and_then(|v| v.as_bool()) {
            cfg.duck = d;
        }
        cfg.loudnorm = mix
            .get("loudnorm")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
    }
    if let Some(scenes) = val.get("scenes").and_then(|v| v.as_array()) {
        for sc in scenes {
            if let (Some(id), Some(bgm)) = (
                sc.get("id").and_then(|v| v.as_str()),
                sc.get("bgm").and_then(|v| v.as_str()),
            ) {
                if !bgm.trim().is_empty() {
                    cfg.bgm_by_scene
                        .insert(id.to_string(), bgm.trim().to_string());
                }
            }
        }
    }
    cfg
}

/// Constructs an FFmpeg `image2pipe` MP4 encoding command with synchronized scene audio mixing.
pub fn build_ffmpeg_command(
    ffmpeg_bin: &Path,
    meta: &FilmMeta,
    film_root: &Path,
    ws_root: &Path,
    start_sec: f64,
    end_sec: f64,
    codec: &str,
    output_path: &Path,
) -> tokio::process::Command {
    build_ffmpeg_command_with_events(
        ffmpeg_bin,
        meta,
        film_root,
        ws_root,
        start_sec,
        end_sec,
        codec,
        output_path,
        None,
    )
}

/// Constructs an FFmpeg command optionally replacing generic per-scene SFX tracks with a single
/// timeline-synchronized event SFX track synthesized from `window.__audioEvents`.
pub fn build_ffmpeg_command_with_events(
    ffmpeg_bin: &Path,
    meta: &FilmMeta,
    film_root: &Path,
    ws_root: &Path,
    start_sec: f64,
    end_sec: f64,
    codec: &str,
    output_path: &Path,
    events_sfx_wav: Option<&Path>,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(ffmpeg_bin);
    cmd.args(["-y", "-f", "image2pipe", "-vcodec", "mjpeg", "-framerate"])
        .arg(meta.fps.max(1).to_string())
        .args(["-i", "pipe:0"]);

    let is_gif = codec.eq_ignore_ascii_case("gif")
        || output_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gif"))
            .unwrap_or(false);

    let mix_cfg = load_audio_mix_config(film_root);
    let has_events_sfx = !is_gif && events_sfx_wav.is_some_and(|p| p.is_file());
    let mut active_audios: Vec<(PathBuf, u64, f64, f64, f64, AudioBus)> = Vec::new();
    if !is_gif {
        for scene in &meta.scenes {
            let sc_start = scene.start.max(0.0);
            let sc_end = sc_start + scene.duration.max(0.0);
            if sc_end <= start_sec || sc_start >= end_sec {
                continue;
            }
            let trim_start = (start_sec - sc_start).max(0.0);
            let clipped_end = sc_end.min(end_sec);
            let max_dur = (clipped_end - sc_start.max(start_sec)).max(0.05);
            let delay_ms = ((sc_start - start_sec).max(0.0) * 1000.0).round() as u64;

            if let Some(ref audio_rel) = scene.audio {
                if let Some(audio_path) = find_scene_audio_file(film_root, ws_root, audio_rel) {
                    active_audios.push((
                        audio_path,
                        delay_ms,
                        trim_start,
                        max_dur,
                        1.0,
                        AudioBus::Vo,
                    ));
                }
            }
            if let Some(bgm_rel) = mix_cfg.bgm_by_scene.get(&scene.id) {
                if let Some(bgm_path) = find_scene_audio_file(film_root, ws_root, bgm_rel) {
                    active_audios.push((
                        bgm_path,
                        delay_ms,
                        trim_start,
                        max_dur,
                        mix_cfg.music_volume,
                        AudioBus::Bgm,
                    ));
                }
            }
            if !has_events_sfx {
                if let Some(ref sfx_rel) = scene.sfx {
                    if let Some(sfx_path) = find_scene_audio_file(film_root, ws_root, sfx_rel) {
                        active_audios.push((
                            sfx_path,
                            delay_ms,
                            trim_start,
                            max_dur,
                            0.45,
                            AudioBus::Sfx,
                        ));
                    }
                }
            }
        }
        if has_events_sfx {
            if let Some(ev_wav) = events_sfx_wav {
                let slice_dur = (end_sec - start_sec).max(0.05);
                active_audios.push((
                    ev_wav.to_path_buf(),
                    0,
                    start_sec.max(0.0),
                    slice_dur,
                    0.65,
                    AudioBus::Sfx,
                ));
            }
        }
    }

    let arrangement_path = film_root.join("audio").join("arrangement.json");
    if arrangement_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&arrangement_path) {
            if let Ok(arr) =
                serde_json::from_str::<super::film_project::AudioArrangementSchema>(&raw)
            {
                for clip in &arr.clips {
                    if clip.end_sec <= start_sec || clip.start_sec >= end_sec {
                        continue;
                    }
                    if let Ok(asset_path) =
                        super::film_project::resolve_project_doc_path(film_root, &clip.asset_path)
                    {
                        if asset_path.is_file() {
                            let clip_start = clip.start_sec.max(start_sec);
                            let clip_end = clip.end_sec.min(end_sec);
                            let delay_ms =
                                ((clip_start - start_sec) * 1000.0).round().max(0.0) as u64;
                            let trim_start =
                                (clip.in_offset_sec + (clip_start - clip.start_sec)).max(0.0);
                            let max_dur = (clip_end - clip_start).max(0.05);
                            let gain_lin = 10f64.powf(f64::from(clip.gain_db) / 20.0);
                            let bus = match clip.track {
                                super::film_project::AudioTrackKind::Dialogue => AudioBus::Vo,
                                super::film_project::AudioTrackKind::Music => AudioBus::Bgm,
                                super::film_project::AudioTrackKind::Ambient => AudioBus::Ambient,
                                super::film_project::AudioTrackKind::Sfx => AudioBus::Sfx,
                            };
                            active_audios
                                .push((asset_path, delay_ms, trim_start, max_dur, gain_lin, bus));
                        }
                    }
                }
            }
        }
    }

    for (audio_path, _, _, _, _, _) in &active_audios {
        cmd.arg("-i").arg(audio_path);
    }

    if !active_audios.is_empty() {
        let total_dur = (end_sec - start_sec).max(0.05);
        let mut filter_parts = Vec::with_capacity(active_audios.len() + 4);
        let mut vo_labels = Vec::new();
        let mut bgm_labels = Vec::new();
        let mut ambient_labels = Vec::new();
        let mut sfx_labels = Vec::new();
        let mut all_labels = Vec::with_capacity(active_audios.len());

        for (idx, (_, delay_ms, trim_start, max_dur, vol, bus)) in active_audios.iter().enumerate()
        {
            let input_idx = idx + 1;
            let label = format!("[a{}]", idx);
            let vol_filter = if (*vol - 1.0).abs() > 0.01 {
                format!(",volume={:.2}", vol)
            } else {
                String::new()
            };
            filter_parts.push(format!(
                "[{}:a]atrim=start={:.4}:duration={:.4},asetpts=PTS-STARTPTS,aresample=48000{},adelay={}|{}{}",
                input_idx, trim_start, max_dur, vol_filter, delay_ms, delay_ms, label
            ));
            match bus {
                AudioBus::Vo => vo_labels.push(label.clone()),
                AudioBus::Bgm => bgm_labels.push(label.clone()),
                AudioBus::Ambient => ambient_labels.push(label.clone()),
                AudioBus::Sfx => sfx_labels.push(label.clone()),
            }
            all_labels.push(label);
        }

        let loud_suffix = if mix_cfg.loudnorm {
            ",loudnorm=I=-16:TP=-1.5:LRA=11"
        } else {
            ""
        };
        let mut duck_targets = bgm_labels;
        duck_targets.extend(ambient_labels);
        let use_duck = mix_cfg.duck && !vo_labels.is_empty() && !duck_targets.is_empty();
        if use_duck {
            let vo_bus = if vo_labels.len() == 1 {
                vo_labels[0].clone()
            } else {
                filter_parts.push(format!(
                    "{}amix=inputs={}:duration=longest:normalize=0[vo_sum]",
                    vo_labels.join(""),
                    vo_labels.len()
                ));
                "[vo_sum]".to_string()
            };
            let bgm_bus = if duck_targets.len() == 1 {
                duck_targets[0].clone()
            } else {
                filter_parts.push(format!(
                    "{}amix=inputs={}:duration=longest:normalize=0[bgm_sum]",
                    duck_targets.join(""),
                    duck_targets.len()
                ));
                "[bgm_sum]".to_string()
            };
            filter_parts.push(format!("{}asplit=2[vo_sc][vo_mix]", vo_bus));
            filter_parts.push(format!(
                "{}[vo_sc]sidechaincompress=threshold=0.03:ratio=4:attack=20:release=250[bgm_duck]",
                bgm_bus
            ));
            let mut final_inputs = vec!["[vo_mix]".to_string(), "[bgm_duck]".to_string()];
            final_inputs.extend(sfx_labels);
            filter_parts.push(format!(
                "{}amix=inputs={}:duration=longest:normalize=0{},apad=whole_dur={:.4},atrim=duration={:.4}[aout]",
                final_inputs.join(""),
                final_inputs.len(),
                loud_suffix,
                total_dur,
                total_dur
            ));
        } else {
            // Clamp `[aout]` to the exact target video duration via `apad` + `atrim` so audio neither
            // truncates nor outlives the video without relying on `-shortest` (which can close `pipe:0` early).
            filter_parts.push(format!(
                "{}amix=inputs={}:duration=longest:normalize=0{},apad=whole_dur={:.4},atrim=duration={:.4}[aout]",
                all_labels.join(""),
                all_labels.len(),
                loud_suffix,
                total_dur,
                total_dur
            ));
        }
        cmd.args(["-filter_complex", &filter_parts.join(";")])
            .args([
                "-map", "0:v", "-map", "[aout]", "-c:a", "aac", "-ar", "48000", "-ac", "2", "-b:a",
                "192k",
            ]);
    } else {
        cmd.args(["-map", "0:v", "-an"]);
    }

    match codec.to_lowercase().as_str() {
        "gif" => {
            cmd.args([
                "-vf",
                "split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle",
                "-loop",
                "0",
            ]);
        }
        "h265" | "hevc" => {
            cmd.args(["-c:v", "libx265", "-pix_fmt", "yuv420p", "-preset", "fast"]);
        }
        "vp9" => {
            cmd.args(["-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p"]);
        }
        "prores" => {
            cmd.args(["-c:v", "prores_ks", "-profile:v", "3"]);
        }
        "proxy" => {
            let enc = select_h264_encoder(ffmpeg_bin);
            if enc == "libx264" {
                cmd.args([
                    "-vf",
                    "scale=trunc(iw/4)*2:trunc(ih/4)*2",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "26",
                    "-g",
                    "15",
                    "-movflags",
                    "+faststart",
                ]);
            } else {
                cmd.args([
                    "-vf",
                    "scale=trunc(iw/4)*2:trunc(ih/4)*2,format=nv12",
                    "-c:v",
                    enc,
                    "-b:v",
                    "2500k",
                    "-movflags",
                    "+faststart",
                ]);
            }
        }
        _ if is_gif => {
            cmd.args([
                "-vf",
                "split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle",
                "-loop",
                "0",
                "-f",
                "gif",
            ]);
        }
        _ => {
            let enc = select_h264_encoder(ffmpeg_bin);
            if enc == "libx264" {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-preset",
                    "fast",
                    "-crf",
                    "18",
                    "-movflags",
                    "+faststart",
                ]);
            } else {
                cmd.args([
                    "-vf",
                    "format=nv12",
                    "-c:v",
                    enc,
                    "-b:v",
                    "8000k",
                    "-movflags",
                    "+faststart",
                ]);
            }
        }
    }

    cmd.arg(output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// Drains FFmpeg's stderr pipe concurrently so Windows pipe buffers never fill up and deadlock.
pub fn spawn_stderr_drain(
    ff_stderr: Option<tokio::process::ChildStderr>,
) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let mut err_txt = String::new();
        if let Some(mut se) = ff_stderr {
            let mut buf = [0u8; 8192];
            loop {
                match se.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]);
                        err_txt.push_str(&chunk);
                        if err_txt.len() > 64 * 1024 {
                            let mut trim_at = err_txt.len() - 32 * 1024;
                            while trim_at < err_txt.len() && !err_txt.is_char_boundary(trim_at) {
                                trim_at += 1;
                            }
                            err_txt.drain(..trim_at);
                        }
                    }
                }
            }
        }
        err_txt
    })
}

pub async fn format_ffmpeg_failure_from_task(
    status: std::process::ExitStatus,
    stderr_task: tokio::task::JoinHandle<String>,
) -> String {
    let err_txt = stderr_task.await.unwrap_or_default();
    let tail: Vec<&str> = err_txt.lines().rev().take(12).collect();
    let summary: String = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    format!("FFmpeg exited with {:?}:\n{}", status.code(), summary)
}

pub async fn format_ffmpeg_failure(
    status: std::process::ExitStatus,
    ff_stderr: Option<tokio::process::ChildStderr>,
) -> String {
    let mut err_txt = String::new();
    if let Some(mut se) = ff_stderr {
        let _ = se.read_to_string(&mut err_txt).await;
    }
    let tail: Vec<&str> = err_txt.lines().rev().take(12).collect();
    let summary: String = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    format!("FFmpeg exited with {:?}:\n{}", status.code(), summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::film_inspector::FilmSceneSpec;
    use crate::studio::motion_linter::FilmLintReport;

    fn sample_meta() -> FilmMeta {
        FilmMeta {
            exists: true,
            engine: "html5-canvas".to_string(),
            html_path: "index.html".to_string(),
            title: "Test".to_string(),
            width: 1080,
            height: 1920,
            fps: 30,
            duration: 5.0,
            total_frames: 150,
            scenes: vec![FilmSceneSpec {
                id: "s1".to_string(),
                title: "Scene 1".to_string(),
                start: 0.0,
                duration: 5.0,
                start_frame: 0,
                duration_frames: 150,
                audio: Some("audio/bgm.mp3".to_string()),
                sfx: None,
                words: None,
            }],
            lint: FilmLintReport {
                valid: true,
                has_render_at: true,
                has_ready_flag: true,
                has_film_meta: true,
                issues: vec![],
            },
        }
    }

    #[test]
    fn gif_codec_uses_palettegen_paletteuse_and_disables_audio() {
        let meta = sample_meta();
        let cmd = build_ffmpeg_command(
            Path::new("ffmpeg"),
            &meta,
            Path::new("."),
            Path::new("."),
            0.0,
            5.0,
            "gif",
            Path::new("output/anim.gif"),
        );
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert!(args.contains(&"-an".to_string()));
        assert!(args.contains(&"-loop".to_string()));
        assert!(args
            .iter()
            .any(|a| a.contains("palettegen") && a.contains("paletteuse")));
        assert!(!args.contains(&"libx264".to_string()));
    }

    #[test]
    fn mp4_audio_filter_clamps_exact_video_duration_without_shortest() {
        let tmp = std::env::temp_dir().join(format!(
            "aetheria-ffmpeg-pad-test-{}",
            crate::paths::now_ms()
        ));
        let audio_dir = tmp.join("audio");
        std::fs::create_dir_all(&audio_dir).expect("create audio dir");
        std::fs::write(audio_dir.join("bgm.mp3"), b"stub").expect("write audio stub");

        let meta = sample_meta();
        let cmd = build_ffmpeg_command(
            Path::new("ffmpeg"),
            &meta,
            &tmp,
            &tmp,
            0.0,
            5.0,
            "h264",
            &tmp.join("out.mp4"),
        );
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(!args.contains(&"-shortest".to_string()));
        assert!(args.iter().any(|a| {
            a.contains("amix=inputs=1:duration=longest:normalize=0,apad=whole_dur=5.0000,atrim=duration=5.0000[aout]")
        }));
        assert!(args.windows(2).any(|w| w == ["-ar", "48000"]));
        assert!(args.windows(2).any(|w| w == ["-ac", "2"]));
    }

    #[test]
    fn scene_audio_is_clipped_to_scene_end_boundary() {
        let tmp = std::env::temp_dir().join(format!(
            "aetheria-ffmpeg-clip-test-{}",
            crate::paths::now_ms()
        ));
        let audio_dir = tmp.join("audio");
        std::fs::create_dir_all(&audio_dir).expect("create audio dir");
        std::fs::write(audio_dir.join("s1.wav"), b"stub").expect("write audio stub");

        let mut meta = sample_meta();
        meta.duration = 10.0;
        meta.total_frames = 300;
        meta.scenes = vec![
            FilmSceneSpec {
                id: "s1".to_string(),
                title: "S1".to_string(),
                start: 0.0,
                duration: 3.0,
                start_frame: 0,
                duration_frames: 90,
                audio: Some("audio/s1.wav".to_string()),
                sfx: None,
                words: None,
            },
            FilmSceneSpec {
                id: "s2".to_string(),
                title: "S2".to_string(),
                start: 3.0,
                duration: 7.0,
                start_frame: 90,
                duration_frames: 210,
                audio: None,
                sfx: None,
                words: None,
            },
        ];

        let cmd = build_ffmpeg_command(
            Path::new("ffmpeg"),
            &meta,
            &tmp,
            &tmp,
            0.0,
            10.0,
            "h264",
            &tmp.join("out.mp4"),
        );
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(args
            .iter()
            .any(|a| a.contains("[1:a]atrim=start=0.0000:duration=3.0000")));

        // Verify sidechaincompress ducking + loudnorm filtergraph when film.json carries audioMix + scene bgm
        let tmp2 =
            std::env::temp_dir().join(format!("aetheria_ffmpeg_duck_{}", crate::paths::now_ms()));
        let _ = std::fs::remove_dir_all(&tmp2);
        std::fs::create_dir_all(tmp2.join("audio")).unwrap();
        std::fs::write(tmp2.join("audio/s1.wav"), b"RIFF").unwrap();
        std::fs::write(tmp2.join("audio/bgm_s1.wav"), b"RIFF").unwrap();
        std::fs::write(
            tmp2.join("film.json"),
            serde_json::json!({
                "audioMix": { "musicMood": "cheerful", "musicVolume": 0.16, "duck": true, "loudnorm": true },
                "scenes": [{ "id": "s1", "bgm": "audio/bgm_s1.wav" }]
            })
            .to_string(),
        )
        .unwrap();
        let cmd2 = build_ffmpeg_command(
            Path::new("ffmpeg"),
            &meta,
            &tmp2,
            &tmp2,
            0.0,
            10.0,
            "h264",
            &tmp2.join("out.mp4"),
        );
        let args2: Vec<String> = cmd2
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let fc2 = args2.join(" ");
        let _ = std::fs::remove_dir_all(&tmp2);
        assert!(
            fc2.contains("sidechaincompress="),
            "expected ducking filter: {}",
            fc2
        );
        assert!(
            fc2.contains("loudnorm=I=-16"),
            "expected loudnorm filter: {}",
            fc2
        );
        assert!(
            fc2.contains("aresample=48000"),
            "expected uniform 48kHz resample: {}",
            fc2
        );
    }

    #[test]
    fn runtime_events_sfx_replaces_generic_scene_sfx_track() {
        let tmp =
            std::env::temp_dir().join(format!("aetheria_events_sfx_{}", crate::paths::now_ms()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("audio")).unwrap();
        std::fs::write(tmp.join("audio/s1.wav"), b"RIFF").unwrap();
        std::fs::write(tmp.join("audio/sfx_s1.wav"), b"RIFF").unwrap();
        let ev_wav = tmp.join("events_sfx.wav");
        std::fs::write(&ev_wav, b"RIFF").unwrap();

        let mut meta = sample_meta();
        meta.scenes[0].audio = Some("audio/s1.wav".to_string());
        meta.scenes[0].sfx = Some("audio/sfx_s1.wav".to_string());

        let cmd = build_ffmpeg_command_with_events(
            Path::new("ffmpeg"),
            &meta,
            &tmp,
            &tmp,
            0.0,
            5.0,
            "h264",
            &tmp.join("out.mp4"),
            Some(&ev_wav),
        );
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let joined = args.join(" ");
        let _ = std::fs::remove_dir_all(&tmp);

        assert!(
            joined.contains("events_sfx.wav"),
            "expected runtime events SFX wav input: {}",
            joined
        );
        assert!(
            !joined.contains("sfx_s1.wav"),
            "generic per-scene SFX should be skipped when runtime events SFX exists: {}",
            joined
        );
    }

    #[tokio::test]
    async fn stderr_drain_prevents_pipe_deadlock_on_large_output() {
        #[cfg(target_os = "windows")]
        let mut cmd = {
            let mut c = tokio::process::Command::new("cmd");
            c.args([
                "/C",
                "for /L %i in (1,1,2000) do @echo 1234567890123456789012345678901234567890123456789012345678901234567890 >&2",
            ]);
            c
        };
        #[cfg(not(target_os = "windows"))]
        let mut cmd = {
            let mut c = tokio::process::Command::new("sh");
            c.args([
                "-c",
                "i=0; while [ $i -lt 2000 ]; do echo 1234567890123456789012345678901234567890123456789012345678901234567890 >&2; i=$((i+1)); done",
            ]);
            c
        };

        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn stderr producer");
        let drain_task = spawn_stderr_drain(child.stderr.take());
        let status = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait())
            .await
            .expect("child should not deadlock on full stderr pipe")
            .expect("wait status");
        assert!(status.success());
        let drained = drain_task.await.expect("drain join");
        assert!(!drained.is_empty());
        assert!(drained.len() <= 64 * 1024);
    }

    #[test]
    fn arrangement_json_four_buses_schedule_dialogue_music_ambient_and_sfx() {
        let tmp = std::env::temp_dir().join(format!("aetheria_arr4_{}", crate::paths::now_ms()));
        let audio_dir = tmp.join("audio");
        std::fs::create_dir_all(&audio_dir).unwrap();
        for name in ["vo.wav", "bgm.wav", "amb.wav", "sfx.wav"] {
            std::fs::write(audio_dir.join(name), b"RIFF0000WAVEfmt ").unwrap();
        }
        let arrangement = serde_json::json!({
            "schemaVersion": 1,
            "projectId": "demo",
            "clips": [
                { "id": "c1", "track": "dialogue", "assetPath": "audio/vo.wav", "startSec": 0.1, "endSec": 1.5, "inOffsetSec": 0.0, "gainDb": 0.0, "fadeInSec": 0.01, "fadeOutSec": 0.02, "allowDialogueOverlap": false, "volumeKeyframes": [] },
                { "id": "c2", "track": "music", "assetPath": "audio/bgm.wav", "startSec": 0.0, "endSec": 2.0, "inOffsetSec": 0.0, "gainDb": -6.0, "fadeInSec": 0.1, "fadeOutSec": 0.1, "allowDialogueOverlap": false, "volumeKeyframes": [] },
                { "id": "c3", "track": "ambient", "assetPath": "audio/amb.wav", "startSec": 0.0, "endSec": 2.0, "inOffsetSec": 0.0, "gainDb": -10.0, "fadeInSec": 0.1, "fadeOutSec": 0.1, "allowDialogueOverlap": false, "volumeKeyframes": [] },
                { "id": "c4", "track": "sfx", "assetPath": "audio/sfx.wav", "startSec": 0.4, "endSec": 0.9, "inOffsetSec": 0.0, "gainDb": 0.0, "fadeInSec": 0.0, "fadeOutSec": 0.0, "allowDialogueOverlap": false, "volumeKeyframes": [] }
            ],
            "duckingRules": [],
            "revision": 1,
            "updatedAt": "2026-12-03T12:00:00Z"
        });
        std::fs::write(
            audio_dir.join("arrangement.json"),
            serde_json::to_string_pretty(&arrangement).unwrap(),
        )
        .unwrap();

        let mut meta = sample_meta();
        meta.fps = 30;
        meta.total_frames = 60;
        meta.duration = 2.0;
        meta.scenes = vec![];
        meta.width = 1280;
        meta.height = 720;
        let cmd = build_ffmpeg_command(
            Path::new("ffmpeg"),
            &meta,
            &tmp,
            &tmp,
            0.0,
            2.0,
            "h264",
            &tmp.join("out.mp4"),
        );
        let joined: String = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let _ = std::fs::remove_dir_all(&tmp);

        assert!(joined.contains("vo.wav"));
        assert!(joined.contains("bgm.wav"));
        assert!(joined.contains("amb.wav"));
        assert!(joined.contains("sfx.wav"));
        assert!(joined.contains("sidechaincompress="));
    }
}
