//! Voicebox TTS Tool for Aetheria Engine.
//! Invokes the embedded Voicebox TTS engine (Kokoro-82M + Indonesian Neural + Spotify Pedalboard DSP)
//! to produce broadcast-quality voiceovers and word-level alignment for HTML Motion videos.

use serde_json::{json, Value};
use std::path::Path;
use tokio::process::Command;

/// Ensure a generated audio file (and its companion `.words.json`) stays accessible inside
/// `<active_workspace>/audio/` without ever leaking into engine source directories.
fn sync_audio_inside_workspace(ws: &Path, target_out: &Path) {
    if !target_out.is_file() {
        return;
    }
    let Some(file_name) = target_out.file_name() else {
        return;
    };

    let ws_audio = ws.join("audio");
    let _ = std::fs::create_dir_all(&ws_audio);
    let ws_dest = ws_audio.join(file_name);
    if ws_dest != target_out {
        let _ = std::fs::copy(target_out, &ws_dest);
    }

    let words_src = target_out.with_extension("words.json");
    if words_src.is_file() {
        if let Some(words_name) = words_src.file_name() {
            let ws_words = ws_audio.join(words_name);
            if ws_words != words_src {
                let _ = std::fs::copy(&words_src, &ws_words);
            }
        }
    }
}

pub fn voicebox_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "voicebox_speak",
            "description": "Generates natural, human-sounding voiceover audio + word alignment mastered with Spotify Pedalboard DSP (highpass, compressor, BS.1770 -16 LUFS / -1.0 dBTP limiter). For Indonesian, use voice: 'aetheria' (permanent Aetheria viral storytelling creator with youth energetic intonation), 'id-ID-GadisNeural' (warm, clear, professional female dubbing) or 'id-ID-ArdiNeural' (authoritative male narrator). For English, use voice: 'aetheria_en' (Aetheria English storytelling creator), 'af_heart' (female), or 'am_adam' (male). The engine automatically engages Project Voice Lock (.voice_lock.json) so the narrator identity remains 100% consistent across every scene. Pass the resulting WAV path into `render_video` `audio_tracks` for native 3D MP4 animation export.",
            "parameters": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "The exact script or narration text to synthesize. Write it the way people actually talk (casual particles, commas for breathing). Supports inline expression tags `[excited]`, `[sad]`, `[angry]`, `[sarcastic]`, `[nervous]`, `[confident]`, `[whispers]`, `[shouting]`, `[laughs]`, `[chuckles]`, `[sighs]`, `[gasps]`, `[clears throat]`, and `[pause]` (automatically stripped from subtitles)."
                    },
                    "spokenText": {
                        "type": "string",
                        "description": "Optional phonetic spoken script override for the TTS vocal tract (e.g. 'sembilan belas tiga puluh sembilan', 'Yu-bot'). When provided, the TTS speaks this phonetic text while visual subtitle text remains the original clean 'text'."
                    },
                    "lexicon": {
                        "type": "string",
                        "description": "Optional path to a custom pronunciation lexicon JSON file for domain-specific name/word pronunciations."
                    },
                    "outputPath": {
                        "type": "string",
                        "description": "Relative output path inside active project folder for the mastered WAV file. Defaults to 'audio/voiceover.wav'."
                    },
                    "lang": {
                        "type": "string",
                        "enum": ["id", "en"],
                        "description": "Language of the narration."
                    },
                    "voice": {
                        "type": "string",
                        "description": "Narrator voice. For Indonesian viral storytelling creator use 'aetheria' (or 'aetheria:energetic', 'aetheria:mystery', 'aetheria:casual', 'aetheria:serious'); for female dubbing use 'id-ID-GadisNeural'; for authoritative male use 'id-ID-ArdiNeural'. For English storytelling creator use 'aetheria_en' (or 'aetheria_en:energetic', 'aetheria_en:casual', 'aetheria_en:mystery', 'aetheria_en:serious'); for English female use 'af_heart'; male use 'am_adam'. Automatically locked across all scenes."
                    },
                    "style": {
                        "type": "string",
                        "enum": ["default1", "default2", "default"],
                        "description": "Voice variant for preset voices: 'default1' (expressive default) or 'default2' (clean -1.5 dBFS headroom). Use inline `[excited]`/`[whispers]`/`[angry]`/`[sad]`/`[pause]` tags in `text` for emotions."
                    },
                    "voiceDesign": {
                        "type": "string",
                        "description": "Natural voice description, e.g. 'Cewek muda Indonesia, suara hangat, santai seperti ngobrol, antusias seperti kreator teknologi'. Informs voice selection and project voice lock."
                    },
                    "engine": {
                        "type": "string",
                        "enum": ["auto", "voxcpm", "edge", "kokoro"],
                        "description": "TTS engine. Defaults to 'auto' (uses VoxCPM2 zero-shot voice cloning for presets like 'aetheria' / 'aetheria_en' or refAudio, and neural TTS otherwise). Leave as 'auto' when using 'aetheria' or 'aetheria_en'."
                    },
                    "resetVoiceLock": {
                        "type": "boolean",
                        "description": "Set true when starting a new project with a fresh narrator persona."
                    },
                    "cloneVoice": {
                        "type": "boolean",
                        "description": "Clone the voice in `refAudio` with VoxCPM2. ONLY set true when the user uploaded their OWN voice recording or explicitly confirmed they have permission for that voice. Never clone voices extracted from third-party videos/links."
                    },
                    "refAudio": {
                        "type": "string",
                        "description": "Optional reference audio inside active project folder (e.g. 'ref/ref_voice.wav'). Analyzed for register/pitch; only cloned when cloneVoice=true."
                    },
                    "rate": {
                        "type": "string",
                        "description": "Speaking rate adjustment (e.g. '+10%')."
                    },
                    "pitch": {
                        "type": "string",
                        "description": "Pitch adjustment (e.g. '+5Hz')."
                    }
                },
                "required": ["text"]
            }
        }
    })
}

