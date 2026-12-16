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
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    /// Semantic track role (`"vo"` | `"bgm"` | `"sfx"`). Drives automatic BGM sidechain ducking underneath VO.
    #[serde(default)]
    pub kind: Option<String>,
    /// Enable/disable FFmpeg `sidechaincompress` ducking of BGM under VO (`None` = true when VO+BGM exist).
    #[serde(default)]
    pub duck: Option<bool>,
    /// Enable/disable EBU R128 `loudnorm=I=-16:TP=-1.0:LRA=11` (`None` = true).
    #[serde(default)]
    pub loudnorm: Option<bool>,
}

fn classify_audio_track_role(tr: &AudioTrackSpec) -> &'static str {
    if let Some(ref k) = tr.kind {
        match k.trim().to_ascii_lowercase().as_str() {
            "vo" | "voice" | "voiceover" | "dialogue" => return "vo",
            "bgm" | "music" => return "bgm",
            "sfx" => return "sfx",
            _ => {}
        }
    }
    let stem = tr
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if stem.starts_with("vo_") || stem == "vo" || stem.contains("dialogue") {
        "vo"
    } else if stem.starts_with("bgm_") || stem == "bgm" || stem.starts_with("music") {
        "bgm"
    } else {
        "sfx"
    }
}

/// Measured BS.1770-4 loudness parameters from FFmpeg `loudnorm` Pass 1 (`AUD-01`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnormMeasurements {
    pub input_i: f32,
    pub input_tp: f32,
    pub input_lra: f32,
    pub input_thresh: f32,
    pub target_offset: f32,
}

/// Parses FFmpeg `loudnorm=...:print_format=json` stderr block (`AUD-01`).
pub fn parse_loudnorm_json(stderr: &str) -> Option<LoudnormMeasurements> {
    let start = stderr.rfind('{')?;
    let end = stderr[start..].find('}')? + start;
    let val: serde_json::Value = serde_json::from_str(&stderr[start..=end]).ok()?;
    let parse_f = |k: &str| -> Option<f32> {
        val.get(k)
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f32>().ok()).or_else(|| v.as_f64().map(|x| x as f32)))
            .filter(|x| x.is_finite())
    };
    Some(LoudnormMeasurements {
        input_i: parse_f("input_i")?,
        input_tp: parse_f("input_tp")?,
        input_lra: parse_f("input_lra")?,
        input_thresh: parse_f("input_thresh")?,
        target_offset: parse_f("target_offset")?,
    })
}

/// Builds the canonical FFmpeg `-filter_complex` string and final output pad for muxed tracks
/// (`INT-03` single authority, `AUD-01` sidechain ducking + `AUD-02` EBU R128 -16 LUFS loudnorm).
#[cfg(test)]
pub(crate) fn build_ffmpeg_audio_filtergraph(audio_tracks: &[AudioTrackSpec]) -> Option<(String, String)> {
    build_ffmpeg_audio_filtergraph_ex(audio_tracks, 1, None, false)
}

pub fn build_ffmpeg_audio_filtergraph_with_measured(
    audio_tracks: &[AudioTrackSpec],
    measured: Option<&LoudnormMeasurements>,
) -> Option<(String, String)> {
    build_ffmpeg_audio_filtergraph_ex(audio_tracks, 1, measured, false)
}

pub fn build_ffmpeg_audio_filtergraph_ex(
    audio_tracks: &[AudioTrackSpec],
    input_offset: usize,
    measured: Option<&LoudnormMeasurements>,
    measure_pass1_json: bool,
) -> Option<(String, String)> {
    if audio_tracks.is_empty() {
        return None;
    }
    let mut fc_parts: Vec<String> = Vec::with_capacity(audio_tracks.len() + 6);
    let mut vo_labels: Vec<String> = Vec::new();
    let mut bgm_labels: Vec<String> = Vec::new();
    let mut other_labels: Vec<String> = Vec::new();
    let mut all_labels: Vec<String> = Vec::with_capacity(audio_tracks.len());

    for (idx, tr) in audio_tracks.iter().enumerate() {
        let input_idx = idx + input_offset;
        let delay_ms = (tr.start_s.max(0.0) * 1000.0).round() as u64;
        let vol = tr.volume.clamp(0.0, 2.0);
        let label = format!("a{idx}");
        fc_parts.push(format!(
            "[{input_idx}:a]adelay={delay_ms}:all=1,volume={vol:.3},aresample=48000,aformat=channel_layouts=stereo[{label}]"
        ));
        let tag = format!("[{label}]");
        all_labels.push(tag.clone());
        match classify_audio_track_role(tr) {
            "vo" => vo_labels.push(tag),
            "bgm" => bgm_labels.push(tag),
            _ => other_labels.push(tag),
        }
    }

    let duck_enabled = !vo_labels.is_empty()
        && !bgm_labels.is_empty()
        && !audio_tracks.iter().any(|t| t.duck == Some(false));
    let loudnorm_enabled = !audio_tracks.iter().all(|t| t.loudnorm == Some(false));

    let pre_norm_pad = if duck_enabled {
        let vo_raw = if vo_labels.len() == 1 {
            vo_labels[0].clone()
        } else {
            fc_parts.push(format!(
                "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[vo_sum]",
                vo_labels.join(""),
                vo_labels.len()
            ));
            "[vo_sum]".to_string()
        };
        fc_parts.push(format!("{vo_raw}asplit=2[vo_mix][vo_sc]"));

        let bgm_raw = if bgm_labels.len() == 1 {
            bgm_labels[0].clone()
        } else {
            fc_parts.push(format!(
                "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[bgm_sum]",
                bgm_labels.join(""),
                bgm_labels.len()
            ));
            "[bgm_sum]".to_string()
        };
        fc_parts.push(format!(
            "[vo_sc]apad[vo_sc_pad];{bgm_raw}[vo_sc_pad]sidechaincompress=threshold=0.03:ratio=4:attack=40:release=280[bgm_duck]"
        ));

        let mut mix_ins = vec!["[vo_mix]".to_string(), "[bgm_duck]".to_string()];
        mix_ins.extend(other_labels);
        fc_parts.push(format!(
            "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[apre]",
            mix_ins.join(""),
            mix_ins.len()
        ));
        "[apre]".to_string()
    } else if all_labels.len() == 1 {
        all_labels[0].clone()
    } else {
        fc_parts.push(format!(
            "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[apre]",
            all_labels.join(""),
            all_labels.len()
        ));
        "[apre]".to_string()
    };

    let final_pad = if loudnorm_enabled {
        let ln_filter = if measure_pass1_json {
            "loudnorm=I=-16:TP=-1.0:LRA=11:print_format=json".to_string()
        } else if let Some(m) = measured {
            format!(
                "loudnorm=I=-16:TP=-1.0:LRA=11:measured_I={:.2}:measured_TP={:.2}:measured_LRA={:.2}:measured_thresh={:.2}:offset={:.2}:linear=true",
                m.input_i, m.input_tp, m.input_lra, m.input_thresh, m.target_offset
            )
        } else {
            "loudnorm=I=-16:TP=-1.0:LRA=11".to_string()
        };
        fc_parts.push(format!("{pre_norm_pad}{ln_filter}[aout]"));
        "[aout]".to_string()
    } else {
        pre_norm_pad
    };

    Some((fc_parts.join(";"), final_pad))
}

