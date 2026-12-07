//! Full 14-point Final Definition of Done (§10) end-to-end integration test
//! across project scaffolding, Asset Bible continuity, 4-track audio & lip-sync,
//! timeline undo/redo/checkpoint, partial shot render cache, and 4-level film QC.

use std::collections::HashMap;
use std::path::Path;

use aetheria_engine::provider::cloud_manager::{
    select_film_phase_pool_policy, FilmProductionPhase, ModelPoolMode,
};
use aetheria_engine::studio::film_continuity::{
    check_film_continuity, enforce_bible_references_for_generation,
    scaffold_film_project_from_story, ScaffoldSceneInput, ScaffoldShotInput,
};
use aetheria_engine::studio::film_project::schema::{
    AudioClipSpec, AudioTrackKind, CharacterBibleEntry, FilmRenderMode, PropBibleEntry,
    TimelineTransition, TransitionKind,
};
use aetheria_engine::studio::film_project::{load_or_bridge_legacy_film, save_film_bundle};
use aetheria_engine::studio::film_qc::{evaluate_film_qc, RenderedShotVisualSample};
use aetheria_engine::studio::film_timeline_ops::{
    reorder_shot, set_transition, trim_shot, FilmTimelineHistory,
};
use aetheria_engine::studio::render_cache::{plan_partial_film_render, write_shot_cache_artifact};

