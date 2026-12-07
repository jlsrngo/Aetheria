//! Agent tool exposing Universal Motion validation, frame evaluation, and cross-domain
//! workspace compilation (`Rig` + `Object` + `Camera` + `Html2d`/`Svg`/`Text`/`Shape`/`Effects`).

use serde_json::{json, Value};

pub fn universal_motion_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "universal_motion",
            "description": "Validate, evaluate at time t, or compile an `aetheria.universal-motion/v1` multi-domain JSON document into synchronized `rig-film.json` + HTML5 `film.json`/`index.html`/`script/scene1.js` inside the isolated workspace.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["validate", "evaluate", "compile", "edit_effects", "discover_capabilities", "orchestrate"],
                        "description": "Operation to perform (`orchestrate` and `discover_capabilities` route through UnifiedMotionOrchestrator)."
                    },
                    "intent": {
                        "type": "object",
                        "description": "SceneMotionIntent object for `orchestrate` action."
                    },
                    "doc": {
                        "type": "object",
                        "description": "Universal Motion JSON document (`aetheria.universal-motion/v1`)."
                    },
                    "t": {
                        "type": "number",
                        "description": "Sample timestamp in seconds when action is `evaluate` (default 0.0)."
                    },
                    "project": {
                        "type": "string",
                        "description": "Optional workspace project slug for `compile`."
                    },
                    "width": { "type": "integer", "description": "Optional stage width (default 1080)." },
                    "height": { "type": "integer", "description": "Optional stage height (default 1920)." },
                    "target": { "type": "string", "enum": ["object", "timeline"], "description": "Effect stack owner for edit_effects." },
                    "target_id": { "type": "string", "description": "Owner ID for edit_effects." },
                    "operation": { "type": "string", "enum": ["set", "add", "update", "remove"], "description": "Effect stack operation." },
                    "effect": { "type": "object", "description": "EffectSpec for add/update." },
                    "effects": { "type": "array", "items": { "type": "object" }, "description": "Replacement stack for set, or EffectSpecs for add." },
                    "effect_id": { "type": "string", "description": "Effect ID for update/remove." }
                },
                "required": ["action"]
            }
        }
    })
}

