use super::*;
use crate::paths::now_ms;
use serde_json::{json, Value};

#[tokio::test]
async fn rig_studio_unified_character_action_builds_from_prompt_and_exports_glb() {
    let tmp = std::env::temp_dir().join(format!("aetheria_unified_tool_{}", now_ms()));
    let _ = std::fs::create_dir_all(&tmp);
    let ws = tmp.to_string_lossy().to_string();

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

    let def = rig_studio_tool_definition();
    let enum_vals: Vec<&str> = def["function"]["parameters"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!enum_vals.contains(&"forma_dfm"));
    assert!(enum_vals.contains(&"unified_set_motion"));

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

#[tokio::test]
async fn rig_studio_describe_packs_and_universal_build_returns_structured_constraints() {
    let tmp = std::env::temp_dir().join(format!("aetheria_packs_tool_{}", now_ms()));
    let _ = std::fs::create_dir_all(&tmp);
    let ws = tmp.to_string_lossy().to_string();

    let described = execute_rig_studio(
        &ws,
        &json!({
            "action": "describe",
            "topic": "packs"
        }),
    )
    .await;
    assert_eq!(described["ok"], true, "describe packs failed: {described:?}");
    let packs = described["packs"].as_array().expect("packs array");
    let pack_names: Vec<&str> = packs
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    for expected in ["table", "skeleton", "humanoid", "quadruped"] {
        assert!(
            pack_names.contains(&expected),
            "missing pack {expected} in {pack_names:?}"
        );
    }
    assert!(
        described["spec"]
            .as_str()
            .is_some_and(|s| s.contains("overallBoundsTolerance") && s.contains("packs"))
    );

    let make_table = |leg_fr_h: f64, try_loosen: bool| {
        let constraints = if try_loosen {
            json!([
                {
                    "type": "ratioOfDistances",
                    "id": "leg_fr_vs_fl_height",
                    "num": ["leg_fr_top", "leg_fr_bot"],
                    "den": ["leg_fl_top", "leg_fl_bot"],
                    "min": 0.10,
                    "max": 2.00
                }
            ])
        } else {
            json!([])
        };
        json!({
            "objectId": "test_table",
            "description": "Four-leg table",
            "unit": "m",
            "roles": {
                "top": "table_top",
                "leg_fl": "leg_fl",
                "leg_fr": "leg_fr",
                "leg_bl": "leg_bl",
                "leg_br": "leg_br",
                "legs": ["leg_fl", "leg_fr", "leg_bl", "leg_br"]
            },
            "packs": [{ "name": "table", "toleranceLevel": "normal" }],
            "materials": {
                "wood": { "color": [0.55, 0.36, 0.22], "metallic": 0.0, "roughness": 0.65 }
            },
            "components": [
                {
                    "id": "leg_fl",
                    "role": "leg_fl",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.06, 0.06, 0.72] },
                    "placement": { "mode": "absolute", "position": [-0.52, -0.32, 0.36] },
                    "material": "wood"
                },
                {
                    "id": "leg_fr",
                    "role": "leg_fr",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.06, 0.06, leg_fr_h] },
                    "placement": { "mode": "absolute", "position": [0.52, -0.32, leg_fr_h * 0.5] },
                    "material": "wood"
                },
                {
                    "id": "leg_bl",
                    "role": "leg_bl",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.06, 0.06, 0.72] },
                    "placement": { "mode": "absolute", "position": [-0.52, 0.32, 0.36] },
                    "material": "wood"
                },
                {
                    "id": "leg_br",
                    "role": "leg_br",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.06, 0.06, 0.72] },
                    "placement": { "mode": "absolute", "position": [0.52, 0.32, 0.36] },
                    "material": "wood"
                },
                {
                    "id": "table_top",
                    "role": "top",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [1.20, 0.80, 0.04] },
                    "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.74] },
                    "material": "wood"
                }
            ],
            "constraints": constraints
        })
    };

    let out_ok = execute_rig_studio(
        &ws,
        &json!({
            "action": "universal_build",
            "constructionIr": make_table(0.72, false)
        }),
    )
    .await;
    assert_eq!(out_ok["ok"], true, "valid table failed: {out_ok:?}");
    assert_eq!(out_ok["allConstraintsPassed"], true);
    let results_ok = out_ok["constraintResults"].as_array().expect("constraintResults array");
    assert!(!results_ok.is_empty());
    assert!(results_ok.iter().all(|r| r["passed"] == true));

    let out_bad = execute_rig_studio(
        &ws,
        &json!({
            "action": "universal_build",
            "constructionIr": make_table(0.50, true)
        }),
    )
    .await;
    assert_eq!(out_bad["ok"], false, "corrupted table must fail even with loosening override: {out_bad:?}");
    assert_eq!(out_bad["allConstraintsPassed"], false);
    let warnings = out_bad["warnings"].as_array().expect("warnings array");
    assert!(
        warnings
            .iter()
            .filter_map(Value::as_str)
            .any(|w| w.contains("[CHECK]") && w.contains("leg_fr_vs_fl_height")),
        "expected tolerance lock [CHECK] warning, got {warnings:?}"
    );
    let results_bad = out_bad["constraintResults"].as_array().expect("constraintResults array");
    let failed_ratio = results_bad
        .iter()
        .find(|r| r["id"].as_str().is_some_and(|id| id.contains("leg_fr_vs_fl_height")))
        .expect("leg_fr_vs_fl_height result");
    assert_eq!(failed_ratio["passed"], false);
    assert!(failed_ratio["measured"].as_f64().unwrap_or(0.0) < 0.75);
    assert!(failed_ratio["error"].as_f64().unwrap_or(0.0) < 0.0);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn rig_studio_stage_e_measure_reference_head_bust_and_critic_e2e() {
    use image::{Rgba, RgbaImage};

    let tmp = std::env::temp_dir().join(format!("aetheria_stage_e_{}", now_ms()));
    let _ = std::fs::create_dir_all(tmp.join("refs"));
    let ws = tmp.to_string_lossy().to_string();

    let write_rect_png = |path: std::path::PathBuf, half_w: u32, half_h: u32| {
        let mut img = RgbaImage::from_pixel(220, 220, Rgba([18, 22, 28, 255]));
        let cx = 110u32;
        let cy = 110u32;
        for y in cy.saturating_sub(half_h)..=(cy + half_h).min(219) {
            for x in cx.saturating_sub(half_w)..=(cx + half_w).min(219) {
                img.put_pixel(x, y, Rgba([215, 185, 160, 255]));
            }
        }
        img.save(path).expect("save png");
    };

    write_rect_png(tmp.join("refs/target.png"), 50, 80);
    write_rect_png(tmp.join("refs/render_bad.png"), 90, 80);
    write_rect_png(tmp.join("refs/render_good.png"), 50, 80);

    let measured = execute_rig_studio(
        &ws,
        &json!({
            "action": "measure_reference",
            "inputPath": "refs/target.png",
            "targetPart": "body",
            "referenceHeightM": 0.25,
            "tolerance": 0.10,
            "deriveHeadSpec": true
        }),
    )
    .await;
    assert_eq!(measured["ok"], true, "measure_reference failed: {measured:?}");
    let doc_aspect = measured["measureDoc"]["aspectRatio"].as_f64().unwrap_or(0.0);
    assert!(
        (doc_aspect - 0.625).abs() <= 0.03,
        "expected ~0.625 aspect ratio, got {doc_aspect}"
    );
    let compiled = &measured["compiledConstraints"];
    assert!(compiled["constraints"].as_array().is_some_and(|c| c.len() >= 6));
    let head_spec = measured["headSpec"].clone();
    assert!(head_spec["base"]["morphs"]["jaw_width"].as_f64().is_some());

    let build_from_measured = |width_m: f64| {
        json!({
            "objectId": "ref_driven_box",
            "description": "Shape validated directly by image-derived constraints",
            "unit": "m",
            "overallBounds": compiled["overallBounds"],
            "overallBoundsTolerance": compiled["overallBoundsTolerance"],
            "anchors": compiled["anchors"],
            "constraints": compiled["constraints"],
            "components": [
                {
                    "id": "body",
                    "role": "body",
                    "geometry": { "kind": "primitive", "primitive": "box", "dims": [width_m, width_m, 0.25] },
                    "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.125] }
                }
            ]
        })
    };

    let bad_build = execute_rig_studio(
        &ws,
        &json!({
            "action": "universal_build",
            "constructionIr": build_from_measured(0.28)
        }),
    )
    .await;
    assert_eq!(bad_build["ok"], false, "over-wide shape must fail MeasureDoc constraints");
    assert_eq!(bad_build["allConstraintsPassed"], false);

    let good_build = execute_rig_studio(
        &ws,
        &json!({
            "action": "universal_build",
            "constructionIr": build_from_measured(0.25 * doc_aspect)
        }),
    )
    .await;
    assert_eq!(good_build["ok"], true, "matched shape must pass MeasureDoc constraints: {good_build:?}");
    assert_eq!(good_build["allConstraintsPassed"], true);

    let bust_build = execute_rig_studio(
        &ws,
        &json!({
            "action": "universal_build",
            "constructionIr": {
                "objectId": "measured_head_bust",
                "description": "Head bust built through ParametricSpec receiver",
                "unit": "m",
                "components": [
                    {
                        "id": "bust",
                        "role": "bust",
                        "geometry": {
                            "kind": "parametricSpec",
                            "builder": "head_bust",
                            "spec": head_spec,
                            "includeAttachments": true
                        }
                    }
                ]
            }
        }),
    )
    .await;
    assert_eq!(bust_build["allConstraintsPassed"], true, "ParametricSpec head_bust constraints failed: {bust_build:?}");
    assert!(bust_build["build"]["totalVertices"].as_u64().unwrap_or(0) > 4300);
    assert!(bust_build["build"]["totalFaces"].as_u64().unwrap_or(0) > 4000);

    let crit_bad = execute_rig_studio(
        &ws,
        &json!({
            "action": "critique_render",
            "referencePath": "refs/target.png",
            "renderPath": "refs/render_bad.png",
            "referenceLandmarks": { "jaw_l": [0.30, 0.25] },
            "renderLandmarks": { "jaw_l": [0.15, 0.25] }
        }),
    )
    .await;
    assert_eq!(crit_bad["ok"], true);
    assert_eq!(crit_bad["critic"]["passed"], false);
    assert!(crit_bad["critic"]["meanLandmarkError"].as_f64().unwrap_or(0.0) >= 0.14);

    let crit_good = execute_rig_studio(
        &ws,
        &json!({
            "action": "critique_render",
            "referencePath": "refs/target.png",
            "renderPath": "refs/render_good.png",
            "referenceLandmarks": { "jaw_l": [0.30, 0.25] },
            "renderLandmarks": { "jaw_l": [0.30, 0.25] }
        }),
    )
    .await;
    assert_eq!(crit_good["ok"], true);
    assert_eq!(crit_good["critic"]["passed"], true, "matching render must pass critic: {crit_good:?}");
    assert!((crit_good["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0) - 1.0).abs() < 1e-3);

    let _ = std::fs::remove_dir_all(&tmp);
}
