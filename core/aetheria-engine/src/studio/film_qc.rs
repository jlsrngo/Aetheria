use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::film_continuity::check_film_continuity;
use super::film_project::schema::{AudioTrackKind, LoadedFilmBundle, TransitionKind};
use super::film_project::validator::{resolve_project_doc_path, validate_film_bundle};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FilmQcLevel {
    Animation,
    Visual,
    Audio,
    FilmCoherence,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilmQcDefect {
    pub level: FilmQcLevel,
    pub severity: String,
    pub defect_code: String,
    pub scene_id: Option<String>,
    pub shot_id: Option<String>,
    pub audio_clip_id: Option<String>,
    pub message: String,
    pub suggested_fix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedShotVisualSample {
    pub mean_luma: f64,
    pub frame_delta_luma: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WavPcmMetrics {
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_sec: f64,
    pub peak_linear: f64,
    pub peak_dbfs: f64,
    pub rms_linear: f64,
    pub clipping_samples: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmQcReport {
    pub passed: bool,
    pub max_correction_attempts: u32,
    pub checked_levels: Vec<FilmQcLevel>,
    pub defects: Vec<FilmQcDefect>,
}

/// Parses an uncompressed 16-bit PCM WAV file directly without requiring external processes.
pub fn analyze_wav_pcm_metrics(wav_path: &Path) -> Result<WavPcmMetrics, String> {
    let bytes = std::fs::read(wav_path)
        .map_err(|e| format!("Gagal membaca WAV '{}': {e}", wav_path.display()))?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!(
            "Header WAV tidak valid pada '{}'",
            wav_path.display()
        ));
    }
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]).max(1);
    let sample_rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]).max(1);

    let mut pos = 12usize;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_len = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let payload_start = pos + 8;
        let payload_end = (payload_start + chunk_len).min(bytes.len());
        if chunk_id == b"data" {
            data_slice = Some(&bytes[payload_start..payload_end]);
            break;
        }
        pos = payload_start + chunk_len + (chunk_len % 2);
    }
    let data = data_slice.ok_or_else(|| "Chunk 'data' tidak ditemukan di WAV".to_string())?;
    let total_samples = data.len() / 2;
    if total_samples == 0 {
        return Err("Data PCM WAV kosong".to_string());
    }

    let mut peak_linear = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut clipping_samples = 0usize;
    for chunk in data.chunks_exact(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]);
        let norm = (f64::from(s)).abs() / 32768.0;
        if norm > peak_linear {
            peak_linear = norm;
        }
        if s >= 32700 || s <= -32700 {
            clipping_samples += 1;
        }
        sum_sq += norm * norm;
    }
    let rms_linear = (sum_sq / (total_samples as f64)).sqrt();
    let peak_dbfs = if peak_linear > 1e-9 {
        20.0 * peak_linear.log10()
    } else {
        -120.0
    };
    let frames = total_samples / usize::from(channels);
    let duration_sec = (frames as f64) / f64::from(sample_rate);

    Ok(WavPcmMetrics {
        sample_rate,
        channels,
        duration_sec,
        peak_linear,
        peak_dbfs,
        rms_linear,
        clipping_samples,
    })
}

fn check_levels_json_activity(levels_path: &Path) -> Result<bool, String> {
    let raw = std::fs::read_to_string(levels_path)
        .map_err(|e| format!("Gagal membaca levels.json '{}': {e}", levels_path.display()))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("JSON korup pada '{}': {e}", levels_path.display()))?;
    let peaks = val
        .get("levels")
        .or_else(|| val.get("rms"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array());
    let Some(arr) = peaks else {
        return Ok(false);
    };
    Ok(arr.iter().filter_map(Value::as_f64).any(|v| v > 0.02))
}

