//! SFX/BGM synthesis, WAV RMS analysis, and default SFX cues.
use serde_json::{json, Value};
use std::path::Path;
use tokio::process::Command;

use crate::paths::project_root;

use super::durations::round3;

pub(crate) async fn synthesize_scene_sfx(
    sfx_wav_path: &Path,
    sfx_json_path: &Path,
    cues: &[Value],
    duration_sec: f64,
    fps: u32,
) -> Result<(), String> {
    let root = project_root();
    let voicebox_dir = root.join("core").join("audio");
    let cues_json = serde_json::to_string(cues).unwrap_or_else(|_| "[]".to_string());

    let py_code = r#"
import json, sys, wave, struct
from pathlib import Path

vb_dir, out_wav_s, out_json_s, cues_s, dur_s, fps_s = sys.argv[1:7]
sys.path.insert(0, vb_dir)
import sfx_engine as se

cues = json.loads(cues_s)
dur = max(0.25, float(dur_s))
fps = max(1, int(fps_s))
sr = se.SAMPLE_RATE
total_samples = max(1, int(dur * sr))
mix = [0.0] * total_samples
placed = []

for raw in cues:
    if isinstance(raw, str):
        ctype = raw.strip().lower()
        t_sec = 0.0
        vol = 0.35
    elif isinstance(raw, dict):
        ctype = str(raw.get("type") or raw.get("sfx") or "pop").strip().lower()
        if raw.get("time") is not None:
            t_sec = max(0.0, float(raw["time"]))
        elif raw.get("frame") is not None:
            t_sec = max(0.0, float(raw["frame"]) / float(fps))
        else:
            t_sec = 0.0
        vol = max(0.05, min(1.0, float(raw.get("volume", 0.38))))
    else:
        continue

    norm_type = se.normalize_sfx_kind(ctype)
    samples = se.synthesize_sfx(norm_type, vol)

    offset = min(total_samples - 1, int(t_sec * sr))
    for i, smp in enumerate(samples):
        idx = offset + i
        if idx >= total_samples:
            break
        mix[idx] = max(-0.95, min(0.95, mix[idx] + smp))
    placed.append({"type": norm_type, "time": round(t_sec, 3), "volume": round(vol, 2)})

se.write_wav(Path(out_wav_s), mix)
Path(out_json_s).parent.mkdir(parents=True, exist_ok=True)
Path(out_json_s).write_text(json.dumps({"duration": round(dur, 3), "cues": placed}, indent=2), encoding="utf-8")
"#;

    let mut cmd = Command::new("python");
    crate::paths::configure_hidden_tokio_command(&mut cmd);
    cmd.arg("-c")
        .arg(py_code)
        .arg(&voicebox_dir)
        .arg(sfx_wav_path)
        .arg(sfx_json_path)
        .arg(&cues_json)
        .arg(format!("{:.4}", duration_sec))
        .arg(fps.to_string());

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Failed launching Python SFX synthesis: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "SFX synthesis failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

pub(crate) async fn synthesize_showreel_bgm(
    bgm_wav_path: &Path,
    duration_sec: f64,
    bpm: f64,
    scene_index: usize,
    scene_start_sec: f64,
    mood: Option<&str>,
) -> Result<(), String> {
    let voicebox_dir = project_root().join("core").join("audio");
    let py_code = r#"
import sys
from pathlib import Path
vb_dir, out_wav_s, dur_s, bpm_s, idx_s, start_s, mood_s = sys.argv[1:8]
if vb_dir not in sys.path:
    sys.path.insert(0, vb_dir)
import sfx_engine
sfx_engine.generate_showreel_bgm_track(
    Path(out_wav_s),
    float(dur_s),
    float(bpm_s),
    int(idx_s),
    float(start_s),
    mood=mood_s or None,
)
"#;
    let mut cmd = Command::new("python");
    crate::paths::configure_hidden_tokio_command(&mut cmd);
    cmd.arg("-c")
        .arg(py_code)
        .arg(&voicebox_dir)
        .arg(bgm_wav_path)
        .arg(format!("{:.4}", duration_sec.max(0.35)))
        .arg(format!("{:.2}", bpm))
        .arg(scene_index.to_string())
        .arg(format!("{:.4}", scene_start_sec.max(0.0)))
        .arg(mood.unwrap_or(""));

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Failed launching showreel BGM synthesis: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "Showreel BGM synthesis failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Computes per-frame normalized RMS levels (`levels.json`) and optional energy-aligned `words.json`
/// from a WAV file using `sfx_engine.py`.
pub(crate) async fn analyze_wav_rms_and_words(
    wav_path: &Path,
    levels_json_path: &Path,
    words_target: Option<(&Path, &str)>,
    fps: u32,
) -> Result<(), String> {
    let voicebox_dir = project_root().join("core").join("audio");
    let py_code = r#"
import json, sys
from pathlib import Path
vb_dir, wav_s, levels_s, words_s, text_s, fps_s = sys.argv[1:7]
if vb_dir not in sys.path:
    sys.path.insert(0, vb_dir)
import sfx_engine
wav_p = Path(wav_s)
lvl = sfx_engine.compute_wav_rms_levels(wav_p, int(fps_s))
Path(levels_s).parent.mkdir(parents=True, exist_ok=True)
Path(levels_s).write_text(json.dumps(lvl), encoding="utf-8")
if words_s:
    aligned = sfx_engine.align_words_from_wav(wav_p, text_s)
    Path(words_s).parent.mkdir(parents=True, exist_ok=True)
    Path(words_s).write_text(json.dumps(aligned, indent=2), encoding="utf-8")
"#;
    let (words_path_str, words_text) = match words_target {
        Some((wp, txt)) => (wp.to_string_lossy().to_string(), txt.to_string()),
        None => (String::new(), String::new()),
    };
    let mut cmd = Command::new("python");
    crate::paths::configure_hidden_tokio_command(&mut cmd);
    cmd.arg("-c")
        .arg(py_code)
        .arg(&voicebox_dir)
        .arg(wav_path)
        .arg(levels_json_path)
        .arg(&words_path_str)
        .arg(&words_text)
        .arg(fps.max(1).to_string());

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Failed running WAV RMS analyzer: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "WAV RMS analysis failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Generates deterministic default SFX cues (transition + beat accents) when `sfxCues` is omitted.
pub fn default_sfx_cues_for_scene(
    scene_idx: usize,
    total_scenes: usize,
    computed_duration: f64,
    wav_duration: f64,
) -> Vec<Value> {
    let dur = computed_duration.max(0.5);
    let wav = wav_duration.max(0.4).min(dur);
    let entry_type = if scene_idx == 0 { "impact" } else { "whoosh" };
    let entry_vol = if scene_idx == 0 { 0.34 } else { 0.32 };
    let mut cues = vec![json!({
        "type": entry_type,
        "time": 0.04,
        "volume": entry_vol
    })];

    let mid_time = round3((wav * 0.42).clamp(0.45, (dur - 0.35).max(0.45)));
    if mid_time + 0.15 < dur {
        cues.push(json!({
            "type": "pop",
            "time": mid_time,
            "volume": 0.30
        }));
    }

    if dur >= 3.2 {
        let is_last = total_scenes > 1 && scene_idx + 1 == total_scenes;
        let tail_type = if is_last {
            "chime"
        } else if scene_idx % 2 == 1 {
            "typewriter"
        } else {
            "pop"
        };
        let tail_vol = if is_last { 0.34 } else { 0.27 };
        let tail_time =
            round3((wav * 0.78).clamp((mid_time + 0.55).min(dur - 0.25), (dur - 0.25).max(0.6)));
        if tail_time > mid_time + 0.25 && tail_time + 0.12 < dur {
            cues.push(json!({
                "type": tail_type,
                "time": tail_time,
                "volume": tail_vol
            }));
        }
    }

    cues
}
