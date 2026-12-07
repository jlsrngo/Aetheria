use super::*;
use crate::control_rig::{solve_control_rig_pose, ControlRigPose};
use crate::skeleton::RigProportions;
use glam::Vec3;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn embedded_bundle_matches_individual_recipe_files() {
    let reg = ControlChannels::load_embedded();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/recipes");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read assets/recipes")
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path().extension().and_then(|s| s.to_str()) == Some("json")
                && e.file_name().to_string_lossy().ends_with(".recipe.json")
        })
        .collect();
    files.sort_by_key(|e| e.file_name());
    let cat = RecipeCatalog::load_embedded();
    assert_eq!(
        cat.recipes.len(),
        files.len(),
        "bundle.json out of sync with *.recipe.json files"
    );
    for (idx, entry) in files.iter().enumerate() {
        let raw = std::fs::read_to_string(entry.path()).expect("read recipe file");
        let parsed = RecipeDef::from_json_str(&raw, reg).expect("valid embedded recipe");
        assert_eq!(
            parsed,
            cat.recipes[idx],
            "mismatch for {:?}",
            entry.file_name()
        );
    }
}

#[test]
fn h2a_no_recipe_param_or_channel_literals_in_non_test_recipe_rust() {
    let reg = ControlChannels::load_embedded();
    let cat = RecipeCatalog::load_embedded();
    let srcs = [
        ("recipe.rs", include_str!("recipe.rs")),
        ("recipe_bind.rs", include_str!("recipe_bind.rs")),
        ("intent_feedback.rs", include_str!("intent_feedback.rs")),
        ("intent_inspect.rs", include_str!("intent_inspect.rs")),
    ];
    for (fname, src) in srcs {
        for r in &cat.recipes {
            let needle = format!("\"{}\"", r.id);
            assert!(
                !src.contains(&needle),
                "H2a violated: recipe literal {needle} in {fname}"
            );
            for p in &r.params {
                let pn = format!("\"{}\"", p.name());
                assert!(
                    !src.contains(&pn),
                    "H2a violated: param literal {pn} in {fname}"
                );
            }
        }
        for ch in &reg.channels {
            let cn = format!("\"{}\"", ch.id);
            assert!(
                !src.contains(&cn),
                "H2a violated: channel literal {cn} in {fname}"
            );
        }
    }
}

#[test]
fn h2b_alternative_recipe_catalog_loads_via_from_json_str_and_changes_pose() {
    let reg = ControlChannels::load_embedded();
    let alt_json = r#"{
      "version": 1,
      "recipes": [{
        "version": 1,
        "id": "custom_salute",
        "params": [{ "name": "durationSec", "type": "number", "min": 0.5, "max": 4.0, "default": 1.2 }],
        "duration": { "p": "durationSec" },
        "tracks": [{
          "ch": "armL.raise",
          "keys": [[0.0, 0.0], [{ "p": "durationSec", "mul": 0.5 }, 0.92], [{ "p": "durationSec" }, 0.0]]
        }]
      }]
    }"#;
    let alt_cat = RecipeCatalog::from_json_str(alt_json, reg).expect("load alt catalog");
    assert!(RecipeCatalog::load_embedded()
        .get("custom_salute")
        .is_none());
    let compiled = alt_cat
        .require("custom_salute")
        .unwrap()
        .compile(None, 1.2, 0.0, reg)
        .unwrap()
        .compiled;
    let (rig_pose, _) = compiled.sample_with_meta(reg, 0.6);
    let pose = solve_control_rig_pose(rig_pose, Vec3::ZERO, 0.0, RigProportions::anime_hero(), 1.0);
    let idle = solve_control_rig_pose(
        ControlRigPose::default(),
        Vec3::ZERO,
        0.0,
        RigProportions::anime_hero(),
        1.0,
    );
    assert!(
        pose.local_rot[crate::skeleton::BoneId::UpperArmL.idx()]
            .angle_between(idle.local_rot[crate::skeleton::BoneId::UpperArmL.idx()])
            > 0.5
    );
}

