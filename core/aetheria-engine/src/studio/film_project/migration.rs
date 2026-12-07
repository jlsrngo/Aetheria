use std::path::Path;

use serde_json::Value;

use super::schema::{
    AssetBibleSchema, AudioArrangementSchema, AudioClipSpec, AudioTrackKind, CameraDirectionSchema,
    FilmProjectSchema, FilmTimelineSchema, LoadedFilmBundle, RenderConfigSchema, SceneSchema,
    ShotSchema, StoryScreenplaySchema, TimelineAudioTrackState, TimelineVideoClip,
    FILM_SCHEMA_VERSION,
};
use super::validator::{is_safe_doc_id, resolve_project_doc_path, validate_film_bundle};

/// Reads JSON from an isolated relative path inside `project_dir`.
fn read_json_doc<T: serde::de::DeserializeOwned>(
    project_dir: &Path,
    rel_path: &str,
) -> Result<T, String> {
    let full = resolve_project_doc_path(project_dir, rel_path)?;
    let raw = std::fs::read_to_string(&full)
        .map_err(|e| format!("Gagal membaca '{}': {}", full.display(), e))?;
    serde_json::from_str::<T>(&raw).map_err(|e| format!("JSON korup pada '{}': {}", rel_path, e))
}

fn write_json_atomic<T: serde::Serialize>(
    project_dir: &Path,
    rel_path: &str,
    value: &T,
) -> Result<(), String> {
    let target = resolve_project_doc_path(project_dir, rel_path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder '{}': {}", parent.display(), e))?;
    }
    let body = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Gagal serialisasi '{}': {}", rel_path, e))?;
    let tmp = target.with_extension("json.tmp");
    std::fs::write(&tmp, body)
        .map_err(|e| format!("Gagal menulis file sementara '{}': {}", tmp.display(), e))?;
    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&tmp, &target)
        .map_err(|e| format!("Gagal memindahkan ke '{}': {}", target.display(), e))?;
    Ok(())
}

/// Validates and persists the structured multi-file film bundle inside `project_dir`.
pub fn save_film_bundle(project_dir: &Path, bundle: &LoadedFilmBundle) -> Result<(), String> {
    validate_film_bundle(bundle, Some(project_dir))
        .map_err(|errs| format!("Validasi proyek film gagal:\n- {}", errs.join("\n- ")))?;

    write_json_atomic(project_dir, "project.json", &bundle.project)?;
    write_json_atomic(
        project_dir,
        &bundle.project.active_screenplay,
        &bundle.screenplay,
    )?;
    write_json_atomic(project_dir, &bundle.project.active_bible, &bundle.bible)?;
    write_json_atomic(project_dir, &bundle.project.active_audio, &bundle.audio)?;
    write_json_atomic(
        project_dir,
        &bundle.project.active_timeline,
        &bundle.timeline,
    )?;
    write_json_atomic(
        project_dir,
        &bundle.project.active_render_config,
        &bundle.render_config,
    )?;

    for scene in &bundle.scenes {
        let scene_rel = format!("scenes/{}/scene.json", scene.id);
        write_json_atomic(project_dir, &scene_rel, scene)?;
    }
    for shot in &bundle.shots {
        let shot_rel = format!("scenes/{}/shots/{}.json", shot.scene_id, shot.id);
        write_json_atomic(project_dir, &shot_rel, shot)?;
    }
    Ok(())
}

