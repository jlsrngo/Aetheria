//! Audio timeline mixdown, AV-sync decisions, waveform peaks and
//! spatial gain/pan (`scene_core::sequencer::audio_mix`, K-CMP16.1).
//!
//! Mixdown renders a `StripStack` frame range to interleaved stereo
//! samples. Placement reuses the VSE resolution (`strips_at`, so
//! meta retiming, mute and channel mute apply): for each timeline
//! frame, each active leaf sound strip contributes the source
//! samples its resolved `source_frame` maps to, scaled by the
//! strip volume/pan fcurves and optional 3D spatialization.
//! Pitch-corrected strips instead time-stretch their whole buffer
//! once (WSOLA, mean retiming speed) and are laid out sequentially
//! at their timeline start (top-level placement in v1).
//!
//! Preparation order per strip: source → pitch-correction stretch
//! (if flagged) → pitch-fcurve average shift → sound-modifier chain.

use super::sound::{apply_pitch, apply_sound_modifiers};
use super::strips::{Strip, StripKind, StripStack};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// AV-sync playback mode (K-CMP16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvSyncMode {
    /// Keep A/V aligned within tolerance: hold or drop video frames.
    #[default]
    SyncToAudio,
    /// Never hold: drop late video frames, present early ones.
    FrameDropping,
    /// Ignore clocks: present every video frame.
    PlayEveryFrame,
}

/// What the player should do with the next video frame (K-CMP16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDecision {
    Present,
    DropVideoFrame,
    HoldVideoFrame,
}

/// Decides video presentation from audio/video clock drift
/// (K-CMP16.1). `drift = video_time - audio_time` (positive = video
/// ahead/late). SyncToAudio holds for sub-frame drift beyond the
/// tolerance (either sign) and drops whole frames once a full frame
/// is late; FrameDropping never holds; PlayEveryFrame ignores drift.
pub fn sync_decision(
    mode: AvSyncMode,
    audio_time_s: f32,
    video_time_s: f32,
    tolerance_s: f32,
    video_frame_duration_s: f32,
) -> Result<SyncDecision, String> {
    for (name, v) in [
        ("audio_time_s", audio_time_s),
        ("video_time_s", video_time_s),
        ("tolerance_s", tolerance_s),
        ("video_frame_duration_s", video_frame_duration_s),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] sync {name} must be finite (got {v})"));
        }
    }
    if tolerance_s < 0.0 {
        return Err(format!(
            "[CHECK] sync tolerance must be >= 0 (got {tolerance_s})"
        ));
    }
    if video_frame_duration_s <= 0.0 {
        return Err(format!(
            "[CHECK] sync frame duration must be > 0 (got {video_frame_duration_s})"
        ));
    }
    let drift = video_time_s - audio_time_s;
    Ok(match mode {
        AvSyncMode::PlayEveryFrame => SyncDecision::Present,
        AvSyncMode::FrameDropping => {
            if drift >= video_frame_duration_s {
                SyncDecision::DropVideoFrame
            } else {
                SyncDecision::Present
            }
        }
        AvSyncMode::SyncToAudio => {
            if drift > tolerance_s {
                if drift >= video_frame_duration_s {
                    SyncDecision::DropVideoFrame
                } else {
                    SyncDecision::HoldVideoFrame
                }
            } else if drift < -tolerance_s {
                SyncDecision::HoldVideoFrame
            } else {
                SyncDecision::Present
            }
        }
    })
}

/// Min/max peak pairs per bucket for waveform display (K-CMP16.1).
/// `buckets` must be > 0; empty input yields zero peaks.
pub fn waveform_peaks(samples: &[f32], buckets: usize) -> Result<Vec<(f32, f32)>, String> {
    if buckets == 0 {
        return Err("[CHECK] waveform buckets must be > 0".into());
    }
    if samples.is_empty() {
        return Ok(vec![(0.0, 0.0); buckets]);
    }
    let mut out = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let start = b * samples.len() / buckets;
        let end = (((b + 1) * samples.len()) / buckets).max(start + 1).min(samples.len());
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &s in &samples[start..end] {
            lo = lo.min(s);
            hi = hi.max(s);
        }
        out.push((lo, hi));
    }
    Ok(out)
}