/// Evaluates a structured film project across 4 QC levels (`Animation`, `Visual`, `Audio`,
/// `FilmCoherence`) and pinpoints actionable defects per `shotId`/`audioClipId`.
pub fn evaluate_film_qc(
    project_dir: &Path,
    bundle: &LoadedFilmBundle,
    rendered_samples: Option<&HashMap<String, RenderedShotVisualSample>>,
    max_correction_attempts: u32,
) -> FilmQcReport {
    let mut defects = Vec::new();
    let shot_map: HashMap<&str, &super::film_project::schema::ShotSchema> =
        bundle.shots.iter().map(|s| (s.id.as_str(), s)).collect();

    // Level 1: Animation & schema contract checks
    if let Err(schema_errs) = validate_film_bundle(bundle, Some(project_dir)) {
        for msg in schema_errs {
            defects.push(FilmQcDefect {
                level: FilmQcLevel::Animation,
                severity: "error".into(),
                defect_code: "SCHEMA_VALIDATION_ERROR".into(),
                scene_id: None,
                shot_id: None,
                audio_clip_id: None,
                message: msg,
                suggested_fix: "Perbaiki referensi atau durasi shot sesuai validator Fase 1."
                    .into(),
            });
        }
    }

    // Level 1b: Validate shot-level UniversalMotionDoc through Unified Motion Coordinator
    for shot in &bundle.shots {
        if let Some(ref um_doc) = shot.universal_motion {
            if let Err(err) = super::motion_orchestrator::validate_orchestrated_doc(um_doc) {
                defects.push(FilmQcDefect {
                    level: FilmQcLevel::Animation,
                    severity: "error".into(),
                    defect_code: "MOTION_COORDINATOR_CONFLICT".into(),
                    scene_id: Some(shot.scene_id.clone()),
                    shot_id: Some(shot.id.clone()),
                    audio_clip_id: None,
                    message: err,
                    suggested_fix: "Gunakan BlendMode::Additive atau pisahkan window kinematika agar tidak saling Override.".into(),
                });
            }
        }
    }

    // Level 2 & 4: Continuity + Visual frame sample inspection
    let continuity = check_film_continuity(bundle);
    for v in continuity.violations {
        let level = if v.code == "COSTUME_MISMATCH" || v.code == "LIGHTING_MISMATCH" {
            FilmQcLevel::Visual
        } else {
            FilmQcLevel::FilmCoherence
        };
        defects.push(FilmQcDefect {
            level,
            severity: v.severity,
            defect_code: v.code,
            scene_id: Some(v.scene_id),
            shot_id: if v.shot_id.is_empty() {
                None
            } else {
                Some(v.shot_id)
            },
            audio_clip_id: None,
            message: v.message,
            suggested_fix:
                "Selaraskan skinPreset/prop/axis kamera shot terhadap Scene & AssetBible.".into(),
        });
    }

    if let Some(samples) = rendered_samples {
        for shot in &bundle.shots {
            if let Some(sample) = samples.get(&shot.id) {
                if sample.mean_luma < 0.015 {
                    defects.push(FilmQcDefect {
                        level: FilmQcLevel::Visual,
                        severity: "error".into(),
                        defect_code: "BLANK_RENDER_FRAME".into(),
                        scene_id: Some(shot.scene_id.clone()),
                        shot_id: Some(shot.id.clone()),
                        audio_clip_id: None,
                        message: format!("Shot '{}' terdeteksi frame gelap/blank (luma {:.3})", shot.id, sample.mean_luma),
                        suggested_fix: format!("Periksa pencahayaan/script render pada shot '{}', perbaiki lalu render parsial shot itu saja.", shot.id),
                    });
                } else if sample.frame_delta_luma < 1e-4 && shot.duration_sec >= 1.0 {
                    defects.push(FilmQcDefect {
                        level: FilmQcLevel::Animation,
                        severity: "warning".into(),
                        defect_code: "STATIC_FROZEN_SHOT".into(),
                        scene_id: Some(shot.scene_id.clone()),
                        shot_id: Some(shot.id.clone()),
                        audio_clip_id: None,
                        message: format!(
                            "Shot '{}' tampak membeku tanpa perubahan antar-frame",
                            shot.id
                        ),
                        suggested_fix: format!(
                            "Tambahkan kamera motion/keyframe animasi pada shot '{}'.",
                            shot.id
                        ),
                    });
                }
            }
        }
    }

    // Level 3: Audio & lip-sync technical inspection
    for clip in &bundle.audio.clips {
        let clip_dur = clip.end_sec - clip.start_sec;
        if let Some(ref sid) = clip.shot_id {
            if let Some(shot) = shot_map.get(sid.as_str()) {
                if clip.track == AudioTrackKind::Dialogue && clip_dur > shot.duration_sec + 0.05 {
                    defects.push(FilmQcDefect {
                        level: FilmQcLevel::Audio,
                        severity: "error".into(),
                        defect_code: "DIALOGUE_SHOT_TRUNCATION".into(),
                        scene_id: Some(shot.scene_id.clone()),
                        shot_id: Some(shot.id.clone()),
                        audio_clip_id: Some(clip.id.clone()),
                        message: format!(
                            "Dialog '{}' ({:.2}s) melebihi durasi shot '{}' ({:.2}s)",
                            clip.id, clip_dur, shot.id, shot.duration_sec
                        ),
                        suggested_fix: format!(
                            "Perpanjang durationSec shot '{}' ke >= {:.2}s",
                            shot.id, clip_dur
                        ),
                    });
                }
            }
        }

        if let Ok(wav_abs) = resolve_project_doc_path(project_dir, &clip.asset_path) {
            if wav_abs.is_file() {
                if let Ok(metrics) = analyze_wav_pcm_metrics(&wav_abs) {
                    if metrics.peak_dbfs > -0.1 || metrics.clipping_samples > 0 {
                        defects.push(FilmQcDefect {
                            level: FilmQcLevel::Audio,
                            severity: "error".into(),
                            defect_code: "AUDIO_CLIPPING".into(),
                            scene_id: clip.scene_id.clone(),
                            shot_id: clip.shot_id.clone(),
                            audio_clip_id: Some(clip.id.clone()),
                            message: format!(
                                "Audio '{}' mengalami clipping ({:.2} dBFS, {} samples)",
                                clip.id, metrics.peak_dbfs, metrics.clipping_samples
                            ),
                            suggested_fix: format!(
                                "Turunkan gainDb klip '{}' minimal -3.0 dB dan normalisasi ulang.",
                                clip.id
                            ),
                        });
                    }
                    let silence_allowed = clip
                        .shot_id
                        .as_deref()
                        .and_then(|sid| shot_map.get(sid))
                        .map(|s| s.silence_allowed)
                        .unwrap_or(false);
                    if !silence_allowed && metrics.rms_linear < 1e-4 {
                        defects.push(FilmQcDefect {
                            level: FilmQcLevel::Audio,
                            severity: "warning".into(),
                            defect_code: "DEAD_SILENCE_AUDIO".into(),
                            scene_id: clip.scene_id.clone(),
                            shot_id: clip.shot_id.clone(),
                            audio_clip_id: Some(clip.id.clone()),
                            message: format!(
                                "Audio '{}' nyaris hening (RMS {:.5})",
                                clip.id, metrics.rms_linear
                            ),
                            suggested_fix: format!(
                                "Periksa sintesis WAV atau gainDb pada klip '{}'.",
                                clip.id
                            ),
                        });
                    }
                }
            }
        }

        if clip.track == AudioTrackKind::Dialogue {
            if let Some(ref lp) = clip.levels_path {
                if let Ok(lp_abs) = resolve_project_doc_path(project_dir, lp) {
                    if lp_abs.is_file() {
                        if let Ok(active) = check_levels_json_activity(&lp_abs) {
                            if !active {
                                defects.push(FilmQcDefect {
                                    level: FilmQcLevel::Audio,
                                    severity: "warning".into(),
                                    defect_code: "LIPSYNC_FLAT_ENVELOPE".into(),
                                    scene_id: clip.scene_id.clone(),
                                    shot_id: clip.shot_id.clone(),
                                    audio_clip_id: Some(clip.id.clone()),
                                    message: format!("Envelope lip-sync '{}' tidak memiliki aktivitas vokal (>0.02)", lp),
                                    suggested_fix: format!("Re-ekstrak levels.json dari WAV dialog '{}'.", clip.asset_path),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Level 4: Transition duration coherence vs adjacent video clips
    for pair in bundle.timeline.video_clips.windows(2) {
        if let Some(ref tr) = pair[1].transition_in {
            if tr.kind != TransitionKind::Cut {
                let len_a = pair[0].out_frame.saturating_sub(pair[0].in_frame);
                let len_b = pair[1].out_frame.saturating_sub(pair[1].in_frame);
                let max_tr = len_a.min(len_b) / 2;
                if tr.duration_frames > max_tr {
                    defects.push(FilmQcDefect {
                        level: FilmQcLevel::FilmCoherence,
                        severity: "warning".into(),
                        defect_code: "TRANSITION_EXCEEDS_HALF_SHOT".into(),
                        scene_id: Some(pair[1].scene_id.clone()),
                        shot_id: Some(pair[1].shot_id.clone()),
                        audio_clip_id: None,
                        message: format!(
                            "Transisi pada clip '{}' ({} frame) melebihi setengah durasi shot tetangga ({} frame)",
                            pair[1].id, tr.duration_frames, max_tr
                        ),
                        suggested_fix: format!("Kurangi durationFrames transisi '{}' ke <= {max_tr}.", pair[1].id),
                    });
                }
            }
        }
    }

    FilmQcReport {
        passed: !defects.iter().any(|d| d.severity == "error"),
        max_correction_attempts: max_correction_attempts.clamp(1, 3),
        checked_levels: vec![
            FilmQcLevel::Animation,
            FilmQcLevel::Visual,
            FilmQcLevel::Audio,
            FilmQcLevel::FilmCoherence,
        ],
        defects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::film_project::tests::sample_two_scene_four_shot_bundle;

    fn write_test_wav(path: &Path, amp: f64, sr: u32, dur_sec: f64) {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).unwrap();
        }
        let n = (f64::from(sr) * dur_sec) as usize;
        let data_len = (n * 2) as u32;
        let riff_len = 36 + data_len;
        let mut out = Vec::with_capacity(44 + n * 2);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_len.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..n {
            let v = (amp
                * (2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(sr)).sin()
                * 32767.0)
                .clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn detects_audio_clipping_blank_frame_and_dialogue_overrun_targeting_specific_shot() {
        let dir = std::env::temp_dir().join("aetheria_fp_qc_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("audio")).unwrap();

        let mut bundle = sample_two_scene_four_shot_bundle();
        // Clean baseline
        write_test_wav(&dir.join("audio/vo_01.wav"), 0.5, 24000, 1.5);
        write_test_wav(&dir.join("audio/bgm.wav"), 0.25, 24000, 4.0);
        std::fs::write(
            dir.join("audio/vo_01_levels.json"),
            serde_json::json!({ "levels": [0.0, 0.25, 0.42, 0.1] }).to_string(),
        )
        .unwrap();

        let mut clean_samples = HashMap::new();
        clean_samples.insert(
            "shot_01".to_string(),
            RenderedShotVisualSample {
                mean_luma: 0.42,
                frame_delta_luma: 0.08,
            },
        );
        let ok_report = evaluate_film_qc(&dir, &bundle, Some(&clean_samples), 3);
        assert!(
            ok_report.passed,
            "expected clean QC pass, got {:?}",
            ok_report.defects
        );

        // Inject clipping WAV, dialogue truncation on shot_01, and blank frame on shot_02
        write_test_wav(&dir.join("audio/vo_01.wav"), 1.0, 24000, 1.5);
        bundle.audio.clips[0].end_sec = 3.5; // > shot_01 2.0s
        clean_samples.insert(
            "shot_02".to_string(),
            RenderedShotVisualSample {
                mean_luma: 0.0,
                frame_delta_luma: 0.0,
            },
        );

        let bad_report = evaluate_film_qc(&dir, &bundle, Some(&clean_samples), 5);
        assert!(!bad_report.passed);
        assert_eq!(bad_report.max_correction_attempts, 3);
        assert!(bad_report
            .defects
            .iter()
            .any(|d| d.defect_code == "AUDIO_CLIPPING"
                && d.audio_clip_id.as_deref() == Some("clip_dl_01")));
        assert!(bad_report
            .defects
            .iter()
            .any(|d| d.defect_code == "DIALOGUE_SHOT_TRUNCATION"
                && d.shot_id.as_deref() == Some("shot_01")));
        assert!(bad_report
            .defects
            .iter()
            .any(|d| d.defect_code == "BLANK_RENDER_FRAME"
                && d.shot_id.as_deref() == Some("shot_02")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
