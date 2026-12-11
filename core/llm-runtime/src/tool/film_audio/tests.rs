use super::*;
use crate::film::project_registry::resolve_active_project_or_film_root;
use serde_json::{json, Value};
use std::path::Path;

fn write_test_pcm_wav(path: &Path, duration_sec: f64, sr: u32) {
    let num_samples = (duration_sec * sr as f64).round() as usize;
    let data_bytes = (num_samples * 2) as u32;
    let byte_rate = sr * 2;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sr.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(44 + data_bytes as usize, 0u8);
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(path, buf).unwrap();
}

#[test]
fn validator_errors_when_scene_shorter_than_wav_and_warns_when_excessive() {
    let dir = std::env::temp_dir().join(format!("aetheria_audio_val_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_test_pcm_wav(&dir.join("audio").join("s1.wav"), 3.5, 24000);

    let too_short = vec![SceneAudioEntry {
        id: "s1".to_string(),
        title: "S1".to_string(),
        start: 0.0,
        duration: 1.5,
        audio: Some("audio/s1.wav".to_string()),
        bgm: None,
        sfx: None,
        words: None,
        accent: "#f59e0b".to_string(),
        transition_from_prev: None,
        transition_bridge: None,
        camera_track: None,
        extra: serde_json::Map::new(),
    }];
    let err = validate_scenes_audio_durations(&dir, &too_short, 2.0).unwrap_err();
    assert_eq!(err["code"], "AUDIO_LONGER_THAN_SCENE");
    assert_eq!(err["shortfallSec"], 2.0);
    assert!(err["error"].as_str().unwrap().contains("2.000s"));

    let too_long = vec![SceneAudioEntry {
        id: "s1".to_string(),
        title: "S1".to_string(),
        start: 0.0,
        duration: 8.0,
        audio: Some("audio/s1.wav".to_string()),
        bgm: None,
        sfx: None,
        words: None,
        accent: "#f59e0b".to_string(),
        transition_from_prev: None,
        transition_bridge: None,
        camera_track: None,
        extra: serde_json::Map::new(),
    }];
    let warnings = validate_scenes_audio_durations(&dir, &too_long, 2.0).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["code"], "AUDIO_SCENE_TOO_LONG");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn default_sfx_cues_synthesize_valid_scene_wav_and_json() {
    let dir = std::env::temp_dir().join(format!("aetheria_auto_sfx_{}", crate::paths::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let cues = default_sfx_cues_for_scene(0, 3, 4.5, 3.9);
    assert!(cues.len() >= 2);
    let sfx_wav = dir.join("sfx_scene1.wav");
    let sfx_json = dir.join("sfx_scene1.json");
    synthesize_scene_sfx(&sfx_wav, &sfx_json, &cues, 4.5, 30)
        .await
        .expect("SFX synthesis should succeed");
    assert!(sfx_wav.is_file());
    assert!(sfx_json.is_file());
    let dur = read_wav_duration_secs(&sfx_wav).expect("valid SFX WAV header");
    assert!((dur - 4.5).abs() < 0.05);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn infers_english_default_lang_for_kokoro_and_en_neural_voices() {
    assert_eq!(infer_default_lang(Some("af_heart"), None), "en");
    assert_eq!(infer_default_lang(Some("am_adam"), None), "en");
    assert_eq!(infer_default_lang(Some("en-US-AriaNeural"), None), "en");
    assert_eq!(infer_default_lang(None, Some("kokoro")), "en");
    assert_eq!(infer_default_lang(Some("aetheria"), None), "id");
    assert_eq!(infer_default_lang(None, None), "id");
}

#[tokio::test]
async fn film_audio_showreel_mode_generates_bpm_bgm_and_sfx_without_words() {
    let dir =
        std::env::temp_dir().join(format!("aetheria_showreel_aud_{}", crate::paths::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.to_string_lossy().to_string();

    let res = execute_film_audio(
        "ses_showreel",
        &ws,
        &json!({
            "mode": "showreel",
            "bpm": 114.5,
            "scenes": [
                { "id": "scene1_hook", "narration": "", "duration": 2.4 },
                { "id": "scene2_grid", "narration": "", "duration": 2.0 }
            ]
        }),
    )
    .await;
    assert_eq!(
        res["ok"], true,
        "unexpected showreel audio error: {:?}",
        res
    );
    let project_root = resolve_active_project_or_film_root(&dir).unwrap();
    assert!(project_root.join("audio/bgm_scene1_hook.wav").is_file());
    assert!(project_root.join("audio/sfx_scene1_hook.wav").is_file());
    assert!(!project_root.join("audio/scene1_hook.words.json").exists());

    let raw_manifest = std::fs::read_to_string(project_root.join("scene.json")).unwrap();
    let raw_val: Value = serde_json::from_str(&raw_manifest).unwrap();
    assert!(raw_val.get("manageIndexHtml").is_none());
    assert!(raw_val.get("useThree").is_none());
    assert!(raw_val.get("stageMode").is_none());
    assert!(raw_val["scenes"][0].get("script").is_none());
    assert!(!project_root.join("index.html").exists());

    let manifest: SceneAudioManifest = serde_json::from_str(&raw_manifest).unwrap();
    assert_eq!(manifest.schema_version, 2);
    assert_eq!(manifest.scenes.len(), 2);
    assert!(manifest.scenes[0].words.is_none());
    assert_eq!(
        manifest.scenes[0].audio.as_deref(),
        Some("audio/bgm_scene1_hook.wav")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn film_audio_supports_user_vo_path_with_mood_bgm_levels_and_path_guard() {
    let dir = std::env::temp_dir().join(format!("aetheria_user_vo_{}", crate::paths::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.to_string_lossy().to_string();

    // Failure path: outside-workspace traversal in voPath must be rejected cleanly.
    let bad = execute_film_audio(
        "ses_vo_bad",
        &ws,
        &json!({
            "musicMood": "cheerful",
            "scenes": [{ "id": "s1", "narration": "Hello world", "voPath": "../../outside.wav" }]
        }),
    )
    .await;
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["code"], "INVALID_VO_PATH");

    // Success path: fixture WAV in workspace produces levels.json, words.json, bgm, and audioMix.
    let film_dir = resolve_target_film_dir(&dir, "Motion Film").unwrap();
    write_test_pcm_wav(&film_dir.join("input").join("vo1.wav"), 2.2, 24000);
    let ok = execute_film_audio(
        "ses_vo_ok",
        &ws,
        &json!({
            "musicMood": "cheerful",
            "musicVolume": 0.16,
            "duck": true,
            "loudnorm": true,
            "scenes": [{ "id": "s1", "narration": "Hello bright morning", "voPath": "input/vo1.wav" }]
        }),
    )
    .await;
    assert_eq!(ok["ok"], true, "unexpected user VO error: {:?}", ok);
    assert!(film_dir.join("audio/s1.wav").is_file());
    assert!(film_dir.join("audio/s1.words.json").is_file());
    assert!(film_dir.join("audio/s1.levels.json").is_file());
    assert!(film_dir.join("audio/bgm_s1.wav").is_file());
    let manifest: SceneAudioManifest =
        serde_json::from_str(&std::fs::read_to_string(film_dir.join("scene.json")).unwrap())
            .unwrap();
    assert_eq!(manifest.scenes[0].bgm.as_deref(), Some("audio/bgm_s1.wav"));
    assert_eq!(
        manifest
            .audio_mix
            .as_ref()
            .and_then(|m| m["musicMood"].as_str()),
        Some("cheerful")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn film_audio_migrates_legacy_film_json_into_native_scene_json_and_strips_html_fields() {
    let dir = std::env::temp_dir().join(format!("aetheria_legacy_mig_{}", crate::paths::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = dir.to_string_lossy().to_string();

    let film_dir = resolve_target_film_dir(&dir, "Legacy Project").unwrap();
    std::fs::write(
        film_dir.join("film.json"),
        serde_json::to_string_pretty(&json!({
            "schemaVersion": 1,
            "manageIndexHtml": true,
            "stageMode": "html",
            "useThree": true,
            "title": "Legacy Project",
            "width": 1280,
            "height": 720,
            "fps": 30,
            "background": "#10141c",
            "unifiedScene": { "kind": "native3d" },
            "scenes": [
                {
                    "id": "s1",
                    "title": "Intro",
                    "script": "script/scene1.js",
                    "start": 0.0,
                    "duration": 1.5,
                    "accent": "#38bdf8"
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let res = execute_film_audio(
        "ses_mig",
        &ws,
        &json!({
            "mode": "showreel",
            "bpm": 120.0,
            "scenes": [{ "id": "s1", "narration": "", "duration": 2.0 }]
        }),
    )
    .await;
    assert_eq!(res["ok"], true, "migration error: {:?}", res);

    let migrated_raw = std::fs::read_to_string(film_dir.join("scene.json")).unwrap();
    let migrated_val: Value = serde_json::from_str(&migrated_raw).unwrap();
    assert_eq!(migrated_val["schemaVersion"], 2);
    assert_eq!(migrated_val["title"], "Legacy Project");
    assert_eq!(migrated_val["width"], 1280);
    assert_eq!(migrated_val["unifiedScene"]["kind"], "native3d");
    assert!(migrated_val.get("manageIndexHtml").is_none());
    assert!(migrated_val.get("stageMode").is_none());
    assert!(migrated_val.get("useThree").is_none());
    assert!(migrated_val["scenes"][0].get("script").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}