/// Runs FFmpeg Pass 1 `loudnorm=...:print_format=json` to measure true BS.1770-4 stats (`AUD-01`).
pub fn measure_ffmpeg_loudnorm(
    ffmpeg_bin: &Path,
    audio_tracks: &[AudioTrackSpec],
) -> Option<LoudnormMeasurements> {
    if audio_tracks.is_empty() || !audio_tracks.iter().all(|t| t.path.is_file()) {
        return None;
    }
    let (filter_complex, out_pad) =
        build_ffmpeg_audio_filtergraph_ex(audio_tracks, 0, None, true)?;
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-hide_banner", "-y"]);
    for tr in audio_tracks {
        cmd.arg("-i").arg(&tr.path);
    }
    cmd.args(["-filter_complex", &filter_complex, "-map", &out_pad, "-f", "null", "-"]);
    let out = cmd.output().ok()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    parse_loudnorm_json(&stderr)
}

/// Appends canonical `-i` inputs, `-filter_complex`, `-map`, `-ar 48000`, and audio codec args (`INT-03`).
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn configure_ffmpeg_audio_args(
    cmd: &mut Command,
    audio_tracks: &[AudioTrackSpec],
    audio_codec: &str,
) {
    configure_ffmpeg_audio_args_inner(cmd, audio_tracks, audio_codec, None);
}

/// Renders an optional VSE [`crate::sequencer::StripStack`] (including modifiers
/// like `SoundEqualizerCurve`, `SoundPitch`, `SoundEcho`, retiming, and 3D spatial
/// strips) into a temporary stereo 48 kHz PCM WAV [`AudioTrackSpec`] for FFmpeg muxing.
pub fn render_vse_audio_stack_to_wav_track(
    stack: &crate::sequencer::StripStack,
    sources: &std::collections::BTreeMap<String, Vec<f32>>,
    fps: f32,
    duration_s: f32,
    camera: &Camera3D,
    out_wav: &Path,
) -> Result<Option<AudioTrackSpec>, String> {
    fn has_sound_strip(s: &crate::sequencer::Strip) -> bool {
        !s.mute
            && (s.kind == crate::sequencer::StripKind::Sound
                || s.children.iter().any(has_sound_strip))
    }
    if sources.is_empty() || !stack.strips.iter().any(has_sound_strip) {
        return Ok(None);
    }
    let fps = fps.max(1.0);
    let frame_end = ((duration_s.max(0.05) * fps).ceil() as i32)
        .saturating_sub(1)
        .max(0);
    let listener = camera.eye.to_array();
    let fwd_v = (camera.target - camera.eye).normalize_or_zero();
    let forward = if fwd_v.length_squared() > 1e-6 {
        fwd_v.to_array()
    } else {
        [0.0, 0.0, -1.0]
    };
    let samples = crate::sequencer::audio_mix::mixdown_stereo(
        stack, sources, 48_000, fps, 0, frame_end, listener, forward,
    )?;
    if samples.is_empty() {
        return Ok(None);
    }
    crate::sequencer::audio_mix::write_wav_pcm16(out_wav, &samples, 48_000)?;
    Ok(Some(AudioTrackSpec {
        path: out_wav.to_path_buf(),
        start_s: 0.0,
        volume: 1.0,
        kind: Some("sfx".into()),
        duck: None,
        loudnorm: None,
    }))
}