fn write_clean_wav(path: &Path, amp: f64, sr: u32, dur_sec: f64) {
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
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        let v = (amp
            * (2.0 * std::f64::consts::PI * 330.0 * (i as f64) / f64::from(sr)).sin()
            * 32767.0)
            .clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

#[test]
fn final_project_vision_end_to_end_mini_film_workflow() {
    let ws = std::env::temp_dir().join("aetheria_final_project_e2e_ws");
    let proj = ws.join("projects").join("dermaga_mini");
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(proj.join("assets").join("refs")).unwrap();

    // §4 Dual pool routing: creative ideation uses DirectResponse; commit uses ToolCalling
    assert_eq!(
        select_film_phase_pool_policy(FilmProductionPhase::Ideation, false).preferred_mode,
        ModelPoolMode::DirectResponse
    );
    assert_eq!(
        select_film_phase_pool_policy(FilmProductionPhase::PreProdCommit, false).preferred_mode,
        ModelPoolMode::ToolCalling
    );

    // §3A-§3C Scaffold 2 scenes x 2 shots with consistent 2-character Bible + prop
    let chars = vec![
        CharacterBibleEntry {
            id: "aria".into(),
            name: "Aria".into(),
            rig_ref: Some("assets/rigs/aria.json".into()),
            skin_preset: "casual_blue".into(),
            expressions: vec!["neutral".into(), "smile".into()],
            voice_id: Some("aria_v1".into()),
            voice_style: Some("warm".into()),
            reference_images: vec!["assets/refs/aria_sheet.png".into()],
        },
        CharacterBibleEntry {
            id: "kai".into(),
            name: "Kai".into(),
            rig_ref: Some("assets/rigs/kai.json".into()),
            skin_preset: "coat_navy".into(),
            expressions: vec!["neutral".into()],
            voice_id: Some("kai_v1".into()),
            voice_style: Some("calm".into()),
            reference_images: vec!["assets/refs/kai_sheet.png".into()],
        },
    ];
    let props = vec![PropBibleEntry {
        id: "keranjang".into(),
        name: "Keranjang Anyam".into(),
        asset_ref: None,
        reference_images: vec![],
    }];
    let scenes_in = vec![
        ScaffoldSceneInput {
            id: "scene_01".into(),
            title: "Dermaga".into(),
            location_id: "dermaga".into(),
            location_name: "Dermaga".into(),
            lighting_mood: "golden_hour".into(),
            time_of_day: "morning".into(),
            ambient_preset: "harbor_wind".into(),
            camera_180_axis_deg: 20.0,
            shots: vec![
                ScaffoldShotInput {
                    id: "shot_01".into(),
                    title: "Opening Aria".into(),
                    duration_sec: 2.5,
                    character_ids: vec!["aria".into()],
                    prop_ids: vec!["keranjang".into()],
                    framing: "MS".into(),
                    movement: "dolly_in".into(),
                    camera_axis_deg: 25.0,
                },
                ScaffoldShotInput {
                    id: "shot_02".into(),
                    title: "Kai Replies".into(),
                    duration_sec: 2.5,
                    character_ids: vec!["kai".into()],
                    prop_ids: vec!["keranjang".into()],
                    framing: "MCU".into(),
                    movement: "static".into(),
                    camera_axis_deg: 30.0,
                },
            ],
        },
        ScaffoldSceneInput {
            id: "scene_02".into(),
            title: "Berjalan Pergi".into(),
            location_id: "dermaga".into(),
            location_name: "Dermaga".into(),
            lighting_mood: "golden_hour".into(),
            time_of_day: "morning".into(),
            ambient_preset: "harbor_wind".into(),
            camera_180_axis_deg: 20.0,
            shots: vec![
                ScaffoldShotInput {
                    id: "shot_03".into(),
                    title: "Walk Together".into(),
                    duration_sec: 3.0,
                    character_ids: vec!["aria".into(), "kai".into()],
                    prop_ids: vec!["keranjang".into()],
                    framing: "WS".into(),
                    movement: "track".into(),
                    camera_axis_deg: 18.0,
                },
                ScaffoldShotInput {
                    id: "shot_04".into(),
                    title: "Final Lookback".into(),
                    duration_sec: 2.0,
                    character_ids: vec!["aria".into()],
                    prop_ids: vec!["keranjang".into()],
                    framing: "CU".into(),
                    movement: "static".into(),
                    camera_axis_deg: 22.0,
                },
            ],
        },
    ];

    let mut bundle = scaffold_film_project_from_story(
        &ws,
        &proj,
        "dermaga_mini",
        "Angin Dermaga",
        "Dua sahabat bersiap berangkat pagi.",
        "Slice of Life",
        "Warm",
        "anime",
        chars,
        props,
        scenes_in,
    )
    .unwrap();

    // Auto-inject Bible visual reference sheets
    assert_eq!(
        enforce_bible_references_for_generation(&bundle.bible, "aria", vec![]),
        vec!["assets/refs/aria_sheet.png".to_string()]
    );

    // §3E Attach 4-track audio arrangement + levels.json lip-sync
    write_clean_wav(&proj.join("audio/vo_01.wav"), 0.45, 24000, 1.8);
    write_clean_wav(&proj.join("audio/bgm.wav"), 0.20, 24000, 10.0);
    write_clean_wav(&proj.join("audio/amb.wav"), 0.12, 24000, 10.0);
    write_clean_wav(&proj.join("audio/sfx.wav"), 0.35, 24000, 0.4);
    std::fs::write(
        proj.join("audio/vo_01_levels.json"),
        serde_json::json!({ "levels": [0.05, 0.32, 0.44, 0.12] }).to_string(),
    )
    .unwrap();
    bundle.audio.clips = vec![
        AudioClipSpec {
            id: "dl_aria_01".into(),
            track: AudioTrackKind::Dialogue,
            scene_id: Some("scene_01".into()),
            shot_id: Some("shot_01".into()),
            character_id: Some("aria".into()),
            asset_path: "audio/vo_01.wav".into(),
            words_path: None,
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
            id: "music_main".into(),
            track: AudioTrackKind::Music,
            scene_id: None,
            shot_id: None,
            character_id: None,
            asset_path: "audio/bgm.wav".into(),
            words_path: None,
            levels_path: None,
            start_sec: 0.0,
            end_sec: 10.0,
            in_offset_sec: 0.0,
            gain_db: -6.0,
            fade_in_sec: 0.2,
            fade_out_sec: 0.5,
            allow_dialogue_overlap: false,
            volume_keyframes: vec![],
        },
        AudioClipSpec {
            id: "amb_harbor".into(),
            track: AudioTrackKind::Ambient,
            scene_id: Some("scene_01".into()),
            shot_id: None,
            character_id: None,
            asset_path: "audio/amb.wav".into(),
            words_path: None,
            levels_path: None,
            start_sec: 0.0,
            end_sec: 10.0,
            in_offset_sec: 0.0,
            gain_db: -10.0,
            fade_in_sec: 0.2,
            fade_out_sec: 0.2,
            allow_dialogue_overlap: false,
            volume_keyframes: vec![],
        },
        AudioClipSpec {
            id: "sfx_breeze".into(),
            track: AudioTrackKind::Sfx,
            scene_id: Some("scene_01".into()),
            shot_id: Some("shot_01".into()),
            character_id: None,
            asset_path: "audio/sfx.wav".into(),
            words_path: None,
            levels_path: None,
            start_sec: 0.3,
            end_sec: 0.7,
            in_offset_sec: 0.0,
            gain_db: -3.0,
            fade_in_sec: 0.0,
            fade_out_sec: 0.05,
            allow_dialogue_overlap: false,
            volume_keyframes: vec![],
        },
    ];
    save_film_bundle(&proj, &bundle).unwrap();

    // §3F Non-destructive timeline edit + undo/redo + transition
    let mut hist = FilmTimelineHistory::default();
    hist.save_checkpoint("before_edit", "Baseline", &bundle);
    reorder_shot(&mut bundle, &mut hist, "vc_1_2", 0).unwrap();
    assert_eq!(bundle.timeline.video_clips[0].shot_id, "shot_02");
    assert!(hist.undo(&mut bundle));
    assert_eq!(bundle.timeline.video_clips[0].shot_id, "shot_01");
    set_transition(
        &mut bundle,
        &mut hist,
        "vc_1_2",
        Some(TimelineTransition {
            kind: TransitionKind::Crossfade,
            duration_frames: 6,
        }),
    )
    .unwrap();
    trim_shot(&mut bundle, &mut hist, "vc_2_1", 0, 72).unwrap();
    save_film_bundle(&proj, &bundle).unwrap();

    // §3H Partial render cache hit vs single-shot invalidation
    let plan1 =
        plan_partial_film_render(&proj, &bundle, FilmRenderMode::FullFilm, None, None).unwrap();
    assert_eq!(plan1.rendered_shots_needed, 4);
    for item in &plan1.items {
        write_shot_cache_artifact(&proj, &item.shot_id, &item.content_hash, b"RENDER_OK").unwrap();
    }
    // User revises only shot_02 ("change expression") -> only 1 shot invalidated!
    bundle.shots[1].character_states[0].expression = "happy".into();
    save_film_bundle(&proj, &bundle).unwrap();
    let plan2 =
        plan_partial_film_render(&proj, &bundle, FilmRenderMode::FullFilm, None, None).unwrap();
    assert_eq!(plan2.cache_hits, 3);
    assert_eq!(plan2.rendered_shots_needed, 1);
    assert_eq!(
        plan2
            .items
            .iter()
            .find(|i| i.shot_id == "shot_02")
            .unwrap()
            .needs_render,
        true
    );

    // §6 + §7 Reload from disk, continuity & 4-level film QC pass
    let reloaded = load_or_bridge_legacy_film(&proj).unwrap();
    assert!(check_film_continuity(&reloaded).passed);
    let mut vis = HashMap::new();
    for sh in &reloaded.shots {
        vis.insert(
            sh.id.clone(),
            RenderedShotVisualSample {
                mean_luma: 0.48,
                frame_delta_luma: 0.05,
            },
        );
    }
    let qc = evaluate_film_qc(&proj, &reloaded, Some(&vis), 3);
    assert!(
        qc.passed,
        "expected clean 4-level film QC pass, got {:?}",
        qc.defects
    );

    let _ = std::fs::remove_dir_all(&ws);
}

#[tokio::test]
async fn http_film_project_and_timeline_op_roundtrip_and_isolation_checks() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let ws = std::env::temp_dir().join("aetheria_fp_http_e2e_ws");
    let proj = ws.join("projects").join("http_demo");
    let legacy = ws.join("projects").join("legacy_demo");
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&legacy).unwrap();

    let scenes_in = vec![ScaffoldSceneInput {
        id: "scene_01".into(),
        title: "Opening".into(),
        location_id: "loc_1".into(),
        location_name: "Harbor".into(),
        lighting_mood: "day".into(),
        time_of_day: "morning".into(),
        ambient_preset: "wind".into(),
        camera_180_axis_deg: 10.0,
        shots: vec![
            ScaffoldShotInput {
                id: "shot_01".into(),
                title: "S1".into(),
                duration_sec: 2.0,
                character_ids: vec![],
                prop_ids: vec![],
                framing: "WS".into(),
                movement: "static".into(),
                camera_axis_deg: 15.0,
            },
            ScaffoldShotInput {
                id: "shot_02".into(),
                title: "S2".into(),
                duration_sec: 2.0,
                character_ids: vec![],
                prop_ids: vec![],
                framing: "CU".into(),
                movement: "static".into(),
                camera_axis_deg: 20.0,
            },
        ],
    }];
    scaffold_film_project_from_story(
        &ws,
        &proj,
        "http_demo",
        "HTTP Demo",
        "Premis singkat",
        "Drama",
        "Warm",
        "anime",
        vec![],
        vec![],
        scenes_in,
    )
    .unwrap();

    std::fs::write(
        legacy.join("film.json"),
        r#"{ "title": "Legacy", "fps": 30, "scenes": [{ "id": "s1", "durationSec": 2.0 }] }"#,
    )
    .unwrap();

    let app = aetheria_engine::studio::router();
    let dir_str = proj.to_string_lossy().replace('\\', "/");

    let get_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/studio/film-project?directory={dir_str}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);
    let get_bytes = axum::body::to_bytes(get_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let get_json: serde_json::Value = serde_json::from_slice(&get_bytes).unwrap();
    assert_eq!(get_json["success"], true);
    assert_eq!(get_json["bundle"]["shots"].as_array().unwrap().len(), 2);

    let op_body = serde_json::json!({
        "op": "reorder_shot",
        "clipId": "vc_1_2",
        "targetIndex": 0
    });
    let post_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/studio/film-project/timeline/op?directory={dir_str}"
                ))
                .header("content-type", "application/json")
                .body(Body::from(op_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(post_resp.status(), StatusCode::OK);
    let post_bytes = axum::body::to_bytes(post_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let post_json: serde_json::Value = serde_json::from_slice(&post_bytes).unwrap();
    assert_eq!(post_json["timeline"]["videoClips"][0]["shotId"], "shot_02");

    // Legacy folder returns 409 Conflict when trying structured timeline mutation without scaffolding
    let legacy_str = legacy.to_string_lossy().replace('\\', "/");
    let conflict_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/studio/film-project/timeline/op?directory={legacy_str}"
                ))
                .header("content-type", "application/json")
                .body(Body::from(op_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);

    let _ = std::fs::remove_dir_all(&ws);
}