fn edit_effect_stack(mut doc: Value, arguments: &Value) -> Value {
    let target = arguments
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("");
    let target_id = arguments
        .get("target_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let operation = arguments
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("");
    if target_id.trim().is_empty() {
        return json!({ "success": false, "error": "[PERIKSA] target_id wajib disediakan" });
    }
    let Some(owners) = (match target {
        "object" => doc.get_mut("objects"),
        "timeline" => doc.get_mut("timeline"),
        _ => return json!({ "success": false, "error": "[PERIKSA] target harus object atau timeline" }),
    }).and_then(Value::as_array_mut) else {
        return json!({ "success": false, "error": "[PERIKSA] target array tidak ditemukan" });
    };
    let Some(owner) = owners
        .iter_mut()
        .find(|owner| owner.get("id").and_then(Value::as_str) == Some(target_id))
    else {
        return json!({ "success": false, "error": format!("[PERIKSA] target '{}' tidak ditemukan", target_id) });
    };
    let Some(owner) = owner.as_object_mut() else {
        return json!({ "success": false, "error": "[PERIKSA] target object tidak valid" });
    };
    let Some(stack) = owner
        .entry("effects")
        .or_insert_with(|| json!([]))
        .as_array_mut()
    else {
        return json!({ "success": false, "error": "[PERIKSA] effect stack tidak valid" });
    };
    match operation {
        "set" => match arguments.get("effects").and_then(Value::as_array) {
            Some(effects) => *stack = effects.clone(),
            None => {
                return json!({ "success": false, "error": "[PERIKSA] effects array wajib disediakan untuk set" })
            }
        },
        "add" => {
            let Some(effects) = arguments.get("effects").and_then(Value::as_array) else {
                return json!({ "success": false, "error": "[PERIKSA] effects array wajib disediakan untuk add" });
            };
            stack.extend(effects.iter().cloned());
        }
        "update" | "remove" => {
            let id = arguments
                .get("effect_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            let Some(index) = stack
                .iter()
                .position(|effect| effect.get("id").and_then(Value::as_str) == Some(id))
            else {
                return json!({ "success": false, "error": format!("[PERIKSA] effect '{}' tidak ditemukan", id) });
            };
            if operation == "remove" {
                stack.remove(index);
            } else if let Some(effect) = arguments.get("effect") {
                stack[index] = effect.clone();
            } else {
                return json!({ "success": false, "error": "[PERIKSA] effect object wajib disediakan untuk update" });
            }
        }
        _ => {
            return json!({ "success": false, "error": "[PERIKSA] operation harus set, add, update, remove" })
        }
    }
    match motion_core::migrate_universal_motion_json(doc) {
        Ok(doc) => {
            json!({ "success": true, "doc": serde_json::to_value(doc).unwrap_or(Value::Null) })
        }
        Err(error) => json!({ "success": false, "error": error }),
    }
}

pub fn execute_universal_motion(workspace_dir: &str, arguments: &Value) -> Value {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if action == "discover_capabilities" {
        return json!({
            "success": true,
            "catalog": crate::studio::motion_registry::discover_motion_engines().describe_capabilities_json(),
        });
    }

    if action == "orchestrate" {
        let Some(intent_val) = arguments.get("intent").cloned() else {
            return json!({ "success": false, "error": "[PERIKSA] Parameter 'intent' (SceneMotionIntent) wajib untuk action='orchestrate'" });
        };
        let intent: crate::studio::feature_selector::SceneMotionIntent =
            match serde_json::from_value(intent_val) {
                Ok(i) => i,
                Err(e) => {
                    return json!({ "success": false, "error": format!("[PERIKSA] Invalid intent: {e}") })
                }
            };
        let req = crate::studio::motion_orchestrator::OrchestrateMotionRequest {
            intent,
            duration_sec: arguments
                .get("durationSec")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            fps: arguments
                .get("fps")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
            sample_t: arguments.get("t").and_then(Value::as_f64).map(|v| v as f32),
            override_doc: arguments.get("doc").cloned(),
        };
        let should_compile = arguments
            .get("compile")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return if should_compile {
            let project = arguments.get("project").and_then(Value::as_str);
            let width = arguments
                .get("width")
                .and_then(Value::as_u64)
                .unwrap_or(1080) as u32;
            let height = arguments
                .get("height")
                .and_then(Value::as_u64)
                .unwrap_or(1920) as u32;
            match crate::studio::motion_orchestrator::orchestrate_and_compile_to_workspace(
                workspace_dir,
                project,
                req,
                width,
                height,
            ) {
                Ok((orchestrated, compiled)) => json!({
                    "success": true,
                    "orchestrated": orchestrated,
                    "compiled": compiled,
                }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        } else {
            match crate::studio::motion_orchestrator::orchestrate_motion(req) {
                Ok(orchestrated) => json!({ "success": true, "orchestrated": orchestrated }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        };
    }

    let Some(doc_val) = arguments.get("doc").cloned() else {
        return json!({ "success": false, "error": "[PERIKSA] Parameter 'doc' (Universal Motion JSON) wajib disediakan" });
    };

    match action.as_str() {
        "edit_effects" => edit_effect_stack(doc_val, arguments),
        "validate" => match motion_core::migrate_universal_motion_json(doc_val) {
            Ok(doc) => json!({
                "success": true,
                "schema": doc.schema,
                "schemaVersion": doc.schema_version,
                "duration": doc.duration,
                "fps": doc.fps,
                "domains": crate::studio::universal_interpreter::domain_summary(&doc),
            }),
            Err(e) => json!({ "success": false, "error": e }),
        },
        "evaluate" => {
            let t = arguments.get("t").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            match crate::studio::universal_interpreter::evaluate_universal_motion_json(doc_val, t) {
                Ok((doc, snapshot)) => json!({
                    "success": true,
                    "domains": crate::studio::universal_interpreter::domain_summary(&doc),
                    "snapshot": snapshot,
                }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        }
        "compile" => {
            let project = arguments.get("project").and_then(Value::as_str);
            let width = arguments
                .get("width")
                .and_then(Value::as_u64)
                .unwrap_or(1080) as u32;
            let height = arguments
                .get("height")
                .and_then(Value::as_u64)
                .unwrap_or(1920) as u32;
            match crate::studio::universal_interpreter::compile_universal_motion_to_workspace(
                workspace_dir,
                project,
                doc_val,
                width,
                height,
            ) {
                Ok(compiled) => json!({ "success": true, "compiled": compiled }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        }
        other => json!({
            "success": false,
            "error": format!("[PERIKSA] universal_motion action '{}' tidak valid (gunakan validate|evaluate|compile|edit_effects|discover_capabilities|orchestrate)", other)
        }),
    }
}