/// Loads a structured `project.json` film bundle, or transparently builds a read-only virtual
/// `LoadedFilmBundle` when pointing at a legacy `film.json` / `index.html` composition folder.
pub fn load_or_bridge_legacy_film(project_dir: &Path) -> Result<LoadedFilmBundle, String> {
    if project_dir.join("project.json").is_file() {
        let project: FilmProjectSchema = read_json_doc(project_dir, "project.json")?;
        let screenplay: StoryScreenplaySchema =
            read_json_doc(project_dir, &project.active_screenplay)?;
        let bible: AssetBibleSchema = read_json_doc(project_dir, &project.active_bible)?;
        let audio: AudioArrangementSchema = read_json_doc(project_dir, &project.active_audio)?;
        let timeline: FilmTimelineSchema = read_json_doc(project_dir, &project.active_timeline)?;
        let render_config: RenderConfigSchema =
            read_json_doc(project_dir, &project.active_render_config)?;

        let mut scenes = Vec::with_capacity(project.scene_ids.len());
        let mut shots = Vec::new();
        for sid in &project.scene_ids {
            if !is_safe_doc_id(sid) {
                return Err(format!(
                    "[PERIKSA] sceneId tidak aman di project.json: '{sid}'"
                ));
            }
            let scene: SceneSchema =
                read_json_doc(project_dir, &format!("scenes/{sid}/scene.json"))?;
            for shid in &scene.shot_ids {
                if !is_safe_doc_id(shid) {
                    return Err(format!(
                        "[PERIKSA] shotId tidak aman di scene '{sid}': '{shid}'"
                    ));
                }
                let shot: ShotSchema =
                    read_json_doc(project_dir, &format!("scenes/{sid}/shots/{shid}.json"))?;
                shots.push(shot);
            }
            scenes.push(scene);
        }

        let bundle = LoadedFilmBundle {
            project,
            screenplay,
            bible,
            scenes,
            shots,
            audio,
            timeline,
            render_config,
            bridged_from_legacy: false,
        };
        validate_film_bundle(&bundle, Some(project_dir)).map_err(|errs| errs.join("; "))?;
        return Ok(bundle);
    }

    bridge_legacy_film_json(project_dir)
}

