pub mod migration;
pub mod schema;
pub mod validator;

pub use migration::{load_or_bridge_legacy_film, save_film_bundle};
pub use schema::*;
pub use validator::{is_safe_doc_id, resolve_project_doc_path, validate_film_bundle};

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample_two_scene_four_shot_bundle() -> LoadedFilmBundle {
        let now = "2026-12-03T12:00:00Z".to_string();
        let project = FilmProjectSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: "mini_film_01".into(),
            title: "Angin Pagi di Dermaga".into(),
            slug: "angin_pagi_dermaga".into(),
            aspect_ratio: "16:9".into(),
            fps: 24,
            width: 1920,
            height: 1080,
            active_screenplay: "story/screenplay.json".into(),
            active_bible: "assets/bible.json".into(),
            active_timeline: "timeline.json".into(),
            active_audio: "audio/arrangement.json".into(),
            active_render_config: "render.json".into(),
            scene_ids: vec!["scene_01".into(), "scene_02".into()],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        };
        let bible = AssetBibleSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: "mini_film_01".into(),
            characters: vec![
                CharacterBibleEntry {
                    id: "aria".into(),
                    name: "Aria".into(),
                    rig_ref: Some("assets/rigs/aria.json".into()),
                    skin_preset: "casual_blue".into(),
                    expressions: vec!["neutral".into(), "smile".into()],
                    voice_id: Some("voice_aria_id".into()),
                    voice_style: Some("warm".into()),
                    reference_images: vec!["assets/refs/aria_turnaround.png".into()],
                },
                CharacterBibleEntry {
                    id: "kai".into(),
                    name: "Kai".into(),
                    rig_ref: Some("assets/rigs/kai.json".into()),
                    skin_preset: "coat_navy".into(),
                    expressions: vec!["neutral".into(), "focused".into()],
                    voice_id: Some("voice_kai_id".into()),
                    voice_style: Some("calm".into()),
                    reference_images: vec!["assets/refs/kai_turnaround.png".into()],
                },
            ],
            environments: vec![
                EnvironmentBibleEntry {
                    id: "dermaga_pagi".into(),
                    name: "Dermaga Pagi".into(),
                    lighting_mood: "golden_morning".into(),
                    time_of_day: "morning".into(),
                    reference_images: vec![],
                },
                EnvironmentBibleEntry {
                    id: "kafe_pesisir".into(),
                    name: "Kafe Pesisir".into(),
                    lighting_mood: "warm_indoor".into(),
                    time_of_day: "morning".into(),
                    reference_images: vec![],
                },
            ],
            props: vec![PropBibleEntry {
                id: "keranjang_anyam".into(),
                name: "Keranjang Anyam".into(),
                asset_ref: Some("assets/props/basket.json".into()),
                reference_images: vec![],
            }],
            media_assets: vec![],
            audio_motifs: vec![],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        };
        let screenplay = StoryScreenplaySchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: "mini_film_01".into(),
            logline: "Dua sahabat bertemu di dermaga sebelum kapal berangkat.".into(),
            premise: "Perpisahan singkat dengan janji pulang.".into(),
            genre: "Slice of Life".into(),
            tone: "warm".into(),
            visual_style: "anime_cel".into(),
            palette_hex: vec!["#1E293B".into(), "#E2E8F0".into(), "#F59E0B".into()],
            characters: vec![],
            locations: vec!["dermaga_pagi".into(), "kafe_pesisir".into()],
            scene_outlines: vec![],
            dialogue_lines: vec![
                DialogueLine {
                    id: "dl_01".into(),
                    scene_id: "scene_01".into(),
                    shot_id: Some("shot_01".into()),
                    character_id: "aria".into(),
                    text: "Anginnya kencang sekali pagi ini.".into(),
                    emotion_tag: Some("[gentle]".into()),
                    estimated_duration_sec: 2.0,
                },
                DialogueLine {
                    id: "dl_02".into(),
                    scene_id: "scene_01".into(),
                    shot_id: Some("shot_02".into()),
                    character_id: "kai".into(),
                    text: "Kapal kita masih setengah jam lagi.".into(),
                    emotion_tag: Some("[calm]".into()),
                    estimated_duration_sec: 2.0,
                },
            ],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        };
        let scenes = vec![
            SceneSchema {
                schema_version: FILM_SCHEMA_VERSION,
                id: "scene_01".into(),
                project_id: "mini_film_01".into(),
                order: 0,
                title: "Dermaga".into(),
                location_id: "dermaga_pagi".into(),
                lighting_mood: "golden_morning".into(),
                time_of_day: "morning".into(),
                ambient_preset: "harbor_wind".into(),
                camera_180_axis_deg: 20.0,
                shot_ids: vec!["shot_01".into(), "shot_02".into()],
                revision: 1,
                updated_at: now.clone(),
                source_revision: None,
            },
            SceneSchema {
                schema_version: FILM_SCHEMA_VERSION,
                id: "scene_02".into(),
                project_id: "mini_film_01".into(),
                order: 1,
                title: "Kafe Pesisir".into(),
                location_id: "kafe_pesisir".into(),
                lighting_mood: "warm_indoor".into(),
                time_of_day: "morning".into(),
                ambient_preset: "cafe_soft".into(),
                camera_180_axis_deg: 15.0,
                shot_ids: vec!["shot_03".into(), "shot_04".into()],
                revision: 1,
                updated_at: now.clone(),
                source_revision: None,
            },
        ];
        let mk_shot = |id: &str, sid: &str, ch: &str, skin: &str, cue: Option<&str>| ShotSchema {
            schema_version: FILM_SCHEMA_VERSION,
            id: id.into(),
            scene_id: sid.into(),
            title: id.into(),
            duration_sec: 2.0,
            silence_allowed: cue.is_none(),
            camera: CameraDirectionSchema::default(),
            character_ids: vec![ch.into()],
            prop_ids: vec!["keranjang_anyam".into()],
            character_states: vec![ShotCharacterState {
                character_id: ch.into(),
                skin_preset: skin.into(),
                expression: "smile".into(),
                costume_change_explicit: false,
                carried_prop_ids: vec!["keranjang_anyam".into()],
                facing_deg: 15.0,
                world_pos: [0.0, 0.0, 0.0],
            }],
            motion_ref: None,
            universal_motion: None,
            selected_engines: Vec::new(),
            html_scene_script: None,
            dialogue_cues: cue.map(|c| vec![c.to_string()]).unwrap_or_default(),
            sfx_cues: vec!["sfx_breeze".into()],
            render_cache_hash: None,
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        };
        let shots = vec![
            mk_shot("shot_01", "scene_01", "aria", "casual_blue", Some("dl_01")),
            mk_shot("shot_02", "scene_01", "kai", "coat_navy", Some("dl_02")),
            mk_shot("shot_03", "scene_02", "aria", "casual_blue", None),
            mk_shot("shot_04", "scene_02", "kai", "coat_navy", None),
        ];
        let audio = AudioArrangementSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: "mini_film_01".into(),
            clips: vec![
                AudioClipSpec {
                    id: "clip_dl_01".into(),
                    track: AudioTrackKind::Dialogue,
                    scene_id: Some("scene_01".into()),
                    shot_id: Some("shot_01".into()),
                    character_id: Some("aria".into()),
                    asset_path: "audio/vo_01.wav".into(),
                    words_path: Some("audio/vo_01_words.json".into()),
                    levels_path: Some("audio/vo_01_levels.json".into()),
                    start_sec: 0.1,
                    end_sec: 1.9,
                    in_offset_sec: 0.0,
                    gain_db: 0.0,
                    fade_in_sec: 0.02,
                    fade_out_sec: 0.04,
                    allow_dialogue_overlap: false,
                    volume_keyframes: vec![],
                },
                AudioClipSpec {
                    id: "clip_bgm_01".into(),
                    track: AudioTrackKind::Music,
                    scene_id: None,
                    shot_id: None,
                    character_id: None,
                    asset_path: "audio/bgm.wav".into(),
                    words_path: None,
                    levels_path: None,
                    start_sec: 0.0,
                    end_sec: 8.0,
                    in_offset_sec: 0.0,
                    gain_db: -8.0,
                    fade_in_sec: 0.3,
                    fade_out_sec: 0.5,
                    allow_dialogue_overlap: false,
                    volume_keyframes: vec![],
                },
            ],
            ducking_rules: vec![AudioDuckingRule {
                trigger_track: AudioTrackKind::Dialogue,
                target_track: AudioTrackKind::Music,
                duck_db: -9.0,
                attack_sec: 0.08,
                release_sec: 0.35,
            }],
            revision: 1,
            updated_at: now.clone(),
            source_revision: None,
        };
        let timeline = FilmTimelineSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: "mini_film_01".into(),
            fps: 24,
            video_clips: vec![
                TimelineVideoClip {
                    id: "vc_01".into(),
                    scene_id: "scene_01".into(),
                    shot_id: "shot_01".into(),
                    start_frame: 0,
                    in_frame: 0,
                    out_frame: 48,
                    transition_in: None,
                    locked: false,
                },
                TimelineVideoClip {
                    id: "vc_02".into(),
                    scene_id: "scene_01".into(),
                    shot_id: "shot_02".into(),
                    start_frame: 48,
                    in_frame: 0,
                    out_frame: 48,
                    transition_in: Some(TimelineTransition {
                        kind: TransitionKind::Crossfade,
                        duration_frames: 6,
                    }),
                    locked: false,
                },
                TimelineVideoClip {
                    id: "vc_03".into(),
                    scene_id: "scene_02".into(),
                    shot_id: "shot_03".into(),
                    start_frame: 96,
                    in_frame: 0,
                    out_frame: 48,
                    transition_in: Some(TimelineTransition {
                        kind: TransitionKind::DipToBlack,
                        duration_frames: 8,
                    }),
                    locked: false,
                },
                TimelineVideoClip {
                    id: "vc_04".into(),
                    scene_id: "scene_02".into(),
                    shot_id: "shot_04".into(),
                    start_frame: 144,
                    in_frame: 0,
                    out_frame: 48,
                    transition_in: None,
                    locked: false,
                },
            ],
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
        };
        let render_config = RenderConfigSchema {
            schema_version: FILM_SCHEMA_VERSION,
            project_id: "mini_film_01".into(),
            width: 1920,
            height: 1080,
            fps: 24,
            codec: "h264".into(),
            quality_preset: "standard".into(),
            partial_render_enabled: true,
            loudnorm_lufs: -14.0,
            peak_ceiling_dbtp: -1.0,
            revision: 1,
            updated_at: now,
            source_revision: None,
        };
        LoadedFilmBundle {
            project,
            screenplay,
            bible,
            scenes,
            shots,
            audio,
            timeline,
            render_config,
            bridged_from_legacy: false,
        }
    }

    #[test]
    fn roundtrip_and_cross_reference_validation_pass() {
        let dir = std::env::temp_dir().join("aetheria_fp_roundtrip_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bundle = sample_two_scene_four_shot_bundle();
        save_film_bundle(&dir, &bundle).unwrap();
        let reloaded = load_or_bridge_legacy_film(&dir).unwrap();
        assert_eq!(reloaded.scenes.len(), 2);
        assert_eq!(reloaded.shots.len(), 4);
        assert!(!reloaded.bridged_from_legacy);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_versions_broken_refs_overlap_and_path_traversal() {
        let dir = std::env::temp_dir().join("aetheria_fp_neg_test");
        let _ = std::fs::create_dir_all(&dir).unwrap();

        let mut bad = sample_two_scene_four_shot_bundle();
        bad.project.schema_version = 99;
        bad.shots[0].character_ids.push("ghost_actor".into());
        bad.audio.clips[0].end_sec = bad.audio.clips[0].start_sec;
        bad.timeline.video_clips[0].shot_id = "missing_shot".into();
        let mut second_dl = bad.audio.clips[0].clone();
        second_dl.id = "clip_dl_02".into();
        second_dl.start_sec = 0.2;
        second_dl.end_sec = 1.5;
        bad.audio.clips[0].end_sec = 1.8;
        bad.audio.clips.push(second_dl);

        let errs = validate_film_bundle(&bad, Some(&dir)).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("schemaVersion 99")));
        assert!(errs.iter().any(|e| e.contains("ghost_actor")));
        assert!(errs.iter().any(|e| e.contains("missing_shot")));
        assert!(errs.iter().any(|e| e.contains("Overlap dialog")));

        let escape = resolve_project_doc_path(&dir, "../escape.json").unwrap_err();
        assert!(escape.contains("[PERIKSA]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_film_json_bridges_non_destructively() {
        let dir = std::env::temp_dir().join("aetheria_fp_legacy_bridge_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let legacy_payload = serde_json::json!({
            "title": "Legacy Demo Film",
            "fps": 30,
            "width": 1280,
            "height": 720,
            "scenes": [
                { "id": "s1", "title": "Opening", "durationSec": 3.5 },
                { "id": "s2", "title": "Finale", "durationSec": 4.0 }
            ]
        });
        let legacy_text = serde_json::to_string_pretty(&legacy_payload).unwrap();
        std::fs::write(dir.join("film.json"), &legacy_text).unwrap();

        let bridged = load_or_bridge_legacy_film(&dir).unwrap();
        assert!(bridged.bridged_from_legacy);
        assert_eq!(bridged.scenes.len(), 2);
        assert_eq!(bridged.shots.len(), 2);
        assert!(!dir.join("project.json").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("film.json")).unwrap(),
            legacy_text
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
