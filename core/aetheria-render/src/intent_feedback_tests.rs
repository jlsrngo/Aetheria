use super::*;
use crate::channel_motion::ChannelMotionDoc;
use crate::qa_channels::evaluate_channel_qa;
use crate::recipe::RecipeCatalog;
use crate::scene::RigScene;
use serde_json::{json, Value};

#[test]
fn h8a_struct_key_sync_and_25_plus_typos_across_7_structs_with_top1_did_you_mean() {
    let tables = SchemaKeyTables::build();
    // Verify SchemaKeyTables stays dynamically synchronized with serialized structs (no separate manual table)
    let beat_obj = serde_json::to_value(TimelineBeat::default()).unwrap();
    for k in beat_obj.as_object().unwrap().keys() {
        assert!(
            tables.timeline_beat.contains(k),
            "missing TimelineBeat key {k}"
        );
        assert!(
            tables.timeline_beat.contains(&snake_to_camel(k)),
            "missing camel TimelineBeat key {k}"
        );
    }
    let actor_obj = serde_json::to_value(ActorSpec::default()).unwrap();
    for k in actor_obj.as_object().unwrap().keys() {
        assert!(tables.actor.contains(k));
    }

    // Inject >= 28 typos (edit dist <= 2) across 9 distinct structs
    let bad_doc = json!({
        "versoin": 1,
        "widht": 720,
        "heigth": 1280,
        "renderProfle": "npr_v2",
        "stage": {
            "presett": "studio_putih",
            "skyTp": "#112233",
            "props": [{ "id": "box", "kind": "box", "pas": [0,0,0], "seatHeigth": 0.6 }]
        },
        "actors": [{
            "id": "hero",
            "presett": "aria",
            "startPso": [0,0,0],
            "scal": 1.0,
            "styleOverride": { "glases": true, "hairStyl": "bob" },
            "controlRigKeys": [{
                "t": 0.0,
                "crouhc": 0.1,
                "headYaww": 5.0,
                "armR": { "raize": 0.2, "bned": 0.1 },
                "legL": { "liftt": 0.0, "forwrd": 0.0 }
            }],
            "inlineChannelMotion": {
                "version": 1, "id": "m", "duraton": 1.5, "layerMde": "overlay",
                "tracks": [{ "ch": "headPitch", "keyss": [[0, 0]] }]
            }
        }],
        "timeline": [{
            "t": [0.0, 2.0], "actor": "hero", "baes": "idle", "yawTO": 90.0,
            "focsuTarget": "box", "reachPrp": "box", "handLPso": "open",
            "intent": [{ "recpie": "wave", "startSec": 0.0 }]
        }],
        "camera": [{ "t": [0.0, 2.0], "mde": "static", "angDeg": 10.0, "diist": 2.4 }]
    });

    // Pairs (typo_path, expected_top1_fix) for 28 injected typos across 10 structs
    let expected: &[(&str, &str)] = &[
        ("/versoin", "version"),
        ("/widht", "width"),
        ("/heigth", "height"),
        ("/renderProfle", "renderProfile"),
        ("/stage/presett", "preset"),
        ("/stage/skyTp", "skyTop"),
        ("/stage/props/0/pas", "pos"),
        ("/stage/props/0/seatHeigth", "seatHeight"),
        ("/actors/0/presett", "preset"),
        ("/actors/0/startPso", "startPos"),
        ("/actors/0/scal", "scale"),
        ("/actors/0/styleOverride/glases", "glasses"),
        ("/actors/0/styleOverride/hairStyl", "hairStyle"),
        ("/actors/0/controlRigKeys/0/crouhc", "crouch"),
        ("/actors/0/controlRigKeys/0/headYaww", "headYaw"),
        ("/actors/0/controlRigKeys/0/armR/raize", "raise"),
        ("/actors/0/controlRigKeys/0/armR/bned", "bend"),
        ("/actors/0/controlRigKeys/0/legL/liftt", "lift"),
        ("/actors/0/controlRigKeys/0/legL/forwrd", "forward"),
        ("/actors/0/inlineChannelMotion/duraton", "duration"),
        ("/actors/0/inlineChannelMotion/layerMde", "layerMode"),
        ("/actors/0/inlineChannelMotion/tracks/0/keyss", "keys"),
        ("/timeline/0/baes", "base"),
        ("/timeline/0/yawTO", "yawTo"),
        ("/timeline/0/focsuTarget", "focusTarget"),
        ("/timeline/0/reachPrp", "reachProp"),
        ("/timeline/0/intent/0/recpie", "recipe"),
        ("/camera/0/mde", "mode"),
    ];
    let rep = inspect_rig_film_raw(&bad_doc);
    let mut reported_all = 0usize;
    let mut top1_hits = 0usize;
    for &(path, want) in expected {
        if let Some(found) = rep.unknown_keys.iter().find(|u| u.path == path) {
            reported_all += 1;
            if found.candidates.first().map(String::as_str) == Some(want) {
                top1_hits += 1;
            }
        }
    }
    assert_eq!(
        reported_all,
        expected.len(),
        "H8a requires 100% of unknown keys reported with path"
    );
    let top1_pct = (top1_hits as f32 / expected.len() as f32) * 100.0;
    println!(
        "H8a_REPORT: reported={reported_all}/{}, top1_didYouMean={top1_hits}/{} ({top1_pct:.1}%)",
        expected.len(),
        expected.len()
    );
    assert!(top1_pct >= 90.0, "didYouMean top-1 {top1_pct:.1}% < 90%");
}

