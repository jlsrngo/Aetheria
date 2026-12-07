use motion_core::{
    migrate_universal_motion_json, validate_universal_motion_doc, UniversalDomain,
    UniversalMotionRuntime,
};
use serde_json::json;

#[test]
fn documented_example_jsons_migrate_validate_and_evaluate_cleanly() {
    let basic_raw: serde_json::Value =
        serde_json::from_str(include_str!("../examples/basic_object.json")).expect("parse basic");
    let basic = migrate_universal_motion_json(basic_raw).expect("validate basic");
    validate_universal_motion_doc(&basic).expect("strict check basic");

    let complex_raw: serde_json::Value =
        serde_json::from_str(include_str!("../examples/complex_multidomain.json"))
            .expect("parse complex");
    let complex = migrate_universal_motion_json(complex_raw).expect("validate complex");
    validate_universal_motion_doc(&complex).expect("strict check complex");

    let rt = UniversalMotionRuntime::with_builtin_evaluators();
    let snap = rt.evaluate_frame(&complex, 1.5).expect("eval multi-domain");
    assert!(snap.domains.contains_key(&UniversalDomain::Rig));
    assert!(snap.domains.contains_key(&UniversalDomain::Object));
    assert!(snap.domains.contains_key(&UniversalDomain::Camera));
    assert!(snap.domains.contains_key(&UniversalDomain::Html2d));
    assert!(snap.domains.contains_key(&UniversalDomain::Svg));
    assert!(snap.domains.contains_key(&UniversalDomain::Text));
    assert!(snap.domains.contains_key(&UniversalDomain::Shape));
    assert!(snap.domains.contains_key(&UniversalDomain::Effects));
}

#[test]
fn rejects_nan_extreme_negative_zero_duration_and_broken_target_refs() {
    let cases = vec![
        // Zero duration doc
        json!({ "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 0.0 }),
        // Single NaN attachment bound
        json!({
            "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "objects": [{ "id": "cup", "attach": { "parentId": "hero", "fromT": -1.0 } }]
        }),
        // Broken camera target
        json!({
            "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0,
            "cameras": [{ "id": "c1", "target": "ghost_actor" }]
        }),
        // Broken action target
        json!({
            "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "timeline": [{ "id": "g", "t": [0.0, 1.0], "targetId": "hero", "domain": "rig", "action": { "name": "grab", "target": { "id": "missing_prop" } } }]
        }),
        // Empty channel keys & out-of-range channel value
        json!({
            "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "channels": [{ "targetId": "hero", "channel": "crouch", "keys": [{ "t": 0.0, "value": 99.0 }] }]
        }),
        // Unsupported easing name
        json!({
            "schema": "aetheria.universal-motion/v1", "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "timeline": [{ "id": "b", "t": [0.0, 1.0], "targetId": "hero", "domain": "rig", "ease": "made_up_ease" }]
        }),
    ];

    for (idx, c) in cases.into_iter().enumerate() {
        let err = migrate_universal_motion_json(c).expect_err(&format!("case {idx} should fail"));
        assert!(
            err.contains("[PERIKSA]"),
            "case {idx} missing [PERIKSA]: {err}"
        );
    }
}
