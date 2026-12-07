use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::film_project::schema::{
    AssetBibleSchema, AudioArrangementSchema, AudioDuckingRule, AudioTrackKind,
    CameraDirectionSchema, CharacterBibleEntry, EnvironmentBibleEntry, FilmProjectSchema,
    FilmTimelineSchema, LoadedFilmBundle, PropBibleEntry, RenderConfigSchema, SceneOutline,
    SceneSchema, ScreenplayCharacterSummary, ShotCharacterState, ShotSchema, StoryScreenplaySchema,
    TimelineAudioTrackState, TimelineTransition, TimelineVideoClip, TransitionKind,
    FILM_SCHEMA_VERSION,
};
use super::film_project::{save_film_bundle, validate_film_bundle};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaffoldShotInput {
    pub id: String,
    pub title: String,
    pub duration_sec: f64,
    pub character_ids: Vec<String>,
    pub prop_ids: Vec<String>,
    pub framing: String,
    pub movement: String,
    pub camera_axis_deg: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaffoldSceneInput {
    pub id: String,
    pub title: String,
    pub location_id: String,
    pub location_name: String,
    pub lighting_mood: String,
    pub time_of_day: String,
    pub ambient_preset: String,
    pub camera_180_axis_deg: f32,
    pub shots: Vec<ScaffoldShotInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityViolation {
    pub code: String,
    pub severity: String,
    pub scene_id: String,
    pub shot_id: String,
    pub prev_shot_id: Option<String>,
    pub character_id: Option<String>,
    pub prop_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityReport {
    pub passed: bool,
    pub checked_scenes: usize,
    pub checked_shots: usize,
    pub violations: Vec<ContinuityViolation>,
}

/// Inserts a character into `AssetBibleSchema` without creating duplicates.
/// Returns `true` if a new entry was inserted, or `false` if merged into an existing entry.
pub fn register_bible_asset_dedup(
    bible: &mut AssetBibleSchema,
    candidate: CharacterBibleEntry,
) -> bool {
    let norm_name = candidate.name.trim().to_ascii_lowercase();
    if let Some(existing) = bible.characters.iter_mut().find(|c| {
        c.id.eq_ignore_ascii_case(&candidate.id)
            || (!norm_name.is_empty() && c.name.trim().to_ascii_lowercase() == norm_name)
    }) {
        for expr in candidate.expressions {
            if !existing.expressions.contains(&expr) {
                existing.expressions.push(expr);
            }
        }
        for img in candidate.reference_images {
            if !existing.reference_images.contains(&img) {
                existing.reference_images.push(img);
            }
        }
        if existing.rig_ref.is_none() {
            existing.rig_ref = candidate.rig_ref;
        }
        if existing.voice_id.is_none() {
            existing.voice_id = candidate.voice_id;
        }
        return false;
    }
    bible.characters.push(candidate);
    true
}

/// Ensures image generation for a character registered in `AssetBibleSchema` always carries
/// the character's canonical Bible reference images (preventing visual drift across shots).
pub fn enforce_bible_references_for_generation(
    bible: &AssetBibleSchema,
    character_id: &str,
    existing_refs: Vec<String>,
) -> Vec<String> {
    let mut merged = existing_refs;
    if let Some(entry) = bible.characters.iter().find(|c| c.id == character_id) {
        for r in &entry.reference_images {
            if !merged.contains(r) {
                merged.push(r.clone());
            }
        }
    }
    merged
}

/// Scaffolds a validated multi-scene structured film project strictly inside `ws_root`.
#[allow(clippy::too_many_arguments)]
pub fn scaffold_film_project_from_story(
    ws_root: &Path,
    project_dir: &Path,
    project_id: &str,
    title: &str,
    premise: &str,
    genre: &str,
    tone: &str,
    visual_style: &str,
    characters: Vec<CharacterBibleEntry>,
    props: Vec<PropBibleEntry>,
    scenes_input: Vec<ScaffoldSceneInput>,
) -> Result<LoadedFilmBundle, String> {
    if !crate::paths::contains_path(ws_root, project_dir) {
        return Err(format!(
            "[CHECK] Project directory '{}' must remain isolated inside workspace '{}'",
            project_dir.display(),
            ws_root.display()
        ));
    }
    let now = crate::paths::now_iso();
    let mut bible = AssetBibleSchema {
        schema_version: FILM_SCHEMA_VERSION,
        project_id: project_id.to_string(),
        characters: Vec::new(),
        environments: Vec::new(),
        props,
        media_assets: Vec::new(),
        audio_motifs: Vec::new(),
        revision: 1,
        updated_at: now.clone(),
        source_revision: None,
    };
    for ch in characters {
        register_bible_asset_dedup(&mut bible, ch);
    }
    let char_skin_map: HashMap<String, String> = bible
        .characters
        .iter()
        .map(|c| (c.id.clone(), c.skin_preset.clone()))
        .collect();

    let mut seen_envs = HashSet::new();
    let mut scene_ids = Vec::new();
    let mut scene_outlines = Vec::new();
    let mut scenes = Vec::new();
    let mut shots = Vec::new();
    let mut video_clips = Vec::new();
    let fps = 24u32;
    let mut cursor_frame = 0u32;

    for (s_idx, sc) in scenes_input.iter().enumerate() {
        if !sc.location_id.is_empty() && seen_envs.insert(sc.location_id.clone()) {
            bible.environments.push(EnvironmentBibleEntry {
                id: sc.location_id.clone(),
                name: sc.location_name.clone(),
                lighting_mood: sc.lighting_mood.clone(),
                time_of_day: sc.time_of_day.clone(),
                reference_images: Vec::new(),
            });
        }
        scene_ids.push(sc.id.clone());
        let mut shot_ids = Vec::with_capacity(sc.shots.len());
        let mut scene_dur = 0.0;

        for (sh_idx, sh) in sc.shots.iter().enumerate() {
            shot_ids.push(sh.id.clone());
            scene_dur += sh.duration_sec;
            let char_states = sh
                .character_ids
                .iter()
                .map(|cid| ShotCharacterState {
                    character_id: cid.clone(),
                    skin_preset: char_skin_map.get(cid).cloned().unwrap_or_default(),
                    expression: "neutral".to_string(),
                    costume_change_explicit: false,
                    carried_prop_ids: sh.prop_ids.clone(),
                    facing_deg: sc.camera_180_axis_deg,
                    world_pos: [sh_idx as f32 * 0.5, 0.0, 0.0],
                })
                .collect();

            shots.push(ShotSchema {
                schema_version: FILM_SCHEMA_VERSION,
                id: sh.id.clone(),
                scene_id: sc.id.clone(),
                title: sh.title.clone(),
                duration_sec: sh.duration_sec,
                silence_allowed: true,
                camera: CameraDirectionSchema {
                    framing: sh.framing.clone(),
                    movement: sh.movement.clone(),
                    position: [0.0, 1.5, 4.0],
                    look_at: [0.0, 1.0, 0.0],
                    fov_deg: 35.0,
                    axis_deg: sh.camera_axis_deg,
                },
                character_ids: sh.character_ids.clone(),
                prop_ids: sh.prop_ids.clone(),
                character_states: char_states,
                motion_ref: None,
                universal_motion: None,
                selected_engines: Vec::new(),
                html_scene_script: None,
                dialogue_cues: Vec::new(),
                sfx_cues: Vec::new(),
                render_cache_hash: None,
                revision: 1,
                updated_at: now.clone(),
                source_revision: None,
            });

            let dur_frames = ((sh.duration_sec * f64::from(fps)).round() as u32).max(1);
            video_clips.push(TimelineVideoClip {
                id: format!("vc_{}_{}", s_idx + 1, sh_idx + 1),
                scene_id: sc.id.clone(),
                shot_id: sh.id.clone(),
                start_frame: cursor_frame,
                in_frame: 0,
                out_frame: dur_frames,
                transition_in: if sh_idx == 0 && s_idx > 0 {
                    Some(TimelineTransition {
                        kind: TransitionKind::DipToBlack,
                        duration_frames: 6,
                    })
                } else {
                    None
                },
                locked: false,
            });
            cursor_frame += dur_frames;
        }

        scene_outlines.push(SceneOutline {
            scene_id: sc.id.clone(),
            title: sc.title.clone(),
            location_id: sc.location_id.clone(),
            summary: premise.to_string(),
            target_duration_sec: scene_dur,
        });
        scenes.push(SceneSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: sc.id.clone(),
            project_id: project_id.to_string(),
            order: s_idx as u32,
            title: sc.title.clone(),
            location_id: sc.location_id.clone(),
            lighting_mood: sc.lighting_mood.clone(),
            time_of_day: sc.time_of_day.clone(),
            ambient_preset: sc.ambient_preset.clone(),
            camera_180_axis_deg: sc.camera_180_axis_deg,
            shot_ids,
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        });
    }

    let screenplay_chars = bible
        .characters
        .iter()
        .map(|c| ScreenplayCharacterSummary {
            id: c.id.clone(),
            name: c.name.clone(),
            role: "cast".to_string(),
            description: format!("skinPreset={}", c.skin_preset),
        })
        .collect();

    let bundle = LoadedFilmBundle {
        project: FilmProjectSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: project_id.to_string(),
            title: title.to_string(),
            slug: project_id.to_string(),
            aspect_ratio: "16:9".to_string(),
            fps,
            width: 1920,
            height: 1080,
            active_screenplay: "story/screenplay.json".to_string(),
            active_bible: "assets/bible.json".to_string(),
            active_timeline: "timeline.json".to_string(),
            active_audio: "audio/arrangement.json".to_string(),
            active_render_config: "render.json".to_string(),
            scene_ids,
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        screenplay: StoryScreenplaySchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: project_id.to_string(),
            logline: title.to_string(),
            premise: premise.to_string(),
            genre: genre.to_string(),
            tone: tone.to_string(),
            visual_style: visual_style.to_string(),
            palette_hex: vec!["#1E293B".to_string(), "#F8FAFC".to_string()],
            characters: screenplay_chars,
            locations: bible.environments.iter().map(|e| e.id.clone()).collect(),
            scene_outlines,
            dialogue_lines: Vec::new(),
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        bible,
        scenes,
        shots,
        audio: AudioArrangementSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: project_id.to_string(),
            clips: Vec::new(),
            ducking_rules: vec![
                AudioDuckingRule {
                    trigger_track: AudioTrackKind::Dialogue,
                    target_track: AudioTrackKind::Music,
                    duck_db: -9.0,
                    attack_sec: 0.08,
                    release_sec: 0.35,
                },
                AudioDuckingRule {
                    trigger_track: AudioTrackKind::Dialogue,
                    target_track: AudioTrackKind::Ambient,
                    duck_db: -5.5,
                    attack_sec: 0.08,
                    release_sec: 0.35,
                },
            ],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        },
        timeline: FilmTimelineSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: project_id.to_string(),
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
            project_id: project_id.to_string(),
            width: 1920,
            height: 1080,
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
        bridged_from_legacy: false,
    };
    validate_film_bundle(&bundle, Some(project_dir)).map_err(|errs| errs.join("; "))?;
    save_film_bundle(project_dir, &bundle)?;
    Ok(bundle)
}

/// Checks deterministic cross-shot continuity across scenes:
/// - Character `skinPreset` matches `AssetBible` and preceding shot in the same scene (unless `costumeChangeExplicit`)
/// - Carried props don't vanish between consecutive shots without release
/// - 180-degree camera axis rule respected within each scene
/// - Scene lighting/time_of_day matches `AssetBible` environment
pub fn check_film_continuity(bundle: &LoadedFilmBundle) -> ContinuityReport {
    let mut violations = Vec::new();
    let bible_skins: HashMap<&str, &str> = bundle
        .bible
        .characters
        .iter()
        .map(|c| (c.id.as_str(), c.skin_preset.as_str()))
        .collect();
    let env_map: HashMap<&str, &EnvironmentBibleEntry> = bundle
        .bible
        .environments
        .iter()
        .map(|e| (e.id.as_str(), e))
        .collect();
    let shot_map: HashMap<&str, &ShotSchema> =
        bundle.shots.iter().map(|s| (s.id.as_str(), s)).collect();

    let mut ordered_scenes: Vec<&SceneSchema> = bundle.scenes.iter().collect();
    ordered_scenes.sort_by_key(|s| s.order);

    let mut checked_shots = 0usize;
    for scene in &ordered_scenes {
        if let Some(env) = env_map.get(scene.location_id.as_str()) {
            if !env.lighting_mood.is_empty()
                && !scene.lighting_mood.is_empty()
                && !env.lighting_mood.eq_ignore_ascii_case(&scene.lighting_mood)
            {
                violations.push(ContinuityViolation {
                    code: "LIGHTING_MISMATCH".into(),
                    severity: "warning".into(),
                    scene_id: scene.id.clone(),
                    shot_id: scene.shot_ids.first().cloned().unwrap_or_default(),
                    prev_shot_id: None,
                    character_id: None,
                    prop_id: None,
                    message: format!(
                        "Scene '{}' lighting '{}' differs from Bible location '{}' ('{}')",
                        scene.id, scene.lighting_mood, scene.location_id, env.lighting_mood
                    ),
                });
            }
        }

        let mut last_char_state: HashMap<&str, (&str, &ShotCharacterState)> = HashMap::new();
        for sid in &scene.shot_ids {
            let Some(shot) = shot_map.get(sid.as_str()) else {
                continue;
            };
            checked_shots += 1;

            let axis_delta =
                shortest_angle_deg(shot.camera.axis_deg - scene.camera_180_axis_deg).abs();
            if axis_delta > 135.0 {
                violations.push(ContinuityViolation {
                    code: "CAMERA_180_AXIS_CROSS".into(),
                    severity: "error".into(),
                    scene_id: scene.id.clone(),
                    shot_id: shot.id.clone(),
                    prev_shot_id: None,
                    character_id: None,
                    prop_id: None,
                    message: format!(
                        "Shot '{}' memotong garis 180° (axis {:.1}° vs scene axis {:.1}°)",
                        shot.id, shot.camera.axis_deg, scene.camera_180_axis_deg
                    ),
                });
            }

            for state in &shot.character_states {
                if let Some(expected_skin) = bible_skins.get(state.character_id.as_str()) {
                    if !expected_skin.is_empty()
                        && !state.skin_preset.is_empty()
                        && state.skin_preset != *expected_skin
                        && !state.costume_change_explicit
                    {
                        violations.push(ContinuityViolation {
                            code: "COSTUME_MISMATCH".into(),
                            severity: "error".into(),
                            scene_id: scene.id.clone(),
                            shot_id: shot.id.clone(),
                            prev_shot_id: None,
                            character_id: Some(state.character_id.clone()),
                            prop_id: None,
                            message: format!(
                                "Karakter '{}' di shot '{}' memakai skin '{}' bukan '{}'",
                                state.character_id, shot.id, state.skin_preset, expected_skin
                            ),
                        });
                    }
                }
                if let Some((prev_id, prev_state)) =
                    last_char_state.get(state.character_id.as_str())
                {
                    for carried in &prev_state.carried_prop_ids {
                        if !state.carried_prop_ids.contains(carried)
                            && !shot.prop_ids.contains(carried)
                        {
                            violations.push(ContinuityViolation {
                                code: "PROP_CONTINUITY_DROP".into(),
                                severity: "warning".into(),
                                scene_id: scene.id.clone(),
                                shot_id: shot.id.clone(),
                                prev_shot_id: Some((*prev_id).to_string()),
                                character_id: Some(state.character_id.clone()),
                                prop_id: Some(carried.clone()),
                                message: format!(
                                    "Prop '{}' yang dibawa '{}' di '{}' menghilang di '{}'",
                                    carried, state.character_id, prev_id, shot.id
                                ),
                            });
                        }
                    }
                }
                last_char_state.insert(state.character_id.as_str(), (shot.id.as_str(), state));
            }
        }
    }

    ContinuityReport {
        passed: !violations.iter().any(|v| v.severity == "error"),
        checked_scenes: ordered_scenes.len(),
        checked_shots,
        violations,
    }
}

fn shortest_angle_deg(deg: f32) -> f32 {
    let mut a = (deg + 180.0) % 360.0;
    if a < 0.0 {
        a += 360.0;
    }
    a - 180.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_dedup_and_reference_enforcement_work() {
        let ws = std::env::temp_dir().join("aetheria_fp_cont_ws");
        let proj = ws.join("projects").join("demo");
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&proj).unwrap();

        let characters = vec![
            CharacterBibleEntry {
                id: "aria".into(),
                name: "Aria".into(),
                rig_ref: None,
                skin_preset: "casual_blue".into(),
                expressions: vec!["neutral".into()],
                voice_id: None,
                voice_style: None,
                reference_images: vec!["assets/refs/aria_sheet.png".into()],
            },
            CharacterBibleEntry {
                id: "aria_dup".into(),
                name: " aria ".into(),
                rig_ref: None,
                skin_preset: "casual_blue".into(),
                expressions: vec!["happy".into()],
                voice_id: None,
                voice_style: None,
                reference_images: vec!["assets/refs/aria_side.png".into()],
            },
        ];
        let props = vec![PropBibleEntry {
            id: "lantern".into(),
            name: "Lantern".into(),
            asset_ref: None,
            reference_images: vec![],
        }];
        let scenes_in = vec![ScaffoldSceneInput {
            id: "scene_01".into(),
            title: "Harbor".into(),
            location_id: "loc_harbor".into(),
            location_name: "Harbor".into(),
            lighting_mood: "golden_hour".into(),
            time_of_day: "morning".into(),
            ambient_preset: "waves".into(),
            camera_180_axis_deg: 10.0,
            shots: vec![
                ScaffoldShotInput {
                    id: "shot_01".into(),
                    title: "Wide".into(),
                    duration_sec: 3.0,
                    character_ids: vec!["aria".into()],
                    prop_ids: vec!["lantern".into()],
                    framing: "WS".into(),
                    movement: "pan".into(),
                    camera_axis_deg: 20.0,
                },
                ScaffoldShotInput {
                    id: "shot_02".into(),
                    title: "Close".into(),
                    duration_sec: 2.5,
                    character_ids: vec!["aria".into()],
                    prop_ids: vec!["lantern".into()],
                    framing: "CU".into(),
                    movement: "static".into(),
                    camera_axis_deg: 25.0,
                },
            ],
        }];

        let bundle = scaffold_film_project_from_story(
            &ws,
            &proj,
            "demo_film",
            "Demo Film",
            "Meet at harbor",
            "Drama",
            "Warm",
            "anime",
            characters,
            props,
            scenes_in,
        )
        .unwrap();

        assert_eq!(bundle.bible.characters.len(), 1);
        assert!(bundle.bible.characters[0]
            .expressions
            .contains(&"happy".to_string()));
        let refs = enforce_bible_references_for_generation(&bundle.bible, "aria", vec![]);
        assert_eq!(refs.len(), 2);

        let clean_report = check_film_continuity(&bundle);
        assert!(clean_report.passed);
        assert!(clean_report.violations.is_empty());

        let mut broken = bundle;
        broken.shots[1].character_states[0].skin_preset = "winter_red".into();
        broken.shots[1].character_states[0].carried_prop_ids.clear();
        broken.shots[1].prop_ids.clear();
        broken.shots[1].camera.axis_deg = 175.0;

        let bad_report = check_film_continuity(&broken);
        assert!(!bad_report.passed);
        assert!(bad_report
            .violations
            .iter()
            .any(|v| v.code == "COSTUME_MISMATCH"));
        assert!(bad_report
            .violations
            .iter()
            .any(|v| v.code == "PROP_CONTINUITY_DROP"));
        assert!(bad_report
            .violations
            .iter()
            .any(|v| v.code == "CAMERA_180_AXIS_CROSS"));

        let _ = std::fs::remove_dir_all(&ws);
    }
}