/// Distance gain + stereo pan for a 3D-positioned source (K-CMP16.1):
/// gain = `reference_distance / distance` clamped to ≤ 1 (unity
/// inside the reference distance); pan is the projection of the
/// source direction onto the listener's right vector.
pub fn spatial_gain_pan(
    listener: [f32; 3],
    source: [f32; 3],
    listener_forward: [f32; 3],
    reference_distance: f32,
) -> (f32, f32) {
    let to = Vec3::from_array(source) - Vec3::from_array(listener);
    let dist = to.length();
    let gain = if reference_distance > 0.0 && dist > 1e-6 {
        (reference_distance / dist).min(1.0)
    } else {
        1.0
    };
    let fwd = Vec3::from_array(listener_forward);
    let right = fwd.cross(Vec3::Y);
    let pan = if dist > 1e-6 && right.length() > 1e-6 {
        to.normalize().dot(right.normalize()).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (gain, pan)
}

/// Prepares one strip's sample buffer (K-CMP16.1 order documented
/// at module level). Missing sources yield an empty buffer.
fn prepare_buffer(leaf: &Strip, src: &[f32], sample_rate: u32) -> Result<Vec<f32>, String> {
    let mut buf = if leaf.pitch_correction {
        leaf.retime_audio_samples(src, sample_rate)?
    } else {
        src.to_vec()
    };
    if !leaf.pitch_keys.is_empty() {
        let mid = (leaf.start_frame + leaf.end_frame) as f32 * 0.5;
        let semis = leaf.pitch_semitones_at(mid);
        if semis != 0.0 {
            buf = apply_pitch(&buf, semis, 0.0)?;
        }
    }
    if !leaf.strip_modifiers.is_empty() {
        buf = apply_sound_modifiers(&buf, sample_rate, &leaf.strip_modifiers)?;
    }
    Ok(buf)
}

fn ensure_prepared(
    prepared: &mut BTreeMap<String, (Vec<f32>, bool)>,
    leaf: &Strip,
    sources: &BTreeMap<String, Vec<f32>>,
    sample_rate: u32,
) -> Result<(), String> {
    if prepared.contains_key(&leaf.id) {
        return Ok(());
    }
    let buf = match sources.get(&leaf.id) {
        Some(src) => prepare_buffer(leaf, src, sample_rate)?,
        None => Vec::new(),
    };
    prepared.insert(leaf.id.clone(), (buf, leaf.pitch_correction));
    Ok(())
}

/// Renders the stack's audio for a frame range to stereo samples
/// (K-CMP16.1). `sources` maps strip id → mono samples (decoded
/// media buffers; decoders are the audio engine's job).
pub fn mixdown_stereo(
    stack: &StripStack,
    sources: &BTreeMap<String, Vec<f32>>,
    sample_rate: u32,
    fps: f32,
    frame_start: i32,
    frame_end: i32,
    listener: [f32; 3],
    listener_forward: [f32; 3],
) -> Result<Vec<[f32; 2]>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] mixdown sample rate must be > 0".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] mixdown fps must be finite and > 0 (got {fps})"));
    }
    if frame_end < frame_start {
        return Err(format!(
            "[CHECK] mixdown frame range {frame_start}..={frame_end} is inverted"
        ));
    }
    let spf_f64 = sample_rate as f64 / fps as f64;
    let n_frames = (i64::from(frame_end) - i64::from(frame_start) + 1) as f64;
    let total_f = (n_frames * spf_f64).round();
    if !total_f.is_finite() || total_f < 0.0 || total_f > (u32::MAX as f64 / 4.0) {
        return Err(format!(
            "[CHECK] mixdown sample count {total_f} overflows WAV/buffer limits"
        ));
    }
    let spf = sample_rate as f32 / fps;
    let total = total_f as usize;
    let mut out = vec![[0.0f32; 2]; total];

    // Prepared buffers per strip id (with pitch-correction flag noted).
    let mut prepared: BTreeMap<String, (Vec<f32>, bool)> = BTreeMap::new();

    for frame in frame_start..=frame_end {
        let chunk_start = (((frame - frame_start) as f32) * spf).round() as usize;
        let chunk_end = ((((frame - frame_start + 1) as f32) * spf).round() as usize).min(total);
        if chunk_start >= total {
            break;
        }
        for r in stack.strips_at(frame) {
            if r.kind != StripKind::Sound {
                continue;
            }
            let Some(leaf) = stack.get_strip(&r.id) else {
                continue;
            };
            ensure_prepared(&mut prepared, leaf, sources, sample_rate)?;
            let Some((buf, pitch_corr)) = prepared.get(&r.id) else {
                continue;
            };
            if buf.is_empty() {
                continue;
            }
            let (gain3d, pan3d) = if leaf.sound_3d {
                spatial_gain_pan(listener, leaf.sound_position, listener_forward, 1.0)
            } else {
                (1.0, 0.0)
            };
            if *pitch_corr && stack.strips.iter().any(|s| s.id == r.id) {
                // Sequential layout at the strip's timeline start.
                let base = (((r.start_frame - frame_start) as f32) * spf).round();
                if base < 0.0 {
                    continue;
                }
                let base = base as usize;
                let vol = leaf.volume_at(frame as f32) * gain3d;
                let pan = if leaf.sound_3d { pan3d } else { leaf.pan_at(frame as f32) };
                let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                let (lg, rg) = (ang.cos(), ang.sin());
                let pos_in_buf = chunk_start - base.min(chunk_start);
                for (k, oi) in (chunk_start..chunk_end).enumerate() {
                    let bi = pos_in_buf + k;
                    if bi < buf.len() {
                        out[oi][0] += buf[bi] * vol * lg;
                        out[oi][1] += buf[bi] * vol * rg;
                    }
                }
                continue;
            }
            // Per-frame mapping through the resolved source frame.
            let src_frame0 = r.source_frame - leaf.start_frame - leaf.source_offset;
            let buf_start = (src_frame0 as f32 * spf).round() as i64;
            let vol = leaf.volume_at(frame as f32) * gain3d;
            let pan = if leaf.sound_3d { pan3d } else { leaf.pan_at(frame as f32) };
            let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            let (lg, rg) = (ang.cos(), ang.sin());
            for (k, oi) in (chunk_start..chunk_end).enumerate() {
                let bi = buf_start + k as i64;
                if bi >= 0 && (bi as usize) < buf.len() {
                    let s = buf[bi as usize];
                    out[oi][0] += s * vol * lg;
                    out[oi][1] += s * vol * rg;
                }
            }
        }
    }
    Ok(out)
}

