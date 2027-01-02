use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};
use serde_json::{json, Value};
use std::path::Path;

use super::args::forma_str_arg;
use super::unified_motion::extract_motion_doc_arg;

pub(crate) fn execute_unified_character_action(workspace_dir: &str, args: &Value) -> Value {
    use crate::engine::demo_fixtures::build_canonical_humanoid_fixture;
    use crate::engine::unified_scene::{CharacterActionSequence, UnifiedScene};
    use crate::engine::universal_construction::grammar::validate_and_order_ir;
    use crate::engine::universal_construction::ConstructionIr;
    use crate::paths::gen_id;
    use scene_core::scene_registry::register_unified_scene;

    let object_id = forma_str_arg(args, "objectId")
        .or_else(|| forma_str_arg(args, "actor"))
        .unwrap_or("ai_character")
        .to_string();
    let owned_material_doc: Option<String> =
        if let Some(inline) = forma_str_arg(args, "materialDoc") {
            Some(inline.to_string())
        } else if let Some(rel_mat) = forma_str_arg(args, "materialPath") {
            let resolved = match resolve_isolated_path(workspace_dir, rel_mat) {
                Ok(p) => p,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            match std::fs::read_to_string(&resolved) {
                Ok(text) => Some(text),
                Err(e) => {
                    return json!({
                        "ok": false,
                        "error": format!("Failed to read materialPath '{}': {e}", rel_mat)
                    });
                }
            }
        } else {
            None
        };
    let material_doc = owned_material_doc.as_deref();
    let rig_script = forma_str_arg(args, "rigScript");
    let style_pack = forma_str_arg(args, "stylePack");
    let prompt = forma_str_arg(args, "prompt");
    let use_demo_fixture = args
        .get("useDemoFixture")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bake_materials = args
        .get("bakeMaterials")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let (mut scene, planned_seq) = if let Some(raw_ir) = args.get("constructionIr") {
        let ir: ConstructionIr = match serde_json::from_value(raw_ir.clone()) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_CONSTRUCTION_IR",
                    "error": format!("Invalid `constructionIr`: {e}")
                });
            }
        };
        if let Err(e) = validate_and_order_ir(&ir) {
            return json!({
                "ok": false,
                "errorCode": "INVALID_CONSTRUCTION_IR",
                "error": e
            });
        }
        let built = if let Some(rs) = rig_script {
            UnifiedScene::from_universal_scene(&ir, Some(rs), material_doc, None, &[], false)
        } else {
            UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&ir, material_doc)
        };
        match built {
            Ok(s) => {
                let seq = prompt
                    .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
                (s, seq)
            }
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else if use_demo_fixture {
        match build_canonical_humanoid_fixture(&object_id) {
            Ok(mut s) => {
                if let Some(rs) = rig_script {
                    if let Err(e) = s.set_rig_script(rs) {
                        return json!({ "ok": false, "error": e });
                    }
                }
                let seq = prompt
                    .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
                (s, seq)
            }
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        return json!({
            "ok": false,
            "errorCode": "MISSING_CONSTRUCTION_IR",
            "error": "[CHECK] `unified_character` requires a valid `constructionIr` (silent hardcoded canonical humanoid fallback is disabled; pass `useDemoFixture: true` only for explicit demo/benchmark fixtures)."
        });
    };

    if let Some(doc) = material_doc {
        if args.get("constructionIr").is_none() && use_demo_fixture {
            if let Err(e) = scene.set_material_doc(doc) {
                return json!({ "ok": false, "error": e });
            }
        }
    }

    let applied_style_pack = if let Some(sp) = style_pack {
        let ws_root = Path::new(workspace_dir);
        let ws_opt = if !workspace_dir.trim().is_empty() && ws_root.is_dir() {
            Some(ws_root)
        } else {
            None
        };
        match scene.apply_style_pack(sp, ws_opt) {
            Ok(pack) => Some(pack.id),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        None
    };

    let condition_all = args
        .get("conditionAll")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let condition_primary = args
        .get("conditionTorso")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let conditioned_parts: Vec<String> = if condition_all || condition_primary {
        match scene.condition_primary_parts_with_hullyeah(condition_all) {
            Ok(provs) => provs.into_iter().map(|p| p.entity_id).collect(),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        Vec::new()
    };

    let motion_doc_opt = match extract_motion_doc_arg(args) {
        Ok(v) => v,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let explicit_seq: Option<CharacterActionSequence> = match args.get("sequence") {
        Some(raw) => match serde_json::from_value(raw.clone()) {
            Ok(s) => Some(s),
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_ACTION_SEQUENCE",
                    "error": format!("Invalid `sequence`: {e}")
                });
            }
        },
        None => None,
    };

    let motion_frames = if let Some((motion_json, doc_dur)) = motion_doc_opt {
        let dur = args
            .get("duration")
            .and_then(Value::as_f64)
            .map(|d| d as f32)
            .or(doc_dur)
            .unwrap_or(2.0)
            .max(0.1);
        match scene.set_motion_doc(&motion_json, dur) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else if let Some(ref seq) = explicit_seq.or(planned_seq) {
        match scene.apply_character_action_sequence(seq) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let baked_material_count = if bake_materials {
        match scene.bake_materials() {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let ragdoll_enabled = args
        .get("ragdollEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ragdoll_body_count = if ragdoll_enabled {
        match scene.enable_jolt_ragdoll() {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let (ground_state, foot_y) = match scene.step_jolt_physics(30, 1.0 / 60.0, glam::Vec3::ZERO) {
        Ok((gs, fy, _)) => (format!("{gs:?}"), fy),
        Err(_) => ("Disabled".to_string(), 0.0),
    };
    let cloth_max_displacement = scene.step_cloth(0.5, 10, 1.0 / 60.0).unwrap_or(0.0);
    let rig_hygiene = match scene.lint_rig_hygiene() {
        Ok(h) => h,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let skin_quality = scene.evaluate_skin_quality().unwrap_or_default();

    if let Some(lookdev_val) = args.get("lookdevFx") {
        if let Ok(npr) =
            serde_json::from_value::<render_gpu::schema::NprV3Settings>(lookdev_val.clone())
        {
            scene.set_lookdev_settings(npr);
        }
    }
    if let Some(vis_val) = args.get("visemeTrack") {
        if let Ok(vis) = serde_json::from_value::<Vec<(f32, String, f32)>>(vis_val.clone()) {
            scene.set_viseme_track(vis);
        }
    }

    let mut exported_path: Option<String> = None;
    if let Some(rel_out) = forma_str_arg(args, "outputPath") {
        let target = match resolve_writable_isolated_path(workspace_dir, rel_out) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let bytes = match scene.export_glb_bytes() {
            Ok(b) => b,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&target, &bytes) {
            return json!({ "ok": false, "error": format!("Failed to write GLB: {e}") });
        }
        exported_path = Some(target.to_string_lossy().to_string());
    }

    let scene_id = gen_id("uscene");
    let entity_count = scene.entities.len();
    let duration_sec = scene.motion_duration_s;
    let obj_id_out = scene.object_id.clone();
    let (all_constraints_passed, constraint_results, constraint_warnings) =
        if let Some(ref cr) = scene.construction_result {
            (
                cr.all_constraints_passed,
                cr.constraint_results.clone(),
                cr.warnings.clone(),
            )
        } else {
            (true, Vec::new(), Vec::new())
        };
    register_unified_scene(scene_id.clone(), scene);

    json!({
        "ok": true,
        "sceneId": scene_id,
        "objectId": obj_id_out,
        "entityCount": entity_count,
        "conditionedParts": conditioned_parts,
        "stylePack": applied_style_pack,
        "durationSec": duration_sec,
        "motionFrames": motion_frames,
        "bakedMaterialCount": baked_material_count,
        "ragdollBodyCount": ragdoll_body_count,
        "groundState": ground_state,
        "footY": foot_y,
        "clothMaxDisplacement": cloth_max_displacement,
        "rigHygiene": rig_hygiene,
        "skinQuality": skin_quality,
        "allConstraintsPassed": all_constraints_passed,
        "constraintResults": constraint_results,
        "constraintWarnings": constraint_warnings,
        "exportedGlbPath": exported_path,
        "output": format!("Built unified 3D character '{}' (sceneId={}, {} parts, {} conditioned, {} baked PBR, ground={}, constraintsPassed={}).", obj_id_out, scene_id, entity_count, conditioned_parts.len(), baked_material_count, ground_state, all_constraints_passed)
    })
}
