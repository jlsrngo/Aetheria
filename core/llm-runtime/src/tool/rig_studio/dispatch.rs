use serde_json::{json, Value};

use super::forma::execute_forma_studio_action;
use super::unified_character::execute_unified_character_action;
use super::unified_motion::execute_unified_set_motion_action;
use super::unified_render_video::execute_unified_render_video_action;
use super::universal_build::execute_universal_build_action;

pub async fn execute_rig_studio(workspace_dir: &str, args: &Value) -> Value {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe")
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "describe" => {
            if let Some(topic) = args
                .get("topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if topic.eq_ignore_ascii_case("capabilities") {
                    return json!({
                        "ok": true,
                        "topic": "capabilities",
                        "engines": [
                            "geometry (Forma/Sculta Geometry, Modifiers, Stroke FX)",
                            "conditioning (Hullyeah Mesh Repair, Remesh, UV Packing)",
                            "rigging (BoneDry + Rig Core, IK, DQS Skinning, Shape Keys)",
                            "motion (Motion IR, JoltPhysics, XPBD Cloth, Secondary Dynamics)",
                            "material (Material IR & 3D Surface-Signal Baker)",
                            "render-cpu + render-gpu (wgpu & CPU OpenPBR Rendering)"
                        ]
                    });
                }
                if topic.eq_ignore_ascii_case("styles") {
                    let styles: Vec<String> =
                        crate::engine::style_pack::StylePackCatalog::load_embedded()
                            .styles
                            .into_iter()
                            .map(|s| s.id)
                            .collect();
                    return json!({ "ok": true, "topic": "styles", "schema": "aetheria.style/v1", "styles": styles });
                }
                if topic.eq_ignore_ascii_case("packs")
                    || topic.eq_ignore_ascii_case("constraint_packs")
                {
                    let cat =
                        crate::engine::universal_construction::ConstraintPackCatalog::load_embedded(
                        );
                    let packs: Vec<Value> = cat
                        .packs
                        .into_iter()
                        .map(|p| {
                            json!({
                                "id": p.id,
                                "description": p.description,
                                "roles": p.roles,
                                "toleranceLevels": p.tolerance_levels,
                                "constraintCount": p.constraints.len()
                            })
                        })
                        .collect();
                    return json!({
                        "ok": true,
                        "topic": "packs",
                        "packs": packs,
                        "spec": crate::engine::universal_construction::grammar::CONSTRUCTION_CONSTRAINTS_SPEC
                    });
                }
                if topic.eq_ignore_ascii_case("plan") {
                    return json!({ "ok": true, "topic": "plan", "schema": "SceneMotionIntent.scenePlan", "fields": ["actors[{id,preset|blueprintPath,pos,yaw}]", "props[{id,kind,pos,color}]", "beats[{id,t,actor,base,intent,expression}]", "camera", "physics", "style"] });
                }
                if topic.eq_ignore_ascii_case("forma_pipe") {
                    return json!({
                        "ok": true,
                        "topic": "forma_pipe",
                        "spec": crate::engine::bridges::forma_bridge::SPEC_PIPE
                    });
                }
                if topic.eq_ignore_ascii_case("character_forma") {
                    return json!({
                        "ok": true,
                        "topic": "character_forma",
                        "guide": "Use ConstructionIr + UnifiedScene (`unified_character` / `universal_build`) so geometry executes through Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core -> Material Core."
                    });
                }
                if topic.eq_ignore_ascii_case("forma_compact") {
                    return json!({ "ok": true, "topic": "forma_compact", "spec": crate::engine::bridges::forma_bridge::SPEC_COMPACT });
                }
                if topic.eq_ignore_ascii_case("forma_gbnf") {
                    return json!({ "ok": true, "topic": "forma_gbnf", "gbnf": crate::engine::bridges::forma_bridge::SPEC_PIPE_GBNF });
                }
                if topic.eq_ignore_ascii_case("material") {
                    return json!({
                        "ok": true,
                        "topic": "material",
                        "spec": material::lang::SPEC_MATERIAL,
                        "gbnf": material::lang::SPEC_MATERIAL_GBNF
                    });
                }
                if let Ok(forma_doc) = crate::engine::bridges::forma_bridge::spec_topic(topic) {
                    return json!({ "ok": true, "topic": topic, "spec": forma_doc });
                }
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Unknown describe topic '{topic}'. Use capabilities | styles | packs | plan | forma_pipe | character_forma | forma_compact | forma_gbnf | material | deform | curves | uv | remesh | scene | print.")
                });
            }
            json!({
                "ok": true,
                "architecture": "Single-Authority 6-Engine Pipeline (Sculta + Hullyeah + BoneDry + Jolteon + Motion Core + Material Core -> UnifiedScene)",
                "actions": ["describe", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "analyze_reference", "measure_reference", "critique_render", "review_model", "universal_build", "unified_character", "unified_set_motion", "unified_render_video"]
            })
        }
        "analyze_reference" => {
            super::reference_analyzer::execute_analyze_reference_action(workspace_dir, args)
        }
        "measure_reference" => {
            crate::tool::perception::execute_measure_reference_action(workspace_dir, args)
        }
        "critique_render" => {
            crate::tool::perception::execute_critique_render_action(workspace_dir, args)
        }
        "review_model" => super::model_reviewer::execute_review_model_action(workspace_dir, args),
        "forma_pipe" | "forma_tx" | "forma_inspect" | "forma_export" => {
            execute_forma_studio_action(workspace_dir, &action, args)
        }
        "universal_build" => execute_universal_build_action(workspace_dir, args),
        "unified_character" => execute_unified_character_action(workspace_dir, args),
        "unified_set_motion" => execute_unified_set_motion_action(args),
        "unified_render_video" => execute_unified_render_video_action(workspace_dir, args),
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | forma_pipe | forma_tx | forma_inspect | forma_export | analyze_reference | measure_reference | critique_render | review_model | universal_build | unified_character | unified_set_motion | unified_render_video.", other)
        }),
    }
}