struct TempAudioCleanup(Vec<PathBuf>);
impl Drop for TempAudioCleanup {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Two-pass `loudnorm` variant: measures Pass 1 on disk inputs when available, then configures Pass 2 (`AUD-01`).
pub(crate) fn configure_ffmpeg_audio_args_with_pass1(
    cmd: &mut Command,
    ffmpeg_bin: &Path,
    audio_tracks: &[AudioTrackSpec],
    audio_codec: &str,
) {
    let measured = measure_ffmpeg_loudnorm(ffmpeg_bin, audio_tracks);
    configure_ffmpeg_audio_args_inner(cmd, audio_tracks, audio_codec, measured.as_ref());
}

fn configure_ffmpeg_audio_args_inner(
    cmd: &mut Command,
    audio_tracks: &[AudioTrackSpec],
    audio_codec: &str,
    measured: Option<&LoudnormMeasurements>,
) {
    for tr in audio_tracks {
        cmd.arg("-i").arg(&tr.path);
    }
    if let Some((filter_complex, out_pad)) =
        build_ffmpeg_audio_filtergraph_with_measured(audio_tracks, measured)
    {
        cmd.args(["-filter_complex", &filter_complex]);
        cmd.args(["-map", "0:v:0", "-map", &out_pad]);
        cmd.args(["-c:a", audio_codec, "-b:a", "192k", "-ar", "48000", "-shortest"]);
    } else {
        cmd.args(["-map", "0:v:0", "-an"]);
    }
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
    /// Production mastering settings (K-CMP17.1; default = H.264 MP4
    /// 8-bit CRF 18 "medium", the historical exporter behavior).
    pub mastering: MasteringSettings,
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

/// Output container for mastering export (K-CMP17.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasteringContainer {
    #[default]
    Mp4,
    Mkv,
    Mov,
    Webm,
}

/// Video codec for mastering export (K-CMP17.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasteringCodec {
    #[default]
    H264,
    H265,
    Av1,
    Vp9,
    ProRes422,
    ProRes4444,
    DnxHr,
    Ffv1,
}

/// Pixel bit depth for mastering export (K-CMP17.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BitDepth {
    #[default]
    Eight,
    Ten,
}

fn default_mastering_preset() -> String {
    "medium".to_string()
}

fn default_mastering_crf() -> Option<u32> {
    Some(18)
}

/// Production mastering settings (K-CMP17.1): container × codec ×
/// bit-depth × CRF/preset × color space, validated as one unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MasteringSettings {
    #[serde(default)]
    pub container: MasteringContainer,
    #[serde(default)]
    pub codec: MasteringCodec,
    #[serde(default)]
    pub bit_depth: BitDepth,
    /// CRF for lossy codecs (ignored by ProRes/DNxHR/FFV1).
    #[serde(default = "default_mastering_crf")]
    pub crf: Option<u32>,
    #[serde(default = "default_mastering_preset")]
    pub preset: String,
    /// Two-pass encoding (requires a CRF; the raw-pipe exporter is
    /// single-pass and rejects it — see `render_unified_scene_to_mp4`).
    #[serde(default)]
    pub two_pass: bool,
    /// Color space tag: `"bt709"`, `"bt2020"` or `"p3display"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_space: Option<String>,
}

impl Default for MasteringSettings {
    fn default() -> Self {
        Self {
            container: MasteringContainer::Mp4,
            codec: MasteringCodec::H264,
            bit_depth: BitDepth::Eight,
            crf: Some(18),
            preset: default_mastering_preset(),
            two_pass: false,
            color_space: None,
        }
    }
}

const MASTERING_PRESETS: [&str; 8] = [
    "ultrafast", "superfast", "veryfast", "fast", "medium", "slow", "slower", "veryslow",
];

