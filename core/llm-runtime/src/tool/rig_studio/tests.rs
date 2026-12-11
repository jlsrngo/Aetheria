use super::*;
use crate::paths::now_ms;
use serde_json::{json, Value};

#[tokio::test]
async fn rig_studio_unified_character_action_builds_from_prompt_and_exports_glb() {
    let tmp = std::env::temp_dir().join(format!("aetheria_unified_tool_{}", now_ms()));
    let _ = std::fs::create_dir_all(&tmp);
    let ws = tmp.to_string_lossy().to_string();

    // 1. Prompt-only without `constructionIr` and without `useDemoFixture: true` must fail cleanly
    let rejected = execute_rig_studio(
        &ws,
        &json!({
            "action": "unified_character",
            "prompt": "knight walking forward",
            "bakeMaterials": false
        }),
    )
    .await;
    assert_eq!(
        rejected["ok"], false,
        "prompt-only without constructionIr must be rejected: {rejected:?}"
    );
    assert_eq!(rejected["errorCode"], "MISSING_CONSTRUCTION_IR");

    // 2. Production build with explicit `constructionIr` + `prompt` succeeds and exports custom GLB
    let out_custom = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "objectId": "automaton_unit",
                "constructionIr": {
                    "objectId": "automaton_unit",
                    "description": "2-part articulated automaton",
                    "unit": "m",
                    "materials": {
                        "steel": { "color": [0.62, 0.66, 0.72], "metallic": 0.8, "roughness": 0.3 }
                    },
                    "components": [
                        {
                            "id": "chassis",
                            "role": "torso",
                            "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.40, 0.28, 0.55] },
                            "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.60] },
                            "material": "steel",
                            "rigGroup": "spine"
                        },
                        {
                            "id": "sensor_head",
                            "role": "head",
                            "parent": "chassis",
                            "geometry": { "kind": "primitive", "primitive": "sphere", "dims": [0.22, 0.22, 0.22], "segments": 12 },
                            "placement": { "mode": "onTopOf", "target": "chassis", "gap": 0.02 },
                            "material": "steel",
                            "rigGroup": "head"
                        }
                    ]
                },
                "prompt": "walking forward, stopping, looking around",
                "bakeMaterials": false,
                "outputPath": "exports/automaton.glb"
            }),
        )
        .await;
    assert_eq!(
        out_custom["ok"], true,
        "unified_character custom IR output: {out_custom:?}"
    );
    assert!(out_custom["sceneId"]
        .as_str()
        .unwrap_or("")
        .starts_with("uscene_"));
    assert_eq!(out_custom["entityCount"].as_u64().unwrap_or(0), 2);
    assert_eq!(out_custom["rigHygiene"]["passed"], true);
    assert!(tmp.join("exports/automaton.glb").exists());

    // 3. Explicit opt-in demo fixture (`useDemoFixture: true`) still works for demos/benchmarks
    let out_demo = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "useDemoFixture": true,
                "prompt": "knight in blue cloak walking forward, stopping, looking around, and raising hand",
                "bakeMaterials": false,
                "outputPath": "exports/knight.glb"
            }),
        )
        .await;
    assert_eq!(
        out_demo["ok"], true,
        "unified_character demo output: {out_demo:?}"
    );
    assert!(out_demo["entityCount"].as_u64().unwrap_or(0) >= 17);
    assert_eq!(out_demo["rigHygiene"]["passed"], true);
    assert!(out_demo["conditionedParts"]
        .as_array()
        .is_some_and(|a| !a.is_empty()));
    assert!(out_demo["skinQuality"]
        .as_object()
        .is_some_and(|m| !m.is_empty()));
    assert!(tmp.join("exports/knight.glb").exists());

    // 4. Verify schema has no dead `forma_dfm`, and exposes `unified_set_motion`
    let def = rig_studio_tool_definition();
    let enum_vals: Vec<&str> = def["function"]["parameters"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!enum_vals.contains(&"forma_dfm"));
    assert!(enum_vals.contains(&"unified_set_motion"));

    // 5. Verify generalized Hullyeah conditioning (non-"torso" entity "chassis"), materialPath,
    //    stylePack, ragdollEnabled, and universal_motion -> UnifiedScene wiring!
    std::fs::create_dir_all(tmp.join("materials")).unwrap();
    std::fs::write(
            tmp.join("materials/automaton.material.json"),
            r#"{
              "version": 1,
              "materials": {
                "steel_mat": { "preset": "anisotropic_alloy", "params": { "base_color": [0.6, 0.65, 0.7] } }
              },
              "bindings": [
                { "select": { "part": "chassis" }, "material": "steel_mat" }
              ]
            }"#,
        )
        .unwrap();
    let out_wired = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "constructionIr": {
                    "objectId": "wired_bot",
                    "description": "Two-part bot verifying full 6-engine tool parity",
                    "unit": "m",
                    "materials": { "steel": { "color": [0.6, 0.65, 0.7], "metallic": 0.8, "roughness": 0.3 } },
                    "components": [
                        {
                            "id": "chassis",
                            "role": "body",
                            "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.5, 0.35, 0.7] },
                            "material": "steel",
                            "rigGroup": "chest"
                        },
                        {
                            "id": "sensor_head",
                            "role": "head",
                            "geometry": { "kind": "primitive", "primitive": "sphere", "dims": [0.22, 0.22, 0.22], "segments": 12 },
                            "placement": { "mode": "onTopOf", "target": "chassis", "gap": 0.02 },
                            "material": "steel",
                            "rigGroup": "head"
                        }
                    ]
                },
                "materialPath": "materials/automaton.material.json",
                "stylePack": "cel_bold",
                "ragdollEnabled": true,
                "bakeMaterials": true
            }),
        )
        .await;
    assert_eq!(out_wired["ok"], true, "out_wired: {out_wired:?}");
    let cond_parts: Vec<&str> = out_wired["conditionedParts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        cond_parts.contains(&"chassis"),
        "expected generalized Hullyeah conditioning on chassis: {cond_parts:?}"
    );
    assert_eq!(out_wired["stylePack"].as_str(), Some("cel_bold"));
    assert!(out_wired["bakedMaterialCount"].as_u64().unwrap_or(0) >= 1);
    assert!(out_wired["ragdollBodyCount"].as_u64().unwrap_or(0) >= 1);
    let wired_scene_id = out_wired["sceneId"].as_str().unwrap().to_string();

    // 6. Apply aetheria.universal-motion/v1 via both `universal_motion(action: "apply")` and `rig_studio(action: "unified_set_motion")`
    let um_doc = json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "fps": 30,
        "duration": 1.5,
        "objects": [{ "id": "chest", "domain": "object", "kind": "body" }],
        "timeline": [
            {
                "id": "t1",
                "targetId": "chest",
                "domain": "object",
                "t": [0.0, 1.5],
                "action": { "name": "rotate", "params": { "vec": [0.0, 0.0, 35.0] } }
            }
        ]
    });
    let applied_um = crate::tool::universal_motion_tool::execute_universal_motion(
        &ws,
        &json!({ "action": "apply", "sceneId": wired_scene_id, "doc": um_doc }),
    );
    assert_eq!(
        applied_um["success"], true,
        "universal_motion apply: {applied_um:?}"
    );
    assert!(applied_um["bakedFrames"].as_u64().unwrap_or(0) > 0);

    let applied_rs = execute_rig_studio(
            &ws,
            &json!({ "action": "unified_set_motion", "sceneId": out_wired["sceneId"], "motionDoc": um_doc }),
        )
        .await;
    assert_eq!(
        applied_rs["ok"], true,
        "rig_studio unified_set_motion: {applied_rs:?}"
    );
    assert!(applied_rs["motionFrames"].as_u64().unwrap_or(0) > 0);

    let _ = std::fs::remove_dir_all(&tmp);
}
