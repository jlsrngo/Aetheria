//! WAV/words duration readers, scene-audio validation, and path resolution.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::film::project_registry::{
    create_studio_project, resolve_active_project_or_film_root, PROJECTS_DIR_NAME,
};
use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

use super::types::{SceneAudioEntry, DEFAULT_DURATION_WARN_TOL_SEC};

pub(crate) fn sanitize_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}

pub(crate) fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub(crate) fn infer_default_lang(voice: Option<&str>, engine: Option<&str>) -> &'static str {
    if engine.is_some_and(|e| e.eq_ignore_ascii_case("kokoro")) {
        return "en";
    }
    if let Some(v) = voice {
        let lower = v.trim().to_ascii_lowercase();
        if lower == "aetheria_en"
            || lower.starts_with("en-")
            || lower.starts_with("en_")
            || lower.starts_with("af_")
            || lower.starts_with("am_")
            || lower.starts_with("bf_")
            || lower.starts_with("bm_")
        {
            return "en";
        }
    }
    "id"
}

/// Parses exact duration in seconds from a RIFF WAV file header (`fmt ` + `data` chunks).
pub(crate) fn read_wav_duration_secs(wav_path: &Path) -> Result<f64, String> {
    let bytes = std::fs::read(wav_path)
        .map_err(|e| format!("Failed reading WAV '{}': {}", wav_path.display(), e))?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!(
            "Invalid RIFF/WAVE header in '{}'",
            wav_path.display()
        ));
    }
    let mut offset = 12usize;
    let mut byte_rate: Option<u32> = None;
    let mut data_bytes: Option<u32> = None;

    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let payload_start = offset + 8;
        let payload_end = payload_start.saturating_add(chunk_size).min(bytes.len());

        if chunk_id == b"fmt " && payload_end - payload_start >= 16 {
            let sr = u32::from_le_bytes([
                bytes[payload_start + 4],
                bytes[payload_start + 5],
                bytes[payload_start + 6],
                bytes[payload_start + 7],
            ]);
            let br = u32::from_le_bytes([
                bytes[payload_start + 8],
                bytes[payload_start + 9],
                bytes[payload_start + 10],
                bytes[payload_start + 11],
            ]);
            let channels = u16::from_le_bytes([bytes[payload_start + 2], bytes[payload_start + 3]]);
            let bits = u16::from_le_bytes([bytes[payload_start + 14], bytes[payload_start + 15]]);
            let computed = sr
                .saturating_mul(channels as u32)
                .saturating_mul((bits as u32).max(8) / 8);
            byte_rate = Some(if br > 0 { br } else { computed });
        } else if chunk_id == b"data" {
            data_bytes = Some((payload_end - payload_start) as u32);
            break;
        }

        let padded = chunk_size + (chunk_size % 2);
        offset = payload_start.saturating_add(padded);
    }

    match (byte_rate, data_bytes) {
        (Some(br), Some(db)) if br > 0 => Ok(db as f64 / br as f64),
        _ => Err(format!(
            "Missing fmt/data chunk or zero byte_rate in WAV '{}'",
            wav_path.display()
        )),
    }
}