/// Builds Text strips from a `.words.json`-style word-timing array
/// (K-CMP16.1 core/audio bridge): `[{word, start, end}, …]` seconds,
/// optionally wrapped as `{"words": […]}`. Words separated by a
/// pause ≥ 0.8 s start a new cue. Strip end frame =
/// `round(end*fps) - 1` clamped to the start frame.
pub fn text_strips_from_words(
    words_json: &str,
    fps: f32,
    channel: i32,
    id_prefix: &str,
) -> Result<Vec<Strip>, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] words fps must be finite and > 0 (got {fps})"));
    }
    let value: serde_json::Value = serde_json::from_str(words_json)
        .map_err(|e| format!("[CHECK] words JSON parse failed: {e}"))?;
    let arr = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => match o.get("words") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            _ => {
                return Err(
                    "[CHECK] words JSON must be an array or an object with a \"words\" array"
                        .to_string(),
                )
            }
        },
        _ => return Err("[CHECK] words JSON must be an array".to_string()),
    };
    struct Word {
        text: String,
        start: f32,
        end: f32,
    }
    let mut words: Vec<Word> = Vec::new();
    for (i, w) in arr.iter().enumerate() {
        let text = w
            .get("word")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("[CHECK] word #{i} missing string \"word\""))?;
        let start = w
            .get("start")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"start\""))? as f32;
        let end = w
            .get("end")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"end\""))? as f32;
        if !start.is_finite() || !end.is_finite() || end < start {
            return Err(format!(
                "[CHECK] word #{i} has invalid timing {start}..{end}"
            ));
        }
        words.push(Word {
            text: text.to_string(),
            start,
            end,
        });
    }
    let mut cues: Vec<Vec<usize>> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        match cues.last_mut() {
            Some(group) if i > 0 && w.start - words[group[group.len() - 1]].end < 0.8 => {
                group.push(i)
            }
            _ => cues.push(vec![i]),
        }
    }
    let mut strips = Vec::new();
    for (ci, group) in cues.iter().enumerate() {
        let start_f = (words[group[0]].start * fps).round() as i32;
        let end_f = ((words[*group.last().unwrap()].end * fps).round() as i32 - 1).max(start_f);
        let mut strip = Strip::new(
            format!("{id_prefix}_{ci}"),
            format!("{id_prefix} cue {}", ci + 1),
            StripKind::Text,
            channel,
            start_f,
            end_f,
        );
        strip.text = group
            .iter()
            .map(|&i| words[i].text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        strips.push(strip);
    }
    Ok(strips)
}