#[test]
fn h2c_rejects_25_plus_hostile_malformed_recipes_without_panic() {
    let reg = ControlChannels::load_embedded();
    let filler = "x".repeat(4200);
    let big_recipe = format!(
        r#"{{"version":1,"id":"too_big","doc":"{filler}","params":[],"duration":1.0,"tracks":[]}}"#
    );
    let many_params: Vec<String> = (0..9)
        .map(|i| format!(r#"{{"name":"p{i}","type":"number","min":0,"max":1,"default":0.5}}"#))
        .collect();
    let params_over = format!(
        r#"{{"version":1,"id":"p_over","params":[{}],"duration":1.0,"tracks":[]}}"#,
        many_params.join(",")
    );
    let many_tracks: Vec<String> = reg
        .channels
        .iter()
        .take(13)
        .map(|c| format!(r#"{{"ch":"{}","keys":[[0,0]]}}"#, c.id))
        .collect();
    let tracks_over = format!(
        r#"{{"version":1,"id":"t_over","params":[],"duration":1.0,"tracks":[{}]}}"#,
        many_tracks.join(",")
    );
    let many_events: Vec<String> = (0..17)
        .map(|i| format!(r#"[{},"handLPose","open"]"#, i as f32 * 0.1))
        .collect();
    let events_over = format!(
        r#"{{"version":1,"id":"e_over","params":[],"duration":3.0,"tracks":[],"events":[{}]}}"#,
        many_events.join(",")
    );

    let hostiles: Vec<(&str, String)> = vec![
        ("oversize_4k", big_recipe),
        ("too_many_params", params_over),
        ("too_many_tracks", tracks_over),
        ("too_many_events", events_over),
        ("wrong_version", r#"{"version":2,"id":"v2","params":[],"duration":1.0,"tracks":[]}"#.into()),
        ("bad_id_dots", r#"{"version":1,"id":"../bad","params":[],"duration":1.0,"tracks":[]}"#.into()),
        ("dup_param", r#"{"version":1,"id":"dp","params":[{"name":"x","type":"number","min":0,"max":1,"default":0},{"name":"x","type":"number","min":0,"max":1,"default":0}],"duration":1.0,"tracks":[]}"#.into()),
        ("inverted_minmax", r#"{"version":1,"id":"inv","params":[{"name":"x","type":"number","min":2,"max":1,"default":1}],"duration":1.0,"tracks":[]}"#.into()),
        ("default_out_of_range", r#"{"version":1,"id":"dor","params":[{"name":"x","type":"number","min":0,"max":1,"default":2}],"duration":1.0,"tracks":[]}"#.into()),
        ("choice_empty_opts", r#"{"version":1,"id":"ceo","params":[{"name":"s","type":"choice","options":[],"default":"a"}],"duration":1.0,"tracks":[]}"#.into()),
        ("choice_bad_default", r#"{"version":1,"id":"cbd","params":[{"name":"s","type":"choice","options":["a","b"],"default":"c"}],"duration":1.0,"tracks":[]}"#.into()),
        ("missing_param_ref", r#"{"version":1,"id":"mpr","params":[],"duration":1.0,"tracks":[{"ch":"armR.raise","keys":[[0,{"p":"missing"}]]}]}"#.into()),
        ("choice_in_numeric_bind", r#"{"version":1,"id":"cnb","params":[{"name":"s","type":"choice","options":["a"],"default":"a"}],"duration":1.0,"tracks":[{"ch":"armR.raise","keys":[[0,{"p":"s","lin":[0,1]}]]}]}"#.into()),
        ("number_in_choice_map", r#"{"version":1,"id":"ncm","params":[{"name":"x","type":"number","min":0,"max":1,"default":0.5}],"duration":1.0,"tracks":[{"ch":{"by":"x","map":{"0":"armR.raise"}}}]}"#.into()),
        ("incomplete_choice_map", r#"{"version":1,"id":"icm","params":[{"name":"s","type":"choice","options":["left","right"],"default":"right"}],"duration":1.0,"tracks":[{"ch":{"by":"s","map":{"right":"armR.raise"}}}]}"#.into()),
        ("extra_choice_map_opt", r#"{"version":1,"id":"ecm","params":[{"name":"s","type":"choice","options":["right"],"default":"right"}],"duration":1.0,"tracks":[{"ch":{"by":"s","map":{"right":"armR.raise","up":"armL.raise"}}}]}"#.into()),
        ("unknown_channel", r#"{"version":1,"id":"uc","params":[],"duration":1.0,"tracks":[{"ch":"armR.fly","keys":[[0,0.5]]}]}"#.into()),
        ("discrete_in_track", r#"{"version":1,"id":"dit","params":[],"duration":1.0,"tracks":[{"ch":"handRPose","keys":[[0,0.5]]}]}"#.into()),
        ("continuous_in_event", r#"{"version":1,"id":"cie","params":[],"duration":1.0,"tracks":[],"events":[[0.1,"armR.raise","open"]]}"#.into()),
        ("nested_recipe_field", r#"{"version":1,"id":"nr","params":[],"duration":1.0,"intent":[{"recipe":"wave"}],"tracks":[]}"#.into()),
        ("expr_like_object", r#"{"version":1,"id":"ex","params":[{"name":"x","type":"number","min":0,"max":1,"default":0.5}],"duration":1.0,"tracks":[{"ch":"armR.raise","keys":[[0,{"op":"+","a":"x","b":1}]]}]}"#.into()),
        ("mixed_lin_and_mul", r#"{"version":1,"id":"mlm","params":[{"name":"x","type":"number","min":0,"max":1,"default":0.5}],"duration":1.0,"tracks":[{"ch":"armR.raise","keys":[[0,{"p":"x","lin":[0,1],"mul":2}]]}]}"#.into()),
        ("nested_binding_in_mul", r#"{"version":1,"id":"nbm","params":[{"name":"x","type":"number","min":0,"max":1,"default":0.5}],"duration":1.0,"tracks":[{"ch":"armR.raise","keys":[[0,{"p":"x","mul":{"p":"x"}}]]}]}"#.into()),
        ("follow_cycle", r#"{"version":1,"id":"fc","params":[],"duration":1.0,"tracks":[{"ch":"armR.raise","follow":{"of":"armR.out","gain":1}},{"ch":"armR.out","follow":{"of":"armR.raise","gain":1}}]}"#.into()),
        ("non_monotonic_keys", r#"{"version":1,"id":"nmk","params":[],"duration":2.0,"tracks":[{"ch":"armR.raise","keys":[[1.0,0.5],[0.5,0.2]]}]}"#.into()),
        ("bad_event_tuple_len", r#"{"version":1,"id":"bet","params":[],"duration":1.0,"tracks":[],"events":[[0.2,"handRPose"]]}"#.into()),
    ];
    assert!(hostiles.len() >= 25);
    let mut rejected = 0usize;
    for (label, raw) in &hostiles {
        let res = RecipeDef::from_json_str(raw, reg);
        assert!(
            res.is_err(),
            "hostile case '{label}' was expected to fail validation!"
        );
        rejected += 1;
    }
    assert_eq!(rejected, hostiles.len());
}

#[test]
fn h7_recipe_compilation_is_deterministic_duration_clamped_and_time_invariant() {
    let reg = ControlChannels::load_embedded();
    let cat = RecipeCatalog::load_embedded();
    let r = cat.require("wave").unwrap();
    let out1 = r.compile(None, 2.5, 0.0, reg).unwrap();
    let out2 = r.compile(None, 2.5, 0.0, reg).unwrap();
    assert_eq!(out1.compiled.doc, out2.compiled.doc);
    assert!((out1.compiled.doc.duration - 2.5).abs() < 1e-5);
    assert!(out1.warnings.is_empty());

    // Short beat triggers numbered warning and clamps without expanding beat
    let short_out = r.compile(None, 0.3, 0.0, reg).unwrap();
    assert!((short_out.compiled.doc.duration - 0.8).abs() < 1e-5);
    assert!(!short_out.warnings.is_empty() && short_out.warnings[0].contains("[PERIKSA"));

    // Groups check
    let groups: BTreeSet<String> = touched_channel_groups(&out1.compiled, reg);
    assert!(groups.contains("armR"));
    assert!(groups.contains("handRPose"));

    // Time-shift invariance: compile with 2.0s duration, sample at local t vs shifted beat t-s
    let c = r.compile(None, 2.0, 0.0, reg).unwrap().compiled;
    let s = 3.25f32;
    for k in 0..10 {
        let lt = k as f32 * 0.2;
        let t_global = s + lt;
        let (p0, _) = c.sample_with_meta(reg, lt);
        let (p1, _) = c.sample_with_meta(reg, t_global - s);
        let sk0 = solve_control_rig_pose(p0, Vec3::ZERO, 0.0, RigProportions::anime_hero(), 1.0);
        let sk1 = solve_control_rig_pose(p1, Vec3::ZERO, 0.0, RigProportions::anime_hero(), 1.0);
        for bi in 0..crate::skeleton::BONE_COUNT {
            assert!(sk0.local_rot[bi].angle_between(sk1.local_rot[bi]) <= 1e-5);
        }
    }
}

#[test]
fn m2_beat_intent_conflict_priority_channel_clip_and_joy_dance_richness() {
    use crate::scene::RigScene;
    use crate::schema::RigFilmSpec;
    use crate::skeleton::{BoneId, WorldSkeleton};
    use std::collections::HashMap;

    // 1. Same-group conflict in one beat -> [PERIKSA] naming group + both recipes
    let conflict_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{
            "t": [0.0, 2.0],
            "actor": "hero",
            "intent": [{ "recipe": "nod" }, { "recipe": "shake_head" }]
        }]
    }))
    .unwrap();
    let err = conflict_spec.validate().unwrap_err();
    assert!(
        err.contains("[PERIKSA]")
            && err.contains("head")
            && err.contains("nod")
            && err.contains("shake_head"),
        "got {err}"
    );

    // 2. Early-return replace conflict -> [PERIKSA]
    let early_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{
            "id": "hero", "preset": "aria",
            "controlRigKeys": [{ "t": 0.0, "crouch": 0.1 }]
        }],
        "timeline": [{ "t": [0.0, 2.0], "actor": "hero", "intent": [{ "recipe": "wave" }] }]
    }))
    .unwrap();
    let err_early = early_spec.validate().unwrap_err();
    assert!(
        err_early.contains("[PERIKSA]") && err_early.contains("controlRigKeys"),
        "got {err_early}"
    );

    // 3. Beat intent overrides actor-level overlay on shared armR group while preserving torso crouch
    let prio_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{
            "id": "hero", "preset": "aria",
            "inlineChannelMotion": {
                "version": 1, "id": "actor_ov", "duration": 2.0, "layerMode": "overlay",
                "tracks": [
                    { "ch": "crouch", "keys": [[0.0, 0.5], [2.0, 0.5]] },
                    { "ch": "armR.raise", "keys": [[0.0, 0.05], [2.0, 0.05]] }
                ]
            }
        }],
        "timeline": [{
            "t": [0.0, 2.0],
            "actor": "hero",
            "intent": [{ "recipe": "wave", "params": { "side": "right", "intensity": 0.9 } }]
        }]
    }))
    .unwrap();
    let scene = RigScene::new(prio_spec, None).expect("priority scene");
    let pmap = HashMap::new();
    let props = scene.actor_props(&scene.spec.actors[0]);
    let (_, pose) = scene.eval_actor_pose_public(&scene.spec.actors[0], &pmap, 1.0);
    let skel = WorldSkeleton::solve(&pose, props, scene.spec.actors[0].scale);
    assert!(
        skel.bone_pos(BoneId::HandR).y > skel.bone_pos(BoneId::Head).y,
        "beat intent must win over actor armR"
    );
    assert!(
        pose.pelvis_offset.y < -0.08,
        "actor overlay crouch must remain active"
    );

    // 4. timeline[].motionClip accepts *.channel.json
    let tmp = std::env::temp_dir().join("p23_m2_channel_clip_test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("hop.channel.json"),
        r#"{
        "version": 1, "id": "hop", "duration": 1.5,
        "tracks": [{ "ch": "jumpHeight", "keys": [[0.0, 0.0], [0.75, 0.5], [1.5, 0.0]] }]
    }"#,
    )
    .unwrap();
    let clip_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{ "t": [0.0, 1.5], "actor": "hero", "motionClip": "hop.channel.json" }]
    }))
    .unwrap();
    let clip_scene = RigScene::new(clip_spec, Some(tmp.clone())).expect("channel.json motionClip");
    let (_, hop_pose) = clip_scene.eval_actor_pose_public(&clip_scene.spec.actors[0], &pmap, 0.75);
    assert!(hop_pose.root_pos.y > 0.35);
    let _ = std::fs::remove_dir_all(&tmp);

    // 5. H7 joy_dance recipe richness & oscillating tracks check
    let joy_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{ "t": [0.0, 6.0], "actor": "hero", "intent": [{ "recipe": "joy_dance" }] }]
    }))
    .unwrap();
    let joy_scene = RigScene::new(joy_spec, None).expect("joy_dance scene");
    let jp = joy_scene.actor_props(&joy_scene.spec.actors[0]);
    let mut path_m = 0.0f32;
    let mut prev: Option<[glam::Vec3; 5]> = None;
    let effs = [
        BoneId::Head,
        BoneId::HandL,
        BoneId::HandR,
        BoneId::FootL,
        BoneId::FootR,
    ];
    for f in 0..=180 {
        let t = f as f32 / 30.0;
        let (_, p) = joy_scene.eval_actor_pose_public(&joy_scene.spec.actors[0], &pmap, t);
        let sk = WorldSkeleton::solve(&p, jp, joy_scene.spec.actors[0].scale);
        let cur = effs.map(|b| sk.bone_pos(b));
        if let Some(pr) = prev {
            for i in 0..5 {
                path_m += cur[i].distance(pr[i]);
            }
        }
        prev = Some(cur);
    }
    let joy_def = RecipeCatalog::load_embedded().require("joy_dance").unwrap();
    let osc_count = joy_def
        .tracks
        .iter()
        .filter(|tr| !tr.osc.is_empty())
        .count();
    let recipe_bytes = include_str!("../assets/recipes/joy_dance.recipe.json").len();
    println!("H7_JOY_DANCE_REPORT: recipe_bytes={recipe_bytes}, osc_tracks={osc_count}, path_6s_m={path_m:.3}");
    assert!(osc_count >= 5);
    assert!(
        path_m >= 12.0,
        "joy_dance trajectory {path_m:.3}m should match/exceed 856c8ee richness"
    );
}