pub(crate) fn read_words_duration_secs(words_path: &Path) -> Option<f64> {
    let raw = std::fs::read_to_string(words_path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    val.get("duration")
        .and_then(|v| v.as_f64())
        .filter(|d| d.is_finite() && *d > 0.0)
}

fn resolve_film_asset(film_dir: &Path, rel: &str) -> Option<PathBuf> {
    let clean = rel.trim().trim_start_matches('/').replace('\\', "/");
    if clean.is_empty() || clean.contains("..") {
        return None;
    }
    let cand = film_dir.join(&clean);
    if contains_path(film_dir, &cand) && cand.is_file() {
        return Some(cand);
    }
    None
}

/// Enforces that no scene's duration is shorter than its final WAV audio (preventing export overlap)
/// and emits non-fatal warnings when dead air after WAV exceeds `warn_tolerance`.
pub(crate) fn validate_scenes_audio_durations(
    film_dir: &Path,
    scenes: &[SceneAudioEntry],
    warn_tolerance: f64,
) -> Result<Vec<Value>, Value> {
    let mut warnings = Vec::new();
    let tol = if warn_tolerance.is_finite() && warn_tolerance >= 0.0 {
        warn_tolerance
    } else {
        DEFAULT_DURATION_WARN_TOL_SEC
    };

    for sc in scenes {
        if sc.audio.is_none() && sc.words.is_none() {
            continue;
        }
        let wav_rel = match sc.audio.as_deref() {
            Some(a) => a,
            None => continue,
        };
        let Some(wav_path) = resolve_film_asset(film_dir, wav_rel) else {
            return Err(json!({
                "ok": false,
                "code": "MISSING_SCENE_AUDIO_FILE",
                "sceneId": sc.id,
                "error": format!("Scene '{}' declares audio '{}' which does not exist in film folder.", sc.id, wav_rel)
            }));
        };
        let wav_dur = read_wav_duration_secs(&wav_path).map_err(|e| {
            json!({
                "ok": false,
                "code": "INVALID_SCENE_AUDIO_WAV",
                "sceneId": sc.id,
                "error": e
            })
        })?;
        let final_wav_dur = sc
            .words
            .as_deref()
            .and_then(|w| resolve_film_asset(film_dir, w))
            .and_then(|wp| read_words_duration_secs(&wp))
            .map(|wd| wav_dur.max(wd))
            .unwrap_or(wav_dur);

        if sc.duration + 0.005 < final_wav_dur {
            let shortfall = final_wav_dur - sc.duration;
            return Err(json!({
                "ok": false,
                "code": "AUDIO_LONGER_THAN_SCENE",
                "sceneId": sc.id,
                "sceneDuration": round3(sc.duration),
                "wavDuration": round3(final_wav_dur),
                "shortfallSec": round3(shortfall),
                "error": format!(
                    "Scene '{}' duration ({:.3}s) is {:.3}s shorter than WAV duration ({:.3}s); narration would overlap or clip into the next scene during export. Set duration >= {:.3}s or run film_audio.",
                    sc.id, sc.duration, shortfall, final_wav_dur, final_wav_dur
                )
            }));
        }

        let excess = sc.duration - final_wav_dur;
        if excess > tol {
            warnings.push(json!({
                "code": "AUDIO_SCENE_TOO_LONG",
                "sceneId": sc.id,
                "sceneDuration": round3(sc.duration),
                "wavDuration": round3(final_wav_dur),
                "excessPauseSec": round3(excess),
                "message": format!(
                    "Scene '{}' duration ({:.3}s) exceeds WAV duration ({:.3}s) by {:.3}s (empty pause > {:.1}s tolerance).",
                    sc.id, sc.duration, final_wav_dur, excess, tol
                )
            }));
        }
    }

    Ok(warnings)
}

pub(crate) fn resolve_target_film_dir(ws_root: &Path, title: &str) -> Result<PathBuf, String> {
    let projects_root = ws_root.join(PROJECTS_DIR_NAME);
    if let Some(active) = resolve_active_project_or_film_root(ws_root) {
        if active != ws_root
            && active.starts_with(&projects_root)
            && contains_path(ws_root, &active)
        {
            return Ok(active);
        }
    }
    let created = create_studio_project(ws_root, title)?;
    let dir = projects_root.join(&created.id);
    if !contains_path(ws_root, &dir) {
        return Err("Film audio project path escaped workspace root.".to_string());
    }
    Ok(dir)
}

pub(crate) fn resolve_isolated_lexicon(
    ws_root: &Path,
    film_dir: &Path,
    explicit: Option<&str>,
    workspace_dir: &str,
) -> Option<PathBuf> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(resolved) = resolve_isolated_path(workspace_dir, raw) {
            if resolved.is_file() {
                return Some(resolved);
            }
        }
    }
    for cand in [
        film_dir.join("pronunciation_lexicon.json"),
        film_dir
            .join(".aetheria")
            .join("pronunciation_lexicon.json"),
        ws_root.join(".aetheria").join("pronunciation_lexicon.json"),
        ws_root.join("pronunciation_lexicon.json"),
    ] {
        if contains_path(ws_root, &cand) && cand.is_file() {
            return Some(cand);
        }
    }
    None
}