#[test]
fn h8b_identity_typos_across_6_categories_never_silently_fold_and_suggest_candidates() {
    // >= 20 identity cases across: character, slot, prop, clipId, recipe, channel (incl. case mismatches)
    let docs_and_codes: Vec<(&str, Value)> = vec![
        // 4 character presets
        (
            "UNKNOWN_CHARACTER",
            json!({ "actors": [{ "id": "h", "preset": "Aria" }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHARACTER",
            json!({ "actors": [{ "id": "h", "preset": "aira" }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHARACTER",
            json!({ "actors": [{ "id": "h", "preset": "Sroa" }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHARACTER",
            json!({ "actors": [{ "id": "h", "preset": "kaito_x" }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        // 3 palette slots
        (
            "UNKNOWN_SLOT",
            json!({ "actors": [{ "id": "h", "preset": "aria", "styleOverride": { "palette": { "Hair": "#111111" } } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_SLOT",
            json!({ "actors": [{ "id": "h", "preset": "aria", "styleOverride": { "palette": { "shrit": "#111111" } } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_SLOT",
            json!({ "actors": [{ "id": "h", "preset": "aria", "styleOverride": { "palette": { "shoess": "#111111" } } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        // 4 prop refs (focusTarget, targetProp, reachProp, case mismatch)
        (
            "UNKNOWN_ID",
            json!({ "stage": { "props": [{ "id": "box", "kind": "box" }] }, "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "focusTarget": "Box" }] }),
        ),
        (
            "UNKNOWN_ID",
            json!({ "stage": { "props": [{ "id": "crate", "kind": "box" }] }, "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "reachProp": "crat" }] }),
        ),
        (
            "UNKNOWN_ID",
            json!({ "stage": { "props": [{ "id": "bench", "kind": "park_bench" }] }, "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "targetProp": "bnch" }] }),
        ),
        (
            "UNKNOWN_ID",
            json!({ "stage": { "props": [{ "id": "lamp", "kind": "box" }] }, "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "focusTarget": "lmpp" }] }),
        ),
        // 3 clipIds
        (
            "UNKNOWN_ID",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "clipId": "Walk_Forward" }] }),
        ),
        (
            "UNKNOWN_ID",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "clipId": "idlee" }] }),
        ),
        (
            "UNKNOWN_ID",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "clipId": "bogus_clip" }] }),
        ),
        // 3 recipes
        (
            "UNKNOWN_RECIPE",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "intent": [{ "recipe": "Wave" }] }] }),
        ),
        (
            "UNKNOWN_RECIPE",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "intent": [{ "recipe": "chrre" }] }] }),
        ),
        (
            "UNKNOWN_RECIPE",
            json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "intent": [{ "recipe": "joyDance" }] }] }),
        ),
        // 4 channels
        (
            "UNKNOWN_CHANNEL",
            json!({ "actors": [{ "id": "h", "preset": "aria", "inlineChannelMotion": { "version": 1, "id": "m", "duration": 1.0, "tracks": [{ "ch": "ArmR.raise", "keys": [[0,0]] }] } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHANNEL",
            json!({ "actors": [{ "id": "h", "preset": "aria", "inlineChannelMotion": { "version": 1, "id": "m", "duration": 1.0, "tracks": [{ "ch": "armR.raize", "keys": [[0,0]] }] } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHANNEL",
            json!({ "actors": [{ "id": "h", "preset": "aria", "inlineChannelMotion": { "version": 1, "id": "m", "duration": 1.0, "tracks": [{ "ch": "hedYaw", "keys": [[0,0]] }] } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
        (
            "UNKNOWN_CHANNEL",
            json!({ "actors": [{ "id": "h", "preset": "aria", "inlineChannelMotion": { "version": 1, "id": "m", "duration": 1.0, "tracks": [{ "ch": "crouc", "keys": [[0,0]] }] } }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        ),
    ];
    assert!(docs_and_codes.len() >= 20);
    for (i, (code, doc)) in docs_and_codes.iter().enumerate() {
        let rep = inspect_rig_film_raw(doc);
        assert!(
            rep.normalized.is_empty(),
            "case {i} must NEVER silently normalize an identity!"
        );
        let hit = rep
            .suggestions
            .iter()
            .find(|s| s.code == *code)
            .unwrap_or_else(|| panic!("case {i} missing code {code}; got {:?}", rep.suggestions));
        assert!(
            hit.message.contains("[PERIKSA]"),
            "case {i} must emit [PERIKSA]"
        );
    }
}

#[test]
fn h8c_and_h8d_normalization_reports_without_mutating_file_and_patch_fixes_doc() {
    let tmp = std::env::temp_dir().join("p23_h8c_immut.json");
    let raw = r#"{
      "fps": "30",
      "actors": [{ "id": "hero", "preset": "aria" }],
      "timeline": [{
        "t": [0.0, 2.0],
        "actor": "hero",
        "ease": "In_Out_Cubic",
        "handLPose": "OPEN",
        "reachHand": "Right",
        "intent": [{ "recipe": "wave", "params": { "side": "Left", "intensity": "0.7" } }]
      }]
    }"#;
    std::fs::write(&tmp, raw).unwrap();
    let before = std::fs::read(&tmp).unwrap();
    let val: Value = serde_json::from_str(raw).unwrap();
    let rep = inspect_rig_film_raw(&val);
    let after = std::fs::read(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(before, after, "engine must never modify input files");
    assert!(
        rep.normalized.len() >= 5,
        "expected >= 5 normalized entries, got {:?}",
        rep.normalized
    );

    let spec: RigFilmSpec =
        serde_json::from_value(rep.normalized_doc).expect("normalized doc parses");
    spec.validate().expect("normalized doc validates cleanly");
}

#[test]
fn h9_proxy_40_plus_mutants_across_9_classes_repair_via_rfc6902_and_track_no_patch_class() {
    let reg = ControlChannels::load_embedded();
    let cat = RecipeCatalog::load_embedded();

    // 45 repairable mutants across 9 distinct classes (5 per class):
    let mut repairables: Vec<(&str, Value)> = Vec::new();
    // 1. Vocab casing / param string (5)
    for (r, p) in [
        ("wave", json!({"side":"Right"})),
        ("wave", json!({"side":"LEFT","intensity":"0.8"})),
        ("happy_bounce", json!({"side":"Both"})),
        ("cheer", json!({"intensity":"0.8"})),
        ("shrug", json!({"intensity":"0.6"})),
    ] {
        repairables.push(("vocab_casing", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","ease":"In_Out_Cubic","handLPose":"OPEN","intent":[{"recipe":r,"params":p}]}] })));
    }
    // 2. Struct key typo (5)
    for (bad, val) in [
        ("yawTO", json!(45.0)),
        ("moveTO", json!([0.0, 0.0, 1.0])),
        ("focsuTarget", json!("box")),
        ("handLPso", json!("open")),
        ("easee", json!("in_out_cubic")),
    ] {
        repairables.push(("struct_key_typo", json!({ "stage":{"props":[{"id":"box","kind":"box"}]},"actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero", bad: val, "intent":[{"recipe":"wave"}]}] })));
    }
    // 3. Recipe / channel / prop / preset typo (5)
    repairables.push(("id_typo", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"wve"}]}] })));
    repairables.push(("id_typo", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"nood"}]}] })));
    repairables.push(("id_typo", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"shrg"}]}] })));
    repairables.push(("id_typo", json!({ "stage":{"props":[{"id":"box","kind":"box"}]},"actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","focusTarget":"bux","reachProp":"box","reachHand":"right"}] })));
    repairables.push(("id_typo", json!({ "actors":[{"id":"hero","preset":"Aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"cheer"}]}] })));
    // 4. Out-of-range numeric parameter/field (5)
    for (r, p, v) in [
        ("wave", "intensity", 2.5),
        ("cheer", "intensity", -0.4),
        ("jump_hop", "height", 5.0),
        ("crouch_duck", "depth", 1.9),
        ("turn_spin", "degPerSec", 900.0),
    ] {
        repairables.push(("param_out_of_range", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":r,"params":{p:v}}]}] })));
    }
    // 5. Wrong unit 0..100 -> 0..1 (5)
    for (r, p, v) in [
        ("wave", "intensity", 75.0),
        ("cheer", "intensity", 80.0),
        ("nod", "intensity", 65.0),
        ("shrug", "intensity", 70.0),
        ("crouch_duck", "depth", 85.0),
    ] {
        repairables.push(("wrong_unit_pct", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":r,"params":{p:v}}]}] })));
    }
    // 6. Bad tuple or shape (5)
    repairables.push(("bad_tuple_shape", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":0.0,"actor":"hero","intent":[{"recipe":"wave"}]}] })));
    repairables.push(("bad_tuple_shape", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0.0],"actor":"hero","intent":[{"recipe":"nod"}]}] })));
    repairables.push(("bad_tuple_shape", json!({ "actors":[{"id":"hero","preset":"aria"}], "timeline":[{"t":[0.0,2.0],"actor":"hero","intent":{"recipe":"wave"}}] })));
    repairables.push(("bad_tuple_shape", json!({ "actors":[{"id":"hero","preset":"aria","inlineChannelMotion":{"version":1,"id":"k","duration":2.0,"tracks":[{"ch":"armR.raise","keys":[{"t":0,"v":0},{"t":1,"v":0.8},{"t":2,"v":0}]}]}}], "timeline":[{"t":[0,2],"actor":"hero"}] })));
    repairables.push(("bad_tuple_shape", json!({ "actors":[{"id":"hero","preset":"aria","inlineChannelMotion":{"version":1,"id":"k2","duration":2.0,"tracks":[{"ch":"headPitch","keys":[{"t":0,"v":0},{"t":1,"v":20},{"t":2,"v":0}]}]}}], "timeline":[{"t":[0,2],"actor":"hero"}] })));
    // 7. Non-monotonic times (5)
    for ch in ["armR.raise", "armL.raise", "crouch", "headPitch", "headYaw"] {
        repairables.push(("non_monotonic_time", json!({ "actors":[{"id":"hero","preset":"aria","inlineChannelMotion":{"version":1,"id":"nm","duration":2.0,"tracks":[{"ch":ch,"keys":[[2.0,0.0],[1.0,0.5],[0.0,0.0]]}]}}], "timeline":[{"t":[0,2],"actor":"hero"}] })));
    }
    // 8. Loop seam mismatch via QA (5)
    for (ch, end_v) in [
        ("armR.raise", 0.5),
        ("armL.raise", 0.6),
        ("crouch", 0.4),
        ("headYaw", 20.0),
        ("hipSway", 0.5),
    ] {
        repairables.push(("loop_seam", json!({ "actors":[{"id":"hero","preset":"aria","inlineChannelMotion":{"version":1,"id":"ls","duration":2.0,"loop":true,"tracks":[{"ch":ch,"keys":[[0.0,0.0],[1.0,0.4],[2.0,end_v]]}]}}], "timeline":[{"t":[0,2],"actor":"hero"}] })));
    }
    // 9. Saturation via QA (5)
    for (ch, base_v, amp) in [
        ("armR.raise", 0.8, 0.6),
        ("armL.raise", 0.8, 0.5),
        ("crouch", 0.8, 0.6),
        ("headPitch", 25.0, 30.0),
        ("hipSway", 0.7, 0.7),
    ] {
        repairables.push(("saturation", json!({ "actors":[{"id":"hero","preset":"aria","inlineChannelMotion":{"version":1,"id":"sat","duration":2.0,"tracks":[{"ch":ch,"keys":[[0.0,base_v],[2.0,base_v]],"osc":[{"amp":amp,"hz":1.5}]}]}}], "timeline":[{"t":[0,2],"actor":"hero"}] })));
    }
    assert!(repairables.len() >= 40);

    let mut had_suggestion = 0usize;
    let mut fixed_valid = 0usize;
    for (cls, raw) in &repairables {
        let mut doc = raw.clone();
        let rep = inspect_rig_film_raw(&doc);
        doc = rep.normalized_doc.clone();
        let mut ops: Vec<Rfc6902Op> = Vec::new();
        for u in &rep.unknown_keys {
            if let Some(ref p) = u.patch {
                ops.extend(p.iter().cloned());
            }
        }
        for s in &rep.suggestions {
            if let Some(ref p) = s.patch {
                ops.extend(p.iter().cloned());
            }
        }
        // Also run QA on compilable docs (covers loop_seam & saturation!)
        if ops.is_empty() && rep.normalized.is_empty() {
            if let Ok(sp) = serde_json::from_value::<RigFilmSpec>(doc.clone()) {
                if let Ok(sc) = RigScene::new(sp, None) {
                    let qv2 = evaluate_channel_qa(&sc, Some(12));
                    for s in qv2.suggestions {
                        if let Some(p) = s.patch {
                            ops.extend(p);
                        }
                    }
                }
            }
        }
        if !ops.is_empty() || !rep.normalized.is_empty() {
            had_suggestion += 1;
            if !ops.is_empty() {
                apply_rfc6902_patch(&mut doc, &ops)
                    .unwrap_or_else(|e| panic!("patch fail on {cls}: {e}"));
            }
            let after_spec: RigFilmSpec = serde_json::from_value(doc.clone())
                .unwrap_or_else(|e| panic!("deserialize after patch {cls}: {e} doc={doc}"));
            if after_spec.validate().is_ok() && RigScene::new(after_spec, None).is_ok() {
                fixed_valid += 1;
            }
        }
    }

    // Honest no-suggestion class: missing required identity fields (5)
    let no_patch_mutants = vec![
        json!({ "actors": [{ "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h" }] }),
        json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1] }] }),
        json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "actor": "h" }] }),
        json!({ "actors": [{ "id": "h", "preset": "aria" }], "timeline": [{ "t": [0,1], "actor": "h", "intent": [{}] }] }),
        json!({ "actors": [{}], "timeline": [] }),
    ];
    let mut honest_no_patch = 0usize;
    for m in &no_patch_mutants {
        let rep = inspect_rig_film_raw(m);
        if rep
            .suggestions
            .iter()
            .any(|s| s.code == "MISSING_REQUIRED" && s.patch.is_none())
        {
            honest_no_patch += 1;
        }
    }
    let repair_rate = (fixed_valid as f32 / had_suggestion.max(1) as f32) * 100.0;
    println!("H9_PROXY_REPORT: total_mutants={}, had_suggestion={had_suggestion}, fixed_valid={fixed_valid} ({repair_rate:.1}%), honest_no_patch={honest_no_patch}/{}", repairables.len(), no_patch_mutants.len());
    assert!(
        repair_rate >= 90.0,
        "H9 repair rate {repair_rate:.1}% < 90%"
    );
    assert_eq!(honest_no_patch, no_patch_mutants.len());
    let _ = (cat, reg, ChannelMotionDoc::from_json_str);
}

#[test]
fn h10_digest_and_describe_topic_budgets_and_no_aesthetic_words() {
    let spec: RigFilmSpec = serde_json::from_value(json!({
        "actors": [{ "id": "hero", "preset": "aria" }],
        "timeline": [{
            "t": [0.0, 2.0], "actor": "hero",
            "intent": [{ "recipe": "wave", "params": { "side": "right", "intensity": 0.7 } }]
        }]
    }))
    .unwrap();
    let scene = RigScene::new(spec, None).unwrap();
    let digest = build_scene_digest(&scene);
    assert!(
        digest.len() <= MAX_DIGEST_BYTES,
        "digest {} > {MAX_DIGEST_BYTES}",
        digest.len()
    );
    assert!(digest.contains("wave(") && digest.contains("durationSec=2"));
    assert_eq!(
        digest,
        build_scene_digest(&scene),
        "digest must be deterministic"
    );

    let banned = [
        "bagus",
        "natural",
        "halus",
        "hidup",
        "indah",
        "keren",
        "smooth",
        "pretty",
        "realistic",
        "good",
    ];
    let lower = digest.to_ascii_lowercase();
    for w in banned {
        assert!(
            !lower.contains(w),
            "digest leaked aesthetic word '{w}': {digest}"
        );
    }

    for topic in ["recipes", "channels", "semantics", "errors"] {
        let val = describe_topic_compact(topic).expect(topic);
        let bytes = serde_json::to_string(&val).unwrap().len();
        println!("H10_TOPIC [{topic}] = {bytes} B");
        assert!(bytes <= MAX_DESCRIBE_TOPIC_BYTES);
    }
    assert!(describe_topic_compact("bogus_topic")
        .unwrap_err()
        .contains("[PERIKSA]"));
}