fn bridge_legacy_film_json(project_dir: &Path) -> Result<LoadedFilmBundle, String> {
    let film_json_path = project_dir.join("film.json");
    if !film_json_path.is_file() && !project_dir.join("index.html").is_file() {
        return Err(format!(
            "Tidak ditemukan project.json maupun film.json legacy di '{}'",
            project_dir.display()
        ));
    }

    let raw_value: Value = if film_json_path.is_file() {
        let raw = std::fs::read_to_string(&film_json_path)
            .map_err(|e| format!("Gagal membaca legacy film.json: {e}"))?;
        serde_json::from_str(&raw).unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let folder_slug = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_slug)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "legacy_film".to_string());

    let title = raw_value
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&folder_slug)
        .to_string();
    let fps = raw_value
        .get("fps")
        .and_then(Value::as_u64)
        .map(|v| v as u32)
        .filter(|&v| v > 0)
        .unwrap_or(30);
    let width = raw_value
        .get("width")
        .and_then(Value::as_u64)
        .map(|v| v as u32)
        .filter(|&v| v > 0)
        .unwrap_or(1920);
    let height = raw_value
        .get("height")
        .and_then(Value::as_u64)
        .map(|v| v as u32)
        .filter(|&v| v > 0)
        .unwrap_or(1080);

    let now = crate::paths::now_iso();
    let mut scene_ids = Vec::new();
    let mut scenes = Vec::new();
    let mut shots = Vec::new();
    let mut video_clips = Vec::new();
    let mut audio_clips = Vec::new();
    let mut cursor_frame = 0u32;
    let mut cursor_sec = 0.0f64;

    let legacy_scenes = raw_value
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| {
            vec![serde_json::json!({
                "id": "scene_01",
                "title": title.clone(),
                "durationSec": 5.0
            })]
        });

    for (idx, item) in legacy_scenes.iter().enumerate() {
        let raw_sid = item
            .get("id")
            .and_then(Value::as_str)
            .map(sanitize_slug)
            .filter(|s| is_safe_doc_id(s))
            .unwrap_or_else(|| format!("scene_{:02}", idx + 1));
        let sid = if scene_ids.contains(&raw_sid) {
            format!("{raw_sid}_{idx}")
        } else {
            raw_sid
        };
        let dur_sec = item
            .get("durationSec")
            .or_else(|| item.get("duration"))
            .and_then(Value::as_f64)
            .filter(|&d| d.is_finite() && d > 0.0)
            .unwrap_or(4.0);
        let shot_id = format!("{sid}_shot_01");
        let dur_frames = ((dur_sec * f64::from(fps)).round() as u32).max(1);

        scene_ids.push(sid.clone());
        scenes.push(SceneSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: sid.clone(),
            project_id: folder_slug.clone(),
            order: idx as u32,
            title: item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(&sid)
                .to_string(),
            location_id: String::new(),
            lighting_mood: "neutral".to_string(),
            time_of_day: "day".to_string(),
            ambient_preset: String::new(),
            camera_180_axis_deg: 0.0,
            shot_ids: vec![shot_id.clone()],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        });
        shots.push(ShotSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: shot_id.clone(),
            scene_id: sid.clone(),
            title: format!("Shot {}", idx + 1),
            duration_sec: dur_sec,
            silence_allowed: true,
            camera: CameraDirectionSchema::default(),
            character_ids: Vec::new(),
            prop_ids: Vec::new(),
            character_states: Vec::new(),
            motion_ref: None,
            universal_motion: None,
            selected_engines: Vec::new(),
            html_scene_script: item.get("src").and_then(Value::as_str).map(str::to_string),
            dialogue_cues: Vec::new(),
            sfx_cues: Vec::new(),
            render_cache_hash: None,
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        });
        video_clips.push(TimelineVideoClip {
            id: format!("vclip_{:02}", idx + 1),
            scene_id: sid.clone(),
            shot_id: shot_id.clone(),
            start_frame: cursor_frame,
            in_frame: 0,
            out_frame: dur_frames,
            transition_in: None,
            locked: false,
        });
        if let Some(vo) = item.get("voPath").and_then(Value::as_str) {
            if resolve_project_doc_path(project_dir, vo).is_ok() {
                audio_clips.push(AudioClipSpec {
                    id: format!("vo_{:02}", idx + 1),
                    track: AudioTrackKind::Dialogue,
                    scene_id: Some(sid),
                    shot_id: Some(shot_id),
                    character_id: None,
                    asset_path: vo.to_string(),
                    words_path: item
                        .get("wordsPath")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    levels_path: item
                        .get("levelsPath")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    start_sec: cursor_sec,
                    end_sec: cursor_sec + dur_sec,
                    in_offset_sec: 0.0,
                    gain_db: 0.0,
                    fade_in_sec: 0.02,
                    fade_out_sec: 0.04,
                    allow_dialogue_overlap: false,
                    volume_keyframes: Vec::new(),
                });
            }
        }
        cursor_frame += dur_frames;
        cursor_sec += dur_sec;
    }

    let project = FilmProjectSchema {
        schema_version: FILM_SCHEMA_VERSION,
        id: folder_slug.clone(),
        title,
        slug: folder_slug.clone(),
        aspect_ratio: format!("{width}:{height}"),
        fps,
        width,
        height,
        active_screenplay: "story/screenplay.json".to_string(),
        active_bible: "assets/bible.json".to_string(),
        active_timeline: "timeline.json".to_string(),
        active_audio: "audio/arrangement.json".to_string(),
        active_render_config: "render.json".to_string(),
        scene_ids,
        revision: 1,
        updated_at: now.clone(),
        source_revision: None,
    };
    let bundle = LoadedFilmBundle {
        project,
        screenplay: StoryScreenplaySchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: folder_slug.clone(),
            logline: String::new(),
            premise: String::new(),
            genre: "legacy-motion".to_string(),
            tone: String::new(),
            visual_style: String::new(),
            palette_hex: Vec::new(),
            characters: Vec::new(),
            locations: Vec::new(),
            scene_outlines: Vec::new(),
            dialogue_lines: Vec::new(),
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        bible: AssetBibleSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: folder_slug.clone(),
            characters: Vec::new(),
            environments: Vec::new(),
            props: Vec::new(),
            media_assets: Vec::new(),
            audio_motifs: Vec::new(),
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        scenes,
        shots,
        audio: AudioArrangementSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: folder_slug.clone(),
            clips: audio_clips,
            ducking_rules: Vec::new(),
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        timeline: FilmTimelineSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: folder_slug.clone(),
            fps,
            video_clips,
            audio_tracks: vec![
                TimelineAudioTrackState {
                    track: AudioTrackKind::Dialogue,
                    muted: false,
                    solo: false,
                },
                TimelineAudioTrackState {
                    track: AudioTrackKind::Music,
                    muted: false,
                    solo: false,
                },
                TimelineAudioTrackState {
                    track: AudioTrackKind::Ambient,
                    muted: false,
                    solo: false,
                },
                TimelineAudioTrackState {
                    track: AudioTrackKind::Sfx,
                    muted: false,
                    solo: false,
                },
            ],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        render_config: RenderConfigSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: folder_slug,
            width,
            height,
            fps,
            codec: "h264".to_string(),
            quality_preset: "standard".to_string(),
            partial_render_enabled: true,
            loudnorm_lufs: -14.0,
            peak_ceiling_dbtp: -1.0,
            revision: 1,
            updated_at: now,
            source_revision: None,
        },
        bridged_from_legacy: true,
    };
    validate_film_bundle(&bundle, Some(project_dir)).map_err(|errs| errs.join("; "))?;
    Ok(bundle)
}

fn sanitize_slug(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