/// Approximate loudness gain to reach `target_lufs` (K-CMP16.2):
/// `LUFS ≈ 20·log10(RMS)` full-scale (K-weighting deferred —
/// documented approximation; the mixdown gate uses −14 LUFS).
/// Silence cannot be normalized (`[CHECK]`).
pub fn loudness_gain_to_lufs(samples: &[f32], target_lufs: f32) -> Result<f32, String> {
    if !target_lufs.is_finite() {
        return Err(format!("[CHECK] target LUFS must be finite (got {target_lufs})"));
    }
    if samples.is_empty() {
        return Err("[CHECK] cannot loudness-normalize zero samples".into());
    }
    let rms = (samples.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>()
        / samples.len() as f64)
        .sqrt() as f32;
    if rms <= 0.0 || !rms.is_finite() {
        return Err("[CHECK] cannot loudness-normalize silence".into());
    }
    let current_lufs = 20.0 * rms.log10();
    Ok(10f32.powf((target_lufs - current_lufs) / 20.0))
}

fn wav_pcm16_header_sizes(sample_count: usize, sample_rate: u32) -> Result<(u32, u32, u32), String> {
    if sample_rate == 0 {
        return Err("[CHECK] WAV sample rate must be > 0".into());
    }
    let byte_rate = sample_rate
        .checked_mul(4)
        .ok_or_else(|| format!("[CHECK] WAV byte rate overflow for sample_rate={sample_rate}"))?;
    let data_bytes_usize = sample_count
        .checked_mul(4)
        .ok_or("[CHECK] WAV data byte length overflows usize")?;
    let data_bytes = u32::try_from(data_bytes_usize)
        .map_err(|_| "[CHECK] WAV data size exceeds 4 GiB RIFF limit".to_string())?;
    let riff_size = data_bytes
        .checked_add(36)
        .ok_or("[CHECK] WAV RIFF chunk size exceeds 4 GiB RIFF limit")?;
    let _total_len = 44usize
        .checked_add(data_bytes_usize)
        .ok_or("[CHECK] WAV total buffer length overflows usize")?;
    Ok((data_bytes, riff_size, byte_rate))
}

/// Encodes interleaved stereo float samples as a WAV PCM16 byte
/// buffer (K-CMP16.2; samples clamped to [-1, 1] on encode).
pub fn encode_wav_pcm16(samples: &[[f32; 2]], sample_rate: u32) -> Result<Vec<u8>, String> {
    let (data_bytes, riff_size, byte_rate) = wav_pcm16_header_sizes(samples.len(), sample_rate)?;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for pair in samples {
        for &s in pair {
            let clamped = s.clamp(-1.0, 1.0);
            let v16 = (clamped * 32767.0).round() as i16;
            out.extend_from_slice(&v16.to_le_bytes());
        }
    }
    Ok(out)
}

