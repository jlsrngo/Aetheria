//! `film_audio` tool execution (scene voiceover/SFX pipeline).
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tokio::process::Command;

use crate::paths::project_root;
use crate::session::message::emit_event;
use crate::tool::path_guard::resolve_isolated_path;

use super::durations::{
    infer_default_lang, read_wav_duration_secs, read_words_duration_secs, resolve_isolated_lexicon,
    resolve_target_film_dir, round3, sanitize_id, validate_scenes_audio_durations,
};
use super::synth::{
    analyze_wav_rms_and_words, default_sfx_cues_for_scene, synthesize_scene_sfx,
    synthesize_showreel_bgm,
};
use super::types::{
    SceneAudioEntry, SceneAudioManifest, DEFAULT_AUDIO_BUFFER_SEC, DEFAULT_DURATION_WARN_TOL_SEC,
    DEFAULT_MIN_SCENE_SEC,
};

pub async fn execute_film_audio(session_id: &str, workspace_dir: &str, arguments: &Value) -> Value {
    if workspace_dir.trim().is_empty() {
        return json!({ "ok": false, "error": "workspace_dir is empty." });
    }
    let ws_root = Path::new(workspace_dir);

    let raw_scenes = match arguments.get("scenes").and_then(|v| v.as_array()) {
        Some(arr) if !arr.is_empty() => arr,
        _ => {
            return json!({
                "ok": false,
                "error": "Parameter 'scenes' must be a non-empty array of { id, narration, ... }."
            });
        }
    };

    let ref_style_val: Option<Value> = [
        ws_root.join("ref").join("extracted").join("style.json"),
        ws_root.join("ref").join("style.json"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .and_then(|p| std::fs::read_to_string(p).ok())
    .and_then(|s| serde_json::from_str::<Value>(&s).ok());

    let explicit_mode = arguments
        .get("mode")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .map(|s| s.to_ascii_lowercase());
    let music_only_flag = arguments
        .get("musicOnly")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let all_empty_narration = raw_scenes.iter().all(|item| {
        item.get("narration")
            .or_else(|| item.get("text"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().is_empty())
            .unwrap_or(true)
    });
    let showreel_mode = explicit_mode.as_deref() == Some("showreel")
        || music_only_flag
        || (explicit_mode.is_none() && all_empty_narration);

    let bpm_arg = arguments
        .get("bpm")
        .and_then(|v| v.as_f64())
        .filter(|b| b.is_finite() && *b >= 60.0 && *b <= 200.0);
    let music_mood = arguments
        .get("musicMood")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let music_volume = arguments
        .get("musicVolume")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.02, 1.0))
        .unwrap_or(0.18);
    let duck_bgm = arguments
        .get("duck")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let loudnorm_enabled = arguments
        .get("loudnorm")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let bpm = bpm_arg
        .or_else(|| {
            ref_style_val
                .as_ref()
                .and_then(|v| v.get("bpm"))
                .and_then(|v| v.as_f64())
                .filter(|b| b.is_finite() && *b >= 60.0 && *b <= 200.0)
        })
        .unwrap_or(if music_mood.is_some() { 0.0 } else { 120.0 });

    let mut seen_ids = HashSet::new();
    for (idx, item) in raw_scenes.iter().enumerate() {
        let raw_id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let clean_id = sanitize_id(raw_id);
        if clean_id.is_empty() {
            return json!({
                "ok": false,
                "error": format!("Scene at index {} has an empty or invalid 'id'.", idx)
            });
        }
        if !seen_ids.insert(clean_id.clone()) {
            return json!({
                "ok": false,
                "code": "DUPLICATE_SCENE_ID",
                "error": format!("Duplicate scene id '{}' in film_audio scenes array.", clean_id)
            });
        }
        let narration = item
            .get("narration")
            .or_else(|| item.get("text"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let has_vo_path = item
            .get("voPath")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        if !showreel_mode && !has_vo_path && narration.is_empty() {
            return json!({
                "ok": false,
                "error": format!("Scene '{}' requires non-empty 'narration' text (or set mode='showreel' or 'voPath').", clean_id)
            });
        }
    }

    let buffer_sec = arguments
        .get("buffer")
        .and_then(|v| v.as_f64())
        .filter(|b| b.is_finite() && *b >= 0.0)
        .unwrap_or(DEFAULT_AUDIO_BUFFER_SEC);
    let min_scene_sec = arguments
        .get("minScene")
        .and_then(|v| v.as_f64())
        .filter(|m| m.is_finite() && *m >= 0.0)
        .unwrap_or(DEFAULT_MIN_SCENE_SEC);
    let warn_tol = arguments
        .get("durationTolerance")
        .and_then(|v| v.as_f64())
        .filter(|t| t.is_finite() && *t >= 0.0)
        .unwrap_or(DEFAULT_DURATION_WARN_TOL_SEC);
    let fps = arguments
        .get("fps")
        .and_then(|v| v.as_u64())
        .map(|f| (f as u32).max(1))
        .unwrap_or(30);

    let default_voice = arguments
        .get("voice")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let default_style = arguments
        .get("style")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let explicit_default_lang = arguments
        .get("lang")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let default_engine = arguments
        .get("engine")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let custom_lex_arg = arguments.get("lexicon").and_then(|v| v.as_str());
    let reset_lock = arguments
        .get("resetVoiceLock")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let film_dir = match resolve_target_film_dir(ws_root, "Motion Film") {
        Ok(d) => d,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let audio_dir = film_dir.join("audio");
    if let Err(e) = std::fs::create_dir_all(&audio_dir) {
        return json!({
            "ok": false,
            "error": format!("Failed creating audio dir '{}': {}", audio_dir.display(), e)
        });
    }

    let lexicon_path = resolve_isolated_lexicon(ws_root, &film_dir, custom_lex_arg, workspace_dir);
    let script_path = project_root()
        .join("core")
        .join("audio")
        .join("voicebox_engine.py");
    let mut generated_summaries = Vec::new();
    let mut updated_map: HashMap<String, SceneAudioEntry> = HashMap::new();
    let mut ordered_ids = Vec::with_capacity(raw_scenes.len());
    let mut showreel_cursor_sec = 0.0f64;

    for (idx, item) in raw_scenes.iter().enumerate() {
        let clean_id = sanitize_id(item.get("id").and_then(|v| v.as_str()).unwrap_or(""));
        ordered_ids.push(clean_id.clone());
        let narration = item
            .get("narration")
            .or_else(|| item.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let spoken_text = item
            .get("spokenText")
            .or_else(|| item.get("spoken_text"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let voice = item
            .get("voice")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_voice);
        let style = item
            .get("style")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_style);
        let engine = item
            .get("engine")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_engine);
        let lang = item
            .get("lang")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(explicit_default_lang)
            .unwrap_or_else(|| infer_default_lang(voice, engine));
        let ref_scene_dur = ref_style_val
            .as_ref()
            .and_then(|v| v.get("scenes"))
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.get(idx))
            .and_then(|s| s.get("duration"))
            .and_then(|d| d.as_f64())
            .filter(|d| d.is_finite() && *d > 0.0);
        let scene_min_sec = item
            .get("duration")
            .or_else(|| item.get("minScene"))
            .and_then(|v| v.as_f64())
            .filter(|m| m.is_finite() && *m > 0.0)
            .or(ref_scene_dur)
            .unwrap_or(min_scene_sec);
        let title_opt = item
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let accent = item
            .get("accent")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("#f59e0b");

        let vo_path_opt = item
            .get("voPath")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let (audio_rel, words_rel_opt, levels_rel_opt, final_wav_dur, computed_duration) =
            if showreel_mode && vo_path_opt.is_none() {
                let target_dur = round3(scene_min_sec.max(1.0));
                let bgm_rel = format!("audio/bgm_{}.wav", clean_id);
                let bgm_wav_path = film_dir.join(&bgm_rel);
                let safe_wav_dur = (target_dur - 0.04).max(0.35);
                if let Err(e) = synthesize_showreel_bgm(
                    &bgm_wav_path,
                    safe_wav_dur,
                    bpm,
                    idx,
                    showreel_cursor_sec,
                    music_mood.as_deref(),
                )
                .await
                {
                    return json!({ "ok": false, "sceneId": clean_id, "error": e });
                }
                showreel_cursor_sec += target_dur;
                (bgm_rel, None, None, safe_wav_dur, target_dur)
            } else if let Some(vo_rel) = vo_path_opt {
                let film_dir_str = film_dir.to_string_lossy().to_string();
                let vo_src = match resolve_isolated_path(&film_dir_str, vo_rel) {
                    Ok(p) if p.is_file() => p,
                    Ok(_) => match resolve_isolated_path(workspace_dir, vo_rel) {
                        Ok(p) => p,
                        Err(e) => {
                            return json!({ "ok": false, "code": "INVALID_VO_PATH", "sceneId": clean_id, "error": e });
                        }
                    },
                    Err(e) => {
                        return json!({ "ok": false, "code": "INVALID_VO_PATH", "sceneId": clean_id, "error": e });
                    }
                };
                if !vo_src.is_file() {
                    return json!({
                        "ok": false,
                        "code": "MISSING_VO_FILE",
                        "sceneId": clean_id,
                        "error": format!("User-supplied voPath '{}' does not exist.", vo_rel)
                    });
                }
                let a_rel = format!("audio/{}.wav", clean_id);
                let w_rel = format!("audio/{}.words.json", clean_id);
                let l_rel = format!("audio/{}.levels.json", clean_id);
                let wav_path = film_dir.join(&a_rel);
                let words_path = film_dir.join(&w_rel);
                let levels_path = film_dir.join(&l_rel);
                if vo_src != wav_path {
                    if let Err(e) = std::fs::copy(&vo_src, &wav_path) {
                        return json!({
                            "ok": false,
                            "sceneId": clean_id,
                            "error": format!("Failed copying voPath '{}': {}", vo_rel, e)
                        });
                    }
                }
                let wav_dur = match read_wav_duration_secs(&wav_path) {
                    Ok(d) => d,
                    Err(e) => return json!({ "ok": false, "sceneId": clean_id, "error": e }),
                };
                if let Err(e) = analyze_wav_rms_and_words(
                    &wav_path,
                    &levels_path,
                    Some((&words_path, narration)),
                    fps,
                )
                .await
                {
                    return json!({ "ok": false, "sceneId": clean_id, "error": e });
                }
                let c_dur = round3(scene_min_sec.max(wav_dur + buffer_sec));
                (a_rel, Some(w_rel), Some(l_rel), wav_dur, c_dur)
            } else {
                let a_rel = format!("audio/{}.wav", clean_id);
                let w_rel = format!("audio/{}.words.json", clean_id);
                let l_rel = format!("audio/{}.levels.json", clean_id);
                let wav_path = film_dir.join(&a_rel);
                let words_path = film_dir.join(&w_rel);
                let levels_path = film_dir.join(&l_rel);

                let mut cmd = Command::new("python");
                crate::paths::configure_hidden_tokio_command(&mut cmd);
                cmd.arg(&script_path)
                    .arg("--text")
                    .arg(narration)
                    .arg("--out")
                    .arg(&wav_path)
                    .arg("--lang")
                    .arg(lang)
                    .arg("--workspace")
                    .arg(&film_dir);
                if let Some(sp) = spoken_text {
                    cmd.arg("--spoken-text").arg(sp);
                }
                if let Some(ref lp) = lexicon_path {
                    cmd.arg("--lexicon").arg(lp);
                }
                if let Some(v) = voice {
                    cmd.arg("--voice").arg(v);
                }
                if let Some(st) = style {
                    cmd.arg("--style").arg(st);
                }
                if let Some(eng) = engine {
                    cmd.arg("--engine").arg(eng);
                }
                if reset_lock && idx == 0 {
                    cmd.arg("--reset-voice-lock");
                }

                let output = match cmd.output().await {
                    Ok(o) => o,
                    Err(e) => {
                        return json!({
                            "ok": false,
                            "sceneId": clean_id,
                            "error": format!("Failed running Voicebox for scene '{}': {}", clean_id, e)
                        });
                    }
                };
                if !output.status.success() {
                    return json!({
                        "ok": false,
                        "sceneId": clean_id,
                        "error": format!(
                            "Voicebox synthesis failed for '{}': {}",
                            clean_id,
                            String::from_utf8_lossy(&output.stderr).trim()
                        )
                    });
                }

                let wav_dur = match read_wav_duration_secs(&wav_path) {
                    Ok(d) => d,
                    Err(e) => {
                        return json!({ "ok": false, "sceneId": clean_id, "error": e });
                    }
                };
                let words_dur = read_words_duration_secs(&words_path);
                let f_dur = words_dur.map(|wd| wd.max(wav_dur)).unwrap_or(wav_dur);
                let c_dur = round3(scene_min_sec.max(f_dur + buffer_sec));
                // Best-effort RMS mouth openness levels for voicebox TTS audio.
                let levels_opt = if analyze_wav_rms_and_words(&wav_path, &levels_path, None, fps)
                    .await
                    .is_ok()
                {
                    Some(l_rel)
                } else {
                    None
                };
                (a_rel, Some(w_rel), levels_opt, f_dur, c_dur)
            };

        let scene_mood = item
            .get("musicMood")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .or_else(|| music_mood.clone());
        let bgm_rel_opt = if !showreel_mode || vo_path_opt.is_some() {
            if let Some(ref mood) = scene_mood {
                let scene_bpm = if arguments.get("bpm").is_some() {
                    bpm
                } else {
                    0.0
                };
                let bgm_rel = format!("audio/bgm_{}.wav", clean_id);
                let bgm_wav_path = film_dir.join(&bgm_rel);
                if let Err(e) = synthesize_showreel_bgm(
                    &bgm_wav_path,
                    computed_duration,
                    scene_bpm,
                    idx,
                    showreel_cursor_sec,
                    Some(mood.as_str()),
                )
                .await
                {
                    return json!({ "ok": false, "sceneId": clean_id, "error": e });
                }
                showreel_cursor_sec += computed_duration;
                Some(bgm_rel)
            } else {
                None
            }
        } else {
            None
        };

        let global_disable_sfx = arguments
            .get("disableSfx")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let scene_disable_sfx = item
            .get("disableSfx")
            .and_then(|v| v.as_bool())
            .unwrap_or(global_disable_sfx);
        let explicit_cues = item
            .get("sfxCues")
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
            .cloned();
        let resolved_cues = if scene_disable_sfx {
            None
        } else {
            Some(explicit_cues.unwrap_or_else(|| {
                default_sfx_cues_for_scene(idx, raw_scenes.len(), computed_duration, final_wav_dur)
            }))
        };
        let sfx_rel = if let Some(ref cues) = resolved_cues {
            let rel = format!("audio/sfx_{}.wav", clean_id);
            let sfx_wav = film_dir.join(&rel);
            let sfx_json = film_dir.join(format!("audio/sfx_{}.json", clean_id));
            let sfx_dur = if showreel_mode {
                (computed_duration - 0.04).max(0.35)
            } else {
                computed_duration
            };
            if let Err(e) = synthesize_scene_sfx(&sfx_wav, &sfx_json, cues, sfx_dur, fps).await {
                return json!({ "ok": false, "sceneId": clean_id, "error": e });
            }
            Some(rel)
        } else {
            None
        };

        updated_map.insert(
            clean_id.clone(),
            SceneAudioEntry {
                id: clean_id.clone(),
                title: title_opt.unwrap_or(&clean_id).to_string(),
                start: 0.0,
                duration: computed_duration,
                audio: Some(audio_rel.clone()),
                bgm: bgm_rel_opt.clone(),
                sfx: sfx_rel.clone(),
                words: words_rel_opt.clone(),
                accent: accent.to_string(),
                transition_from_prev: None,
                transition_bridge: None,
                camera_track: None,
                extra: serde_json::Map::new(),
            },
        );

        generated_summaries.push(json!({
            "id": clean_id,
            "mode": if showreel_mode && vo_path_opt.is_none() { "showreel" } else if vo_path_opt.is_some() { "user_vo" } else { "narrated" },
            "duration": computed_duration,
            "wavDuration": round3(final_wav_dur),
            "bufferApplied": round3(computed_duration - final_wav_dur),
            "audio": audio_rel,
            "bgm": bgm_rel_opt,
            "words": words_rel_opt,
            "levels": levels_rel_opt,
            "sfx": sfx_rel
        }));
    }

    // Update or create native scene.json (falling back to reading legacy film.json on migration)
    // while preserving existing 3D scene properties and scenes when updating a subset.
    let scene_json_path = film_dir.join("scene.json");
    let legacy_film_json_path = film_dir.join("film.json");
    let default_w = ref_style_val
        .as_ref()
        .and_then(|v| v.get("width"))
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .filter(|&n| n >= 16)
        .unwrap_or(1080);
    let default_h = ref_style_val
        .as_ref()
        .and_then(|v| v.get("height"))
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .filter(|&n| n >= 16)
        .unwrap_or(1920);
    let default_fps = ref_style_val
        .as_ref()
        .and_then(|v| v.get("fps"))
        .and_then(Value::as_u64)
        .map(|n| (n as u32).max(1))
        .unwrap_or(fps);
    let default_bg = ref_style_val
        .as_ref()
        .and_then(|v| v.pointer("/palette/primary"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("#0f1115")
        .to_string();

    let any_scene_bgm = generated_summaries
        .iter()
        .any(|s| s.get("bgm").and_then(Value::as_str).is_some());
    let computed_audio_mix = if music_mood.is_some()
        || any_scene_bgm
        || arguments.get("duck").is_some()
        || arguments.get("loudnorm").is_some()
        || arguments.get("musicVolume").is_some()
    {
        Some(json!({
            "musicMood": music_mood,
            "musicVolume": round3(music_volume),
            "duck": duck_bgm,
            "loudnorm": loudnorm_enabled
        }))
    } else {
        None
    };

    let existing_manifest_path = if scene_json_path.is_file() {
        Some(&scene_json_path)
    } else if legacy_film_json_path.is_file() {
        Some(&legacy_film_json_path)
    } else {
        None
    };

    let mut manifest = if let Some(src_path) = existing_manifest_path {
        let raw = std::fs::read_to_string(src_path).unwrap_or_default();
        serde_json::from_str::<SceneAudioManifest>(&raw).unwrap_or_else(|_| SceneAudioManifest {
            schema_version: 2,
            title: "Motion Film".to_string(),
            width: default_w,
            height: default_h,
            fps: default_fps,
            background: default_bg.clone(),
            audio_mix: None,
            scenes: Vec::new(),
            extra: serde_json::Map::new(),
        })
    } else {
        SceneAudioManifest {
            schema_version: 2,
            title: "Motion Film".to_string(),
            width: default_w,
            height: default_h,
            fps: default_fps,
            background: default_bg,
            audio_mix: None,
            scenes: Vec::new(),
            extra: serde_json::Map::new(),
        }
    };
    manifest.schema_version = manifest.schema_version.max(2);
    manifest.strip_legacy_html_fields();
    if computed_audio_mix.is_some() {
        manifest.audio_mix = computed_audio_mix;
    }

    if manifest.scenes.is_empty() {
        for id in &ordered_ids {
            if let Some(sc) = updated_map.remove(id) {
                manifest.scenes.push(sc);
            }
        }
    } else {
        for existing in &mut manifest.scenes {
            if let Some(upd) = updated_map.remove(&existing.id) {
                existing.duration = upd.duration;
                existing.audio = upd.audio;
                existing.words = upd.words;
                if upd.bgm.is_some() {
                    existing.bgm = upd.bgm;
                }
                if upd.sfx.is_some() {
                    existing.sfx = upd.sfx;
                }
            }
        }
        for id in &ordered_ids {
            if let Some(rem) = updated_map.remove(id) {
                manifest.scenes.push(rem);
            }
        }
    }

    let mut acc_start = 0.0f64;
    for sc in &mut manifest.scenes {
        sc.start = round3(acc_start);
        acc_start += sc.duration;
    }

    let warnings = match validate_scenes_audio_durations(&film_dir, &manifest.scenes, warn_tol) {
        Ok(w) => w,
        Err(err_val) => return err_val,
    };

    let manifest_str = match serde_json::to_string_pretty(&manifest) {
        Ok(s) => s,
        Err(e) => {
            return json!({ "ok": false, "error": format!("Serialize scene.json failed: {}", e) })
        }
    };
    if let Err(e) = std::fs::write(&scene_json_path, manifest_str) {
        return json!({
            "ok": false,
            "error": format!("Failed writing {}: {}", scene_json_path.display(), e)
        });
    }

    let film_root_rel = film_dir
        .strip_prefix(ws_root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    emit_event(
        workspace_dir,
        "file.edited",
        json!({
            "file": if film_root_rel.is_empty() { "scene.json".to_string() } else { format!("{}/scene.json", film_root_rel) },
            "sessionID": session_id
        }),
    );

    let prefix_rel = |rel: &str| -> String {
        let clean = rel.trim().trim_start_matches('/');
        if film_root_rel.is_empty() {
            clean.to_string()
        } else {
            format!("{}/{}", film_root_rel, clean)
        }
    };
    let mut audio_tracks: Vec<Value> = Vec::new();
    for sc in &manifest.scenes {
        if let Some(ref vo) = sc.audio {
            audio_tracks.push(json!({
                "path": prefix_rel(vo),
                "startSec": sc.start,
                "volume": 1.0,
                "kind": "vo",
                "sceneId": sc.id
            }));
        }
        if let Some(ref sfx_rel) = sc.sfx {
            audio_tracks.push(json!({
                "path": prefix_rel(sfx_rel),
                "startSec": sc.start,
                "volume": 0.85,
                "kind": "sfx",
                "sceneId": sc.id
            }));
        }
        if let Some(ref bgm_rel) = sc.bgm {
            audio_tracks.push(json!({
                "path": prefix_rel(bgm_rel),
                "startSec": sc.start,
                "volume": round3(music_volume),
                "kind": "bgm",
                "sceneId": sc.id
            }));
        }
    }

    json!({
        "ok": true,
        "filmRoot": film_root_rel,
        "scenes": generated_summaries,
        "audioTracks": audio_tracks,
        "totalDuration": round3(acc_start),
        "warnings": warnings,
        "output": format!(
            "Synthesized audio for {} scene(s) and updated scene.json (totalDuration={:.3}s, {} audio track(s)). Pass `audioTracks` directly into native 3D `render_video`.",
            generated_summaries.len(),
            acc_start,
            audio_tracks.len()
        )
    })
}