pub async fn execute_voicebox(workspace_dir: &str, arguments: &Value) -> Value {
    let text = match arguments.get("text").and_then(|v| v.as_str()) {
        Some(t) if !t.trim().is_empty() => t.trim(),
        _ => return json!({ "error": "voicebox_speak requires a non-empty 'text' parameter." }),
    };

    let out_rel = arguments
        .get("outputPath")
        .or_else(|| arguments.get("output_path"))
        .and_then(|v| v.as_str())
        .unwrap_or("audio/voiceover.wav");

    let lang = arguments
        .get("lang")
        .or_else(|| arguments.get("language"))
        .and_then(|v| v.as_str())
        .unwrap_or("id");

    let target_out = match crate::tool::path_guard::resolve_isolated_path(workspace_dir, out_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "error": e }),
    };
    let ws = target_out
        .parent()
        .and_then(|p| p.parent())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            if workspace_dir.trim().is_empty() {
                crate::paths::aetheria_dot_dir().join("scratch")
            } else {
                std::path::PathBuf::from(workspace_dir)
            }
        });
    let root = crate::paths::project_root();

    let spoken = arguments
        .get("spokenText")
        .or_else(|| arguments.get("spoken_text"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let lexicon_arg = arguments
        .get("lexicon")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let voice_arg = arguments
        .get("voice")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let style_arg = arguments
        .get("style")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ref_audio_opt = arguments
        .get("refAudio")
        .or_else(|| arguments.get("ref_audio"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let clone_voice = arguments
        .get("cloneVoice")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let voice_design = arguments
        .get("voiceDesign")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let engine_arg = arguments
        .get("engine")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let rate_arg = arguments
        .get("rate")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let pitch_arg = arguments
        .get("pitch")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let resolved_lexicon = if let Some(lex_raw) = lexicon_arg {
        match crate::tool::path_guard::resolve_isolated_path(workspace_dir, lex_raw) {
            Ok(p) => Some(p),
            Err(e) => {
                return json!({ "success": false, "error": format!("Invalid lexicon path: {}", e) })
            }
        }
    } else {
        None
    };

    let resolved_ref_audio = if let Some(ref_raw) = ref_audio_opt {
        match crate::tool::path_guard::resolve_isolated_path(workspace_dir, ref_raw) {
            Ok(p) => Some(p),
            Err(e) => {
                return json!({ "success": false, "error": format!("Invalid refAudio path: {}", e) })
            }
        }
    } else {
        None
    };

    let cache_sig = build_voicebox_cache_signature(
        text,
        spoken,
        lang,
        voice_arg,
        style_arg,
        engine_arg,
        rate_arg,
        pitch_arg,
        lexicon_arg,
        ref_audio_opt,
        clone_voice,
        voice_design,
    );

    // Fast Cache Hit: Only reuse existing WAV if BOTH text and synthesis parameters match!
    let force_regen = arguments
        .get("force")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || arguments
            .get("resetVoiceLock")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let cache_meta_path = target_out.with_extension("cache.json");
    if !force_regen && is_voicebox_cache_hit(&target_out, &cache_meta_path, text, &cache_sig) {
        sync_audio_inside_workspace(&ws, &target_out);
        return json!({
            "success": true,
            "cached": true,
            "message": format!("Reused existing mastered voiceover at '{}'", target_out.display()),
            "outputPath": target_out.to_string_lossy().to_string()
        });
    }

    let script_path = root
        .join("core")
        .join("audio")
        .join("voicebox_engine.py");

    let mut cmd = Command::new("python");
    crate::paths::configure_hidden_tokio_command(&mut cmd);
    cmd.arg(&script_path)
        .arg("--text")
        .arg(text)
        .arg("--out")
        .arg(&target_out)
        .arg("--lang")
        .arg(lang)
        .arg("--workspace")
        .arg(&ws);

    if let Some(sp) = spoken {
        cmd.arg("--spoken-text").arg(sp);
    }
    if let Some(ref lex_path) = resolved_lexicon {
        cmd.arg("--lexicon").arg(lex_path);
    }

    if let Some(v) = voice_arg {
        cmd.arg("--voice").arg(v);
    }
    if let Some(st) = style_arg {
        cmd.arg("--style").arg(st);
    }

    if let Some(ref ref_path) = resolved_ref_audio {
        if ref_path.is_file() {
            if clone_voice {
                cmd.arg("--clone-ref").arg(ref_path);
            }
            cmd.arg("--ref-audio").arg(ref_path);
        }
    }

    if let Some(d) = voice_design {
        cmd.arg("--voice-design").arg(d);
    }
    if let Some(e) = engine_arg {
        cmd.arg("--engine").arg(e);
    }

    if let Some(r) = rate_arg {
        cmd.arg("--rate").arg(r);
    }
    if let Some(p) = pitch_arg {
        cmd.arg("--pitch").arg(p);
    }

    if arguments
        .get("resetVoiceLock")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        cmd.arg("--reset-voice-lock");
    }

    match cmd.output().await {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();

            if !output.status.success() {
                return json!({
                    "error": format!("Voicebox execution failed: {}\nStderr: {}", stdout, stderr)
                });
            }

            if let Ok(sig_str) = serde_json::to_string(&cache_sig) {
                let _ = std::fs::write(&cache_meta_path, sig_str);
            }
            sync_audio_inside_workspace(&ws, &target_out);

            // Parse json output from python if possible
            if let Some(idx) = stdout.rfind('{') {
                if let Ok(parsed) = serde_json::from_str::<Value>(&stdout[idx..]) {
                    return parsed;
                }
            }

            json!({
                "success": true,
                "message": format!("Voiceover generated successfully at '{}'", target_out.display()),
                "outputPath": target_out.to_string_lossy().to_string()
            })
        }
        Err(err) => json!({
            "error": format!("Failed to run Voicebox Python engine: {}", err)
        }),
    }
}

fn normalize_ws_str(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[allow(clippy::too_many_arguments)]
fn build_voicebox_cache_signature(
    text: &str,
    spoken: Option<&str>,
    lang: &str,
    voice: Option<&str>,
    style: Option<&str>,
    engine: Option<&str>,
    rate: Option<&str>,
    pitch: Option<&str>,
    lexicon: Option<&str>,
    ref_audio: Option<&str>,
    clone_voice: bool,
    voice_design: Option<&str>,
) -> Value {
    json!({
        "text": normalize_ws_str(text),
        "spokenText": spoken.unwrap_or(""),
        "lang": lang,
        "voice": voice.unwrap_or(""),
        "style": style.unwrap_or(""),
        "engine": engine.unwrap_or(""),
        "rate": rate.unwrap_or(""),
        "pitch": pitch.unwrap_or(""),
        "lexicon": lexicon.unwrap_or(""),
        "refAudio": ref_audio.unwrap_or(""),
        "cloneVoice": clone_voice,
        "voiceDesign": voice_design.unwrap_or("")
    })
}

fn is_voicebox_cache_hit(
    target_out: &Path,
    cache_meta_path: &Path,
    text: &str,
    cache_sig: &Value,
) -> bool {
    let words_path = target_out.with_extension("words.json");
    let Ok(meta) = std::fs::metadata(target_out) else {
        return false;
    };
    if meta.len() <= 1024 {
        return false;
    }
    let Ok(words_content) = std::fs::read_to_string(&words_path) else {
        return false;
    };
    let Ok(words_json) = serde_json::from_str::<Value>(&words_content) else {
        return false;
    };
    let Some(cached_text) = words_json.get("text").and_then(|v| v.as_str()) else {
        return false;
    };
    if normalize_ws_str(cached_text) != normalize_ws_str(text) {
        return false;
    }
    let Ok(raw_cache) = std::fs::read_to_string(cache_meta_path) else {
        return false;
    };
    let Ok(stored_sig) = serde_json::from_str::<Value>(&raw_cache) else {
        return false;
    };
    &stored_sig == cache_sig
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voicebox_cache_invalidates_when_voice_or_style_changes() {
        let dir = std::env::temp_dir().join(format!("aetheria_vb_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let wav = dir.join("vo.wav");
        let words = dir.join("vo.words.json");
        let cache = dir.join("vo.cache.json");
        std::fs::write(&wav, vec![0u8; 2048]).unwrap();
        std::fs::write(&words, r#"{"text":"Halo dunia"}"#).unwrap();

        let sig1 = build_voicebox_cache_signature(
            "Halo dunia",
            None,
            "id",
            Some("id-ID-ArdiNeural"),
            Some("default"),
            None,
            None,
            None,
            None,
            None,
            false,
            None,
        );
        std::fs::write(&cache, serde_json::to_string(&sig1).unwrap()).unwrap();
        assert!(is_voicebox_cache_hit(&wav, &cache, "Halo dunia", &sig1));

        let sig2 = build_voicebox_cache_signature(
            "Halo dunia",
            None,
            "id",
            Some("id-ID-GadisNeural"),
            Some("default"),
            None,
            None,
            None,
            None,
            None,
            false,
            None,
        );
        assert!(!is_voicebox_cache_hit(&wav, &cache, "Halo dunia", &sig2));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn voicebox_rejects_outside_workspace_lexicon_and_ref_audio() {
        let dir = std::env::temp_dir().join(format!("aetheria_vb_guard_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ws = dir.to_string_lossy().to_string();

        let lex_res = execute_voicebox(
            &ws,
            &json!({ "text": "Halo", "lexicon": "../../etc/passwd" }),
        )
        .await;
        assert_eq!(lex_res["success"], false);
        assert!(lex_res["error"].as_str().unwrap_or("").contains("lexicon"));

        let ref_res = execute_voicebox(
            &ws,
            &json!({ "text": "Halo", "refAudio": "../../secret.wav" }),
        )
        .await;
        assert_eq!(ref_res["success"], false);
        assert!(ref_res["error"].as_str().unwrap_or("").contains("refAudio"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