impl MasteringSettings {
    /// File extension (no dot) implied by the container.
    pub fn extension(&self) -> &'static str {
        match self.container {
            MasteringContainer::Mp4 => "mp4",
            MasteringContainer::Mkv => "mkv",
            MasteringContainer::Mov => "mov",
            MasteringContainer::Webm => "webm",
        }
    }

    /// FFmpeg video encoder name for the codec.
    pub fn encoder_name(&self) -> &'static str {
        match self.codec {
            MasteringCodec::H264 => "libx264",
            MasteringCodec::H265 => "libx265",
            MasteringCodec::Av1 => "libaom-av1",
            MasteringCodec::Vp9 => "libvpx-vp9",
            MasteringCodec::ProRes422 | MasteringCodec::ProRes4444 => "prores_ks",
            MasteringCodec::DnxHr => "dnxhd",
            MasteringCodec::Ffv1 => "ffv1",
        }
    }

    /// Pixel format implied by codec × bit-depth.
    pub fn pix_fmt(&self) -> &'static str {
        let ten = self.bit_depth == BitDepth::Ten;
        match self.codec {
            MasteringCodec::ProRes4444 => {
                if ten { "yuva444p10le" } else { "yuva444p" }
            }
            MasteringCodec::ProRes422 | MasteringCodec::DnxHr => {
                if ten { "yuv422p10le" } else { "yuv422p" }
            }
            _ => {
                if ten { "yuv420p10le" } else { "yuv420p" }
            }
        }
    }

    /// Validates the whole combination (`[CHECK]` on any problem).
    pub fn validate(&self) -> Result<(), String> {
        if self.crf.is_some_and(|c| c > 63) {
            return Err(format!("[CHECK] mastering CRF must be <= 63 (got {:?})", self.crf));
        }
        if !MASTERING_PRESETS.contains(&self.preset.as_str()) {
            return Err(format!(
                "[CHECK] mastering preset '{}' not one of {:?}",
                self.preset, MASTERING_PRESETS
            ));
        }
        if let Some(cs) = &self.color_space {
            if !matches!(cs.as_str(), "bt709" | "bt2020" | "p3display") {
                return Err(format!(
                    "[CHECK] mastering color space '{cs}' not one of bt709/bt2020/p3display"
                ));
            }
        }
        if self.two_pass && self.crf.is_none() {
            return Err("[CHECK] two-pass mastering requires a CRF".into());
        }
        let bad = format!(
            "[CHECK] codec {:?} is not valid in container {:?}",
            self.codec, self.container
        );
        match self.codec {
            MasteringCodec::Vp9 if self.container != MasteringContainer::Webm => Err(bad),
            MasteringCodec::ProRes422 | MasteringCodec::ProRes4444 | MasteringCodec::DnxHr
                if !matches!(self.container, MasteringContainer::Mov | MasteringContainer::Mkv) =>
            {
                Err(bad)
            }
            MasteringCodec::Av1 if self.container == MasteringContainer::Mov => Err(bad),
            _ => Ok(()),
        }
    }

    /// Builds the FFmpeg video argument tail for single-pass export,
    /// or one pass of a two-pass encode when `pass` is `Some(1|2)`
    /// (requires `passlog_prefix` and a CRF).
    pub fn ffmpeg_video_args(
        &self,
        pass: Option<u32>,
        passlog_prefix: Option<&Path>,
    ) -> Result<Vec<String>, String> {
        self.validate()?;
        if pass.is_some() {
            if !matches!(pass, Some(1) | Some(2)) {
                return Err(format!("[CHECK] mastering pass must be 1 or 2 (got {pass:?})"));
            }
            if passlog_prefix.is_none() {
                return Err("[CHECK] two-pass mastering requires a passlog prefix".into());
            }
            if self.crf.is_none() {
                return Err("[CHECK] two-pass mastering requires a CRF".into());
            }
        }
        let mut args: Vec<String> = vec!["-c:v".into(), self.encoder_name().to_string()];
        match self.codec {
            MasteringCodec::H264 | MasteringCodec::H265 | MasteringCodec::Av1 => {
                args.push("-preset".into());
                args.push(self.preset.clone());
                if let Some(crf) = self.crf {
                    args.push("-crf".into());
                    args.push(crf.to_string());
                }
            }
            MasteringCodec::Vp9 => {
                if let Some(crf) = self.crf {
                    args.push("-crf".into());
                    args.push(crf.to_string());
                    args.push("-b:v".into());
                    args.push("0".into());
                }
            }
            MasteringCodec::ProRes422 => {
                args.push("-profile:v".into());
                args.push("2".into());
            }
            MasteringCodec::ProRes4444 => {
                args.push("-profile:v".into());
                args.push("4".into());
            }
            MasteringCodec::DnxHr => {
                args.push("-profile:v".into());
                args.push("dnxhr_hq".into());
            }
            MasteringCodec::Ffv1 => {
                args.push("-level".into());
                args.push("3".into());
            }
        }
        args.push("-pix_fmt".into());
        args.push(self.pix_fmt().to_string());
        if let Some(cs) = &self.color_space {
            let (prim, trc, space) = match cs.as_str() {
                "bt2020" => ("bt2020", "bt2020_10", "bt2020nc"),
                "p3display" => ("smpte432", "smpte432", "smpte432"),
                _ => ("bt709", "bt709", "bt709"),
            };
            args.push("-color_primaries".into());
            args.push(prim.into());
            args.push("-color_trc".into());
            args.push(trc.into());
            args.push("-colorspace".into());
            args.push(space.into());
        }
        if let (Some(p), Some(prefix)) = (pass, passlog_prefix) {
            args.push("-pass".into());
            args.push(p.to_string());
            args.push("-passlogfile".into());
            args.push(prefix.to_string_lossy().into_owned());
        }
        Ok(args)
    }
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
    let mut effective_tracks = req.audio_tracks.clone();
    let mut _temp_audio_guard = TempAudioCleanup(Vec::new());
    if let Some(ref stack) = scene.vse_audio_stack {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_wav = std::env::temp_dir().join(format!(
            "aetheria_vse_mix_{}_{}.wav",
            std::process::id(),
            nonce
        ));
        if let Some(track) = render_vse_audio_stack_to_wav_track(
            stack,
            &scene.vse_audio_sources,
            fps as f32,
            duration_s,
            &req.camera_start,
            &tmp_wav,
        )? {
            _temp_audio_guard.0.push(tmp_wav);
            effective_tracks.push(track);
        }
    }
    if !scene.audio_speakers.is_empty() && !scene.vse_audio_sources.is_empty() {
        let mut listener_frames = Vec::with_capacity(frame_count as usize + 1);
        let cam_end = req.camera_end.as_ref().unwrap_or(&req.camera_start);
        let dt = 1.0 / (fps as f32);
        let mut prev_pos = req.camera_start.eye.to_array();
        for f_idx in 0..=frame_count {
            let alpha = if frame_count > 0 {
                (f_idx as f32 / frame_count as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let eye = req.camera_start.eye.lerp(cam_end.eye, alpha);
            let target = req.camera_start.target.lerp(cam_end.target, alpha);
            let up = req.camera_start.up.lerp(cam_end.up, alpha).normalize_or_zero();
            let fwd = (target - eye).normalize_or_zero();
            let pos = eye.to_array();
            let vel = if f_idx == 0 {
                [0.0; 3]
            } else {
                [(pos[0] - prev_pos[0]) / dt, (pos[1] - prev_pos[1]) / dt, (pos[2] - prev_pos[2]) / dt]
            };
            prev_pos = pos;
            listener_frames.push(crate::sequencer::audio_mix::ListenerFrame {
                position: pos,
                forward: if fwd.length_squared() > 1e-6 { fwd.to_array() } else { [0.0, 0.0, -1.0] },
                up: if up.length_squared() > 1e-6 { up.to_array() } else { [0.0, 1.0, 0.0] },
                velocity: vel,
            });
        }
        let spk_samples = crate::sequencer::audio_mix::mixdown_scene_speakers_stereo(
            &scene.audio_speakers,
            &scene.vse_audio_sources,
            &listener_frames,
            48_000,
            fps as f32,
            0,
            frame_count as i32 - 1,
        )?;
        if spk_samples.iter().any(|p| p[0] != 0.0 || p[1] != 0.0) {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let spk_wav = std::env::temp_dir().join(format!(
                "aetheria_speakers_mix_{}_{}.wav",
                std::process::id(),
                nonce
            ));
            crate::sequencer::audio_mix::write_wav_pcm16(&spk_wav, &spk_samples, 48_000)?;
            _temp_audio_guard.0.push(spk_wav.clone());
            effective_tracks.push(AudioTrackSpec {
                path: spk_wav,
                start_s: 0.0,
                volume: 1.0,
                kind: Some("sfx".into()),
                duck: None,
                loudnorm: None,
            });
        }
    }
    if req.lipsync_rms_track.is_none()
        && scene.lipsync_rms_track.is_empty()
        && !effective_tracks.is_empty()
    {
        let auto_rms = extract_audio_lipsync_rms(&effective_tracks);
        if !auto_rms.is_empty() {
            scene.set_lipsync_rms_track(auto_rms, scene.lipsync_smile_bias);
        }
    }

    // K-CMP17.1 mastering validation: settings must be coherent, the
    // output extension must match the container, and two-pass is
    // rejected here (single-pass pipe; use file-based passes).
    req.mastering.validate()?;
    if req.mastering.two_pass {
        return Err("[CHECK] two-pass mastering is not supported by the raw-pipe exporter (single-pass); use MasteringSettings::ffmpeg_video_args with file inputs".into());
    }
    match req.output_path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case(req.mastering.extension()) => {}
        Some(ext) => {
            return Err(format!(
                "[CHECK] output extension '.{ext}' does not match mastering container '{}'",
                req.mastering.extension()
            ))
        }
        None => {
            return Err(format!(
                "[CHECK] output path {} has no extension for container '{}'",
                req.output_path.display(),
                req.mastering.extension()
            ))
        }
    }

    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory: {e}"))?;
    }

    // K-CMP17.1: default settings keep the probed hardware-encoder
    // selection; explicit mastering picks its codec encoder directly.
    let encoder: String = if req.mastering == MasteringSettings::default() {
        select_h264_encoder(&ffmpeg_bin).to_string()
    } else {
        req.mastering.encoder_name().to_string()
    };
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

    // Canonical FFmpeg audio muxing: inputs + adelay + sidechain ducking + -16 LUFS loudnorm + -ar 48000
    let audio_codec = match req.mastering.container {
        MasteringContainer::Webm => "libopus",
        _ => "aac",
    };
    configure_ffmpeg_audio_args_with_pass1(&mut cmd, &ffmpeg_bin, &effective_tracks, audio_codec);

    // Video encoder settings (K-CMP17.1 mastering; the default-settings
    // hardware-encoder probe path keeps legacy preset/crf behavior).
    if req.mastering == MasteringSettings::default() && encoder != "libx264" {
        cmd.args(["-c:v", &encoder, "-pix_fmt", req.mastering.pix_fmt()]);
    } else {
        cmd.args(&req.mastering.ffmpeg_video_args(None, None)?);
    }
    if req.mastering.container == MasteringContainer::Mp4 {
        cmd.args(["-movflags", "+faststart"]);
    }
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
            let want_passes = active_dag.is_some();
            let needs_gp = active_dag
                .as_ref()
                .map(|d| d.needs_grease_pencil_pass())
                .unwrap_or(false);
            match scene.render_frame_with_backend_raw_and_passes_ex(
                req.backend,
                renderer.as_deref_mut(),
                width,
                height,
                &cam,
                t,
                req.clear_color,
                req.light_dir,
                &req.offline_options,
                want_passes,
                needs_gp,
            ) {
                Ok((_frame, mut buf, _summary, extra_passes)) => {
                    if let Some(ref comp) = active_comp {
                        if let Err(e) = comp.apply_rgba8(width, height, &mut buf) {
                            pipe_err = Some(format!("3D frame {frame_idx} compositor failed: {e}"));
                            break;
                        }
                    }
                    if let Some(ref dag) = active_dag {
                        if let Err(e) = dag.apply_to_rgba8_with_passes(
                            width,
                            height,
                            &mut buf,
                            extra_passes,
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
        audio_tracks_muxed: effective_tracks.len(),
        backend: backend_label,
        encoder: encoder.to_string(),
        render_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Evaluates a single frame through [`crate::sequencer::ShotSequencer`] + optional [`crate::compositor::CompositorStack`],
/// supporting multi-shot cuts, cross-dissolve blending, and post-render look-dev grading.
pub fn render_sequenced_frame_rgba(
    scene: &mut UnifiedScene,
    renderer: Option<&mut RigRenderer>,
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
        // Fallback synthetic lip-sync contour when WAV/levels are unavailable (`AUD-05`):
        // uses explicit word `rms`/`amplitude` if present, otherwise a word-length-paced
        // raised-cosine syllable pulse instead of flat fixed keypoints.
        let words_path = tr.path.with_extension("words.json");
        if words_path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&words_path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(arr) = val.get("words").and_then(|v| v.as_array()) {
                        for w in arr {
                            let ws = w.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let we = w.get("end").and_then(|v| v.as_f64()).unwrap_or(ws as f64 + 0.1) as f32;
                            let span = (we - ws).max(0.04);
                            let peak = w
                                .get("rms")
                                .or_else(|| w.get("amplitude"))
                                .and_then(|v| v.as_f64())
                                .map(|v| (v as f32).clamp(0.15, 1.0))
                                .unwrap_or_else(|| (0.55 + (span * 0.6).min(0.35)).clamp(0.4, 0.9));
                            let word_text = w.get("word").and_then(|v| v.as_str()).unwrap_or("");
                            let syllables = ((word_text.chars().filter(|c| "aeiouAEIOU".contains(*c)).count()).max(1)).min(4);
                            out.push((start + ws.max(0.0), 0.08));
                            for si in 0..syllables {
                                let frac = (si as f32 + 0.5) / syllables as f32;
                                let t_s = ws + span * frac;
                                let env = peak * (std::f32::consts::PI * frac).sin().powf(0.4).max(0.5);
                                out.push((start + t_s.max(0.0), env));
                            }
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

/// Image-sequence file format for mastering stills (K-CMP17.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSequenceFormat {
    /// 16-bit RGBA PNG.
    Png16,
    /// Multi-layer-capable OpenEXR (single `beauty` RGBA layer here).
    Exr,
    /// Minimal DPX v2.0, 8-bit RGB (documented v1 subset).
    Dpx,
}

impl ImageSequenceFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageSequenceFormat::Png16 => "png",
            ImageSequenceFormat::Exr => "exr",
            ImageSequenceFormat::Dpx => "dpx",
        }
    }
}

/// Writes a minimal DPX v2.0 file (K-CMP17.2): 2176-byte header
/// (file-info 640 + image-info 768 + film-info 768, big-endian),
/// single RGB element, 8-bit components, packed RGB pixel rows.
/// Reserved/user sections are zeroed (documented v1 subset).
fn encode_dpx_minimal(img: &crate::compositor::FloatImage) -> Vec<u8> {
    let data_len = (img.width as usize) * (img.height as usize) * 3;
    let total = 2176 + data_len;
    let mut out = vec![0u8; total];
    out[0..4].copy_from_slice(b"SDPX");
    out[4..12].copy_from_slice(b"V2.0\0\0\0\0");
    out[12..16].copy_from_slice(&(total as u32).to_be_bytes());
    let dt = b"2026:01:01:00:00:00:LZ";
    out[316..316 + dt.len()].copy_from_slice(dt);
    // Image information header at 640.
    out[642..644].copy_from_slice(&1u16.to_be_bytes()); // one element
    out[644..648].copy_from_slice(&img.width.to_be_bytes());
    out[648..652].copy_from_slice(&img.height.to_be_bytes());
    // Element 0 descriptor at 680.
    out[680..682].copy_from_slice(&1u16.to_be_bytes()); // RGB descriptor
    out[683] = 1; // colorimetric: ITU-R BT.601
    out[684] = 8; // bit depth
    out[685] = 0; // packing: packed
    // scale=1/min=0 float fields for R,G,B,A start at 689.
    for off in [689usize, 697, 705, 713] {
        out[off..off + 4].copy_from_slice(&1.0f32.to_be_bytes());
    }
    let mut p = 2176usize;
    for px in img.data.chunks_exact(4) {
        for &c in &px[..3] {
            out[p] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            p += 1;
        }
    }
    out
}

/// Writes one frame image to an exact path in the given format
/// (K-WF12 shared by the crash-safe sequence job).
pub fn write_image_file(
    path: &Path,
    format: ImageSequenceFormat,
    frame: &crate::compositor::FloatImage,
) -> Result<(), String> {
    match format {
        ImageSequenceFormat::Png16 => {
            let data16: Vec<u16> = frame
                .data
                .iter()
                .map(|&v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)
                .collect();
            let buf = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_vec(
                frame.width,
                frame.height,
                data16,
            )
            .ok_or_else(|| {
                format!("[CHECK] PNG16 data {} does not match {}x{}", frame.data.len(), frame.width, frame.height)
            })?;
            buf.save(path).map_err(|e| {
                format!("[CHECK] PNG16 write to {} failed: {e}", path.display())
            })?;
        }
        ImageSequenceFormat::Exr => {
            use exr::prelude::*;
            let size = Vec2(frame.width as usize, frame.height as usize);
            let data = frame.data.clone();
            let lw = frame.width as usize;
            let layer = Layer::new(
                size,
                LayerAttributes::named("beauty"),
                Encoding::FAST_LOSSLESS,
                SpecificChannels::rgba(move |pos: Vec2<usize>| {
                    let idx = (pos.1 * lw + pos.0) * 4;
                    (data[idx], data[idx + 1], data[idx + 2], data[idx + 3])
                }),
            );
            let image = Image::from_layers(
                ImageAttributes::new(IntegerBounds::from_dimensions(size)),
                vec![layer],
            );
            image.write().to_file(path).map_err(|e| {
                format!("[CHECK] EXR write to {} failed: {e}", path.display())
            })?;
        }
        ImageSequenceFormat::Dpx => {
            let bytes = encode_dpx_minimal(frame);
            std::fs::write(path, bytes).map_err(|e| {
                format!("[CHECK] DPX write to {} failed: {e}", path.display())
            })?;
        }
    }
    Ok(())
}

/// Exports frames as a numbered image sequence (K-CMP17.2):
/// `directory/{number:06}.{ext}` starting at `first_number`.
/// Returns the written paths in frame order.
pub fn export_image_sequence(
    frames: &[crate::compositor::FloatImage],
    format: ImageSequenceFormat,
    directory: &Path,
    first_number: i64,
) -> Result<Vec<PathBuf>, String> {
    if frames.is_empty() {
        return Err("[CHECK] image sequence export requires at least one frame".into());
    }
    std::fs::create_dir_all(directory)
        .map_err(|e| format!("[CHECK] cannot create sequence directory {}: {e}", directory.display()))?;
    let mut paths = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        if frame.width == 0 || frame.height == 0 {
            return Err(format!(
                "[CHECK] sequence frame {i} has zero dimensions {}x{}",
                frame.width, frame.height
            ));
        }
        let n = first_number + i as i64;
        let path = directory.join(format!("{:06}.{}", n, format.extension()));
        write_image_file(&path, format, frame)?;
        paths.push(path);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// K-CMP17.1: mastering settings validate and build exact args.
    #[test]
    fn mastering_args_and_validation() {
        let def = MasteringSettings::default();
        assert_eq!(def.extension(), "mp4");
        assert_eq!(def.encoder_name(), "libx264");
        assert_eq!(def.pix_fmt(), "yuv420p");
        let args = def.ffmpeg_video_args(None, None).unwrap();
        assert_eq!(
            args,
            vec!["-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p"]
        );
        // 10-bit ProRes 4444 in MOV.
        let pr = MasteringSettings {
            container: MasteringContainer::Mov,
            codec: MasteringCodec::ProRes4444,
            bit_depth: BitDepth::Ten,
            crf: None,
            color_space: Some("bt2020".into()),
            ..Default::default()
        };
        assert_eq!(pr.pix_fmt(), "yuva444p10le");
        let args = pr.ffmpeg_video_args(None, None).unwrap();
        assert!(args.windows(2).any(|w| w == ["-profile:v", "4"]), "args {args:?}");
        assert!(args.windows(2).any(|w| w == ["-color_primaries", "bt2020"]), "args {args:?}");
        assert!(args.windows(2).any(|w| w == ["-colorspace", "bt2020nc"]), "args {args:?}");
        // Incompatible combos rejected.
        let vp9_mp4 = MasteringSettings {
            container: MasteringContainer::Mp4,
            codec: MasteringCodec::Vp9,
            ..Default::default()
        };
        assert!(vp9_mp4.validate().unwrap_err().contains("not valid in container"));
        let vp9_webm = MasteringSettings {
            container: MasteringContainer::Webm,
            codec: MasteringCodec::Vp9,
            ..Default::default()
        };
        assert!(vp9_webm.validate().is_ok());
        let args = vp9_webm.ffmpeg_video_args(None, None).unwrap();
        assert!(args.windows(2).any(|w| w == ["-b:v", "0"]), "vp9 crf mode {args:?}");
        // Bad preset / crf / color space rejected.
        let bad_preset = MasteringSettings { preset: "ludicrous".into(), ..Default::default() };
        assert!(bad_preset.validate().unwrap_err().contains("preset"));
        let bad_crf = MasteringSettings { crf: Some(99), ..Default::default() };
        assert!(bad_crf.validate().unwrap_err().contains("CRF"));
        let bad_color = MasteringSettings {
            color_space: Some("technicolor".into()),
            ..Default::default()
        };
        assert!(bad_color.validate().unwrap_err().contains("color space"));
        // Two-pass: requires CRF + prefix; pass args exact.
        let two = MasteringSettings { two_pass: true, ..Default::default() };
        let args = two
            .ffmpeg_video_args(Some(1), Some(Path::new("passlog")))
            .unwrap();
        assert!(args.windows(2).any(|w| w == ["-pass", "1"]), "pass1 {args:?}");
        assert!(args.windows(2).any(|w| w == ["-passlogfile", "passlog"]), "passlog {args:?}");
        assert!(two.ffmpeg_video_args(Some(1), None).is_err(), "prefix required");
        assert!(two.ffmpeg_video_args(Some(3), Some(Path::new("x"))).is_err(), "pass range");
        let two_no_crf = MasteringSettings { two_pass: true, crf: None, ..Default::default() };
        assert!(two_no_crf.validate().unwrap_err().contains("CRF"));
        // Extension mapping.
        assert_eq!(
            MasteringSettings { container: MasteringContainer::Mkv, ..Default::default() }.extension(),
            "mkv"
        );
    }

    /// K-CMP17.2: image sequence writers produce valid headers.
    #[test]
    fn image_sequence_formats_write_valid_headers() {
        use crate::compositor::FloatImage;
        let frame = |r: f32| FloatImage {
            width: 2,
            height: 1,
            data: vec![r, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0],
        };
        let frames = vec![frame(0.25), frame(0.75)];
        let dir = std::env::temp_dir().join("aetheria_imgseq_test");
        let _ = std::fs::remove_dir_all(&dir);

        // PNG16: signature + IHDR bit depth 16 / color type 6.
        let paths = export_image_sequence(&frames, ImageSequenceFormat::Png16, &dir, 1).unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].ends_with("000001.png"), "name {:?}", paths[0]);
        let png = std::fs::read(&paths[0]).unwrap();
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(png[24], 16, "PNG bit depth");
        assert_eq!(png[25], 6, "PNG color type RGBA");

        // EXR: magic 0x762f3101.
        let paths = export_image_sequence(&frames, ImageSequenceFormat::Exr, &dir, 1).unwrap();
        let exr = std::fs::read(&paths[0]).unwrap();
        assert_eq!(&exr[0..4], &[0x76, 0x2f, 0x31, 0x01]);

        // DPX: magic SDPX, size field == file len, width field, data.
        let paths = export_image_sequence(&frames, ImageSequenceFormat::Dpx, &dir, 1).unwrap();
        let dpx = std::fs::read(&paths[0]).unwrap();
        assert_eq!(&dpx[0..4], b"SDPX");
        assert_eq!(u32::from_be_bytes(dpx[12..16].try_into().unwrap()) as usize, dpx.len());
        assert_eq!(u32::from_be_bytes(dpx[644..648].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(dpx[648..652].try_into().unwrap()), 1);
        assert_eq!(dpx[2176], 64, "first red byte round(0.25*255)");
        assert_eq!(dpx.len(), 2176 + 2 * 3);

        // Validation: no frames / zero-dimension frame.
        assert!(export_image_sequence(&[], ImageSequenceFormat::Png16, &dir, 1).is_err());
        let empty = FloatImage { width: 0, height: 0, data: vec![] };
        assert!(export_image_sequence(&[empty], ImageSequenceFormat::Dpx, &dir, 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffmpeg_audio_filtergraph_ducks_vo_bgm_and_applies_loudnorm_minus_16_lufs() {
        let tracks = vec![
            AudioTrackSpec {
                path: PathBuf::from("audio/vo_01.wav"),
                start_s: 0.0,
                volume: 1.0,
                kind: Some("vo".into()),
                duck: None,
                loudnorm: None,
            },
            AudioTrackSpec {
                path: PathBuf::from("audio/bgm_main.wav"),
                start_s: 0.0,
                volume: 0.25,
                kind: Some("bgm".into()),
                duck: None,
                loudnorm: None,
            },
            AudioTrackSpec {
                path: PathBuf::from("audio/sfx_01.wav"),
                start_s: 1.25,
                volume: 0.85,
                kind: Some("sfx".into()),
                duck: None,
                loudnorm: None,
            },
        ];
        let (fg, pad) = build_ffmpeg_audio_filtergraph(&tracks).expect("filtergraph");
        assert_eq!(pad, "[aout]");
        assert!(fg.contains("sidechaincompress="), "VO->BGM ducking required: {fg}");
        assert!(fg.contains("asplit=2[vo_mix][vo_sc]"), "VO split required: {fg}");
        assert!(fg.contains("loudnorm=I=-16:TP=-1.0:LRA=11"), "-16 LUFS loudnorm required: {fg}");
        assert!(fg.contains("aresample=48000"), "48kHz resample required: {fg}");

        // Explicit opt-out disables ducking & loudnorm cleanly.
        let opt_out: Vec<_> = tracks
            .into_iter()
            .map(|mut t| {
                t.duck = Some(false);
                t.loudnorm = Some(false);
                t
            })
            .collect();
        let (fg_no, pad_no) = build_ffmpeg_audio_filtergraph(&opt_out).expect("opt out filtergraph");
        assert_eq!(pad_no, "[apre]");
        assert!(!fg_no.contains("sidechaincompress"));
        assert!(!fg_no.contains("loudnorm"));
    }

    #[test]
    fn aud01_two_pass_loudnorm_json_parse_and_filtergraph() {
        let stderr = r#"
[Parsed_loudnorm_3 @ 000001] {
	"input_i" : "-21.40",
	"input_tp" : "-3.15",
	"input_lra" : "6.20",
	"input_thresh" : "-31.80",
	"output_i" : "-16.02",
	"output_tp" : "-1.00",
	"output_lra" : "5.10",
	"output_thresh" : "-26.30",
	"normalization_type" : "linear",
	"target_offset" : "0.02"
}
"#;
        let m = parse_loudnorm_json(stderr).expect("parse loudnorm Pass 1 JSON");
        assert!((m.input_i - (-21.40)).abs() < 1e-3);
        assert!((m.input_tp - (-3.15)).abs() < 1e-3);
        assert!((m.target_offset - 0.02).abs() < 1e-3);

        let tracks = vec![AudioTrackSpec {
            path: PathBuf::from("audio/vo_01.wav"),
            start_s: 0.0,
            volume: 1.0,
            kind: Some("vo".into()),
            duck: None,
            loudnorm: None,
        }];
        let (fg, pad) =
            build_ffmpeg_audio_filtergraph_with_measured(&tracks, Some(&m)).expect("2-pass fg");
        assert_eq!(pad, "[aout]");
        assert!(fg.contains("measured_I=-21.40"), "got: {fg}");
        assert!(fg.contains("measured_TP=-3.15"), "got: {fg}");
        assert!(fg.contains("linear=true"), "got: {fg}");
        assert!(fg.contains("adelay=0:all=1"), "got: {fg}");
        assert!(
            fg.contains("aformat=channel_layouts=stereo"),
            "stereo layout must be preserved across mono/stereo mix: {fg}"
        );
    }

    #[test]
    fn vse_audio_stack_renders_to_wav_and_builds_twopass_filtergraph() {
        use crate::sequencer::strips::{Strip, StripKind, StripModifier, StripStack};
        use std::collections::BTreeMap;

        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize)
            .map(|i| 0.4 * (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("sfx_eq".to_string(), samples);

        let mut stack = StripStack::new();
        let mut strip = Strip::new("sfx_eq", "SFX EQ", StripKind::Sound, 1, 0, 24);
        strip.pan_keys = vec![[0.0, 0.5]];
        strip.strip_modifiers = vec![
            StripModifier::SoundPitch {
                semitones: 5.0,
                cents: 0.0,
            },
            StripModifier::SoundEqualizerCurve {
                points: vec![[30.0, -6.0], [1000.0, 6.0], [20000.0, 0.0]],
            },
        ];
        stack.add_strip(strip).unwrap();

        let tmp_wav = std::env::temp_dir().join("aetheria_vse_export_bridge_test.wav");
        let _ = std::fs::remove_file(&tmp_wav);
        let cam = Camera3D {
            eye: Vec3::new(0.0, 0.0, 2.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_deg: 45.0,
            near: 0.05,
            far: 100.0,
            roll_deg: 0.0,
            ortho_height: None,
        };
        let track = render_vse_audio_stack_to_wav_track(&stack, &sources, 25.0, 1.0, &cam, &tmp_wav)
            .expect("render vse wav")
            .expect("some track");
        assert!(track.path.is_file());
        let bytes = std::fs::read(&track.path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        let (fg, pad) = build_ffmpeg_audio_filtergraph_with_measured(&[track], None).unwrap();
        assert_eq!(pad, "[aout]");
        assert!(fg.contains("aformat=channel_layouts=stereo"));
        let _ = std::fs::remove_file(&tmp_wav);
    }
}