/// Writes a WAV PCM16 mixdown file (K-CMP16.2).
pub fn write_wav_pcm16(
    path: &std::path::Path,
    samples: &[[f32; 2]],
    sample_rate: u32,
) -> Result<(), String> {
    let bytes = encode_wav_pcm16(samples, sample_rate)?;
    std::fs::write(path, bytes)
        .map_err(|e| format!("[CHECK] WAV write to {} failed: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est_freq(samples: &[f32], sr: u32) -> f32 {
        let (a, b) = (samples.len() / 4, samples.len() * 3 / 4);
        let mut c = 0u32;
        for i in (a + 1)..b {
            if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
                c += 1;
            }
        }
        c as f32 * sr as f32 / (b - a).max(1) as f32
    }

    #[test]
    fn sync_decision_table() {
        let tol = 0.005;
        let fd = 0.04;
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.003, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.02, tol, fd).unwrap(),
            SyncDecision::HoldVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.05, tol, fd).unwrap(),
            SyncDecision::DropVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 0.98, tol, fd).unwrap(),
            SyncDecision::HoldVideoFrame
        );
        // FrameDropping never holds.
        assert_eq!(
            sync_decision(AvSyncMode::FrameDropping, 1.0, 0.5, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert_eq!(
            sync_decision(AvSyncMode::FrameDropping, 1.0, 1.05, tol, fd).unwrap(),
            SyncDecision::DropVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::PlayEveryFrame, 1.0, 5.0, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert!(sync_decision(AvSyncMode::SyncToAudio, 0.0, 0.0, -1.0, fd).is_err());
        assert!(sync_decision(AvSyncMode::SyncToAudio, 0.0, 0.0, tol, 0.0).is_err());
    }

    #[test]
    fn peaks_and_spatial_exact() {
        let samples = [0.0f32, 0.5, -0.25, 1.0, -1.0, 0.25];
        let peaks = waveform_peaks(&samples, 3).unwrap();
        assert_eq!(peaks, vec![(0.0, 0.5), (-0.25, 1.0), (-1.0, 0.25)]);
        assert!(waveform_peaks(&samples, 0).is_err());
        assert_eq!(waveform_peaks(&[], 2).unwrap(), vec![(0.0, 0.0), (0.0, 0.0)]);
        // Ahead center: pan 0, gain ref/dist = 1/2.
        let (g, p) = spatial_gain_pan([0.0, 0.0, 0.0], [0.0, 0.0, -2.0], [0.0, 0.0, -1.0], 1.0);
        assert!((g - 0.5).abs() < 1e-6 && p.abs() < 1e-6, "center gain {g} pan {p}");
        // Right: pan 1, gain 1 (inside reference).
        let (g, p) = spatial_gain_pan([0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0);
        assert!((g - 1.0).abs() < 1e-6 && (p - 1.0).abs() < 1e-6, "right gain {g} pan {p}");
        // Left: pan -1.
        let (_, p) = spatial_gain_pan([0.0, 0.0, 0.0], [-0.5, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0);
        assert!((p + 1.0).abs() < 1e-6, "left pan {p}");
    }

    #[test]
    fn mixdown_constant_volume_ramp_and_mutes() {
        let mut sources = BTreeMap::new();
        sources.insert("vo".to_string(), vec![0.5f32; 3200]);
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 9))
            .unwrap();
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(out.len(), 3200);
        let mid = out[1600];
        assert!((mid[0] - 0.35355).abs() < 1e-4 && (mid[1] - 0.35355).abs() < 1e-4, "center mix {mid:?}");
        // Volume keyframe ramp 0 -> 1 across the strip.
        let strip = stack.strips.iter_mut().find(|s| s.id == "vo").unwrap();
        strip.volume_keys = vec![[0.0, 0.0], [9.0, 1.0]];
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert!(out[0][0].abs() < 1e-6, "ramp start silent");
        assert!((out[2880][0] - 0.35355).abs() < 1e-4, "ramp end full: {}", out[2880][0]);
        // Channel mute silences everything.
        stack.set_channel_muted(1, true);
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert!(out.iter().all(|p| p == &[0.0, 0.0]), "channel mute silent");
    }

    #[test]
    fn mixdown_pitch_correction_keeps_pitch() {
        let sr = 8000u32;
        let samples: Vec<f32> = (0..8000)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("vo".to_string(), samples);
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 99))
            .unwrap();
        stack.add_retiming_key("vo", 0, 0.5, 0).unwrap();
        stack.set_pitch_correction("vo", true).unwrap();
        let out = mixdown_stereo(&stack, &sources, sr, 25.0, 0, 49, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(out.len(), 16000);
        let mono: Vec<f32> = out.iter().map(|p| p[0]).collect();
        let f = est_freq(&mono, sr);
        assert!((f - 440.0).abs() < 25.0, "pitch-corrected mix freq {f}");
        let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
        assert!(rms > 0.15, "mix rms {rms}");
    }

    #[test]
    fn words_json_to_text_cues() {
        let json = r#"{"words":[
            {"word":"hello","start":0.0,"end":0.4},
            {"word":"world","start":0.4,"end":0.8},
            {"word":"again","start":2.0,"end":2.4}
        ]}"#;
        let strips = text_strips_from_words(json, 25.0, 5, "sub").unwrap();
        assert_eq!(strips.len(), 2);
        assert_eq!(strips[0].id, "sub_0");
        assert_eq!(strips[0].text, "hello world");
        assert_eq!((strips[0].start_frame, strips[0].end_frame), (0, 19));
        assert_eq!(strips[1].text, "again");
        assert_eq!((strips[1].start_frame, strips[1].end_frame), (50, 59));
        assert_eq!(strips[0].kind, StripKind::Text);
        assert_eq!(strips[0].channel, 5);
        // Validation errors.
        assert!(text_strips_from_words("not json", 25.0, 1, "x").is_err());
        assert!(text_strips_from_words(r#"[{"word":"a"}]"#, 25.0, 1, "x").is_err());
        assert!(text_strips_from_words("[]", 0.0, 1, "x").is_err());
    }

    /// K-CMP16.2: WAV encoding layout + loudness normalization gain.
    #[test]
    fn wav_encoding_and_loudness() {
        let samples = [[0.5f32, -0.5], [2.0, -2.0], [0.0, 1.0]];
        let bytes = encode_wav_pcm16(&samples, 8000).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 8000);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 12);
        let v = |i: usize| i16::from_le_bytes(bytes[44 + i * 2..46 + i * 2].try_into().unwrap());
        assert_eq!(v(0), 16384, "0.5 -> 16384");
        assert_eq!(v(1), -16384);
        assert_eq!(v(2), 32767, "clamped above 1");
        assert_eq!(v(3), -32767, "clamped below -1");
        assert_eq!(v(5), 32767);
        assert!(encode_wav_pcm16(&samples, 0).is_err());
        assert!(
            encode_wav_pcm16(&samples, u32::MAX / 2).is_err(),
            "byte_rate overflow must return explicit error"
        );
        assert!(wav_pcm16_header_sizes((u32::MAX as usize / 4) - 8, 48_000).is_err());
        assert!(wav_pcm16_header_sizes(usize::MAX / 2, 48_000).is_err());
        // File write round-trip size.
        let path = std::env::temp_dir().join("aetheria_mixdown_test.wav");
        write_wav_pcm16(&path, &samples, 8000).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 12);
        let _ = std::fs::remove_file(&path);

        // Loudness: sine amp 0.5 -> RMS 0.3536 -> -9.03 LUFS approx;
        // gain to -14 LUFS must land within 0.15 LUFS after applying.
        let sr = 8000u32;
        let mono: Vec<f32> = (0..8000)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let gain = loudness_gain_to_lufs(&mono, -14.0).unwrap();
        assert!(gain > 0.5 && gain < 0.65, "gain to -14 LUFS: {gain}");
        let scaled: Vec<f32> = mono.iter().map(|s| s * gain).collect();
        let rms = (scaled.iter().map(|v| v * v).sum::<f32>() / scaled.len() as f32).sqrt();
        let lufs = 20.0 * rms.log10();
        assert!((lufs + 14.0).abs() < 0.15, "normalized loudness {lufs}");
        assert!(loudness_gain_to_lufs(&[0.0, 0.0], -14.0).is_err(), "silence rejected");
        assert!(loudness_gain_to_lufs(&mono, f32::NAN).is_err());
    }
}
