//! Thin agent tool directly delegating `aetheria.universal-motion/v1` validation,
//! evaluation, and effect-stack editing to `motion-core` (sole motion authority).

use serde_json::{json, Value};

pub fn universal_motion_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "universal_motion",
            "description": "Validate, evaluate at time t, edit effect stacks, or apply an `aetheria.universal-motion/v1` JSON document directly to a registered 3D `UnifiedScene` via `motion-core`.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["validate", "evaluate", "edit_effects", "apply"],
                        "description": "Operation executed directly by `motion-core` (`apply` compiles and bakes `doc` into a registered `UnifiedScene` via `sceneId`)."
                    },
                    "doc": {
                        "type": "object",
                        "description": "Universal Motion JSON document (`aetheria.universal-motion/v1`)."
                    },
                    "sceneId": {
                        "type": "string",
                        "description": "Required when action is `apply`: registered `UnifiedScene` ID from `rig_studio`."
                    },
                    "duration": {
                        "type": "number",
                        "description": "Optional bake duration in seconds when action is `apply` (defaults to `doc.duration`)."
                    },
                    "t": {
                        "type": "number",
                        "description": "Sample timestamp in seconds when action is `evaluate` (default 0.0)."
                    },
                    "target": { "type": "string", "enum": ["object", "timeline"], "description": "Effect stack owner for edit_effects." },
                    "target_id": { "type": "string", "description": "Owner ID for edit_effects." },
                    "operation": { "type": "string", "enum": ["set", "add", "update", "remove"], "description": "Effect stack operation." },
                    "effect": { "type": "object", "description": "EffectSpec for add/update." },
                    "effects": { "type": "array", "items": { "type": "object" }, "description": "Replacement stack for set, or EffectSpecs for add." },
                    "effect_id": { "type": "string", "description": "Effect ID for update/remove." }
                },
                "required": ["action", "doc"]
            }
        }
    })
}

fn edit_effect_stack(mut doc: Value, arguments: &Value) -> Value {
    let target = arguments.get("target").and_then(Value::as_str).unwrap_or("");
    let target_id = arguments
        .get("target_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let operation = arguments
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("");
    if target_id.trim().is_empty() {
        return json!({ "success": false, "error": "[CHECK] target_id is required" });
    }
    let Some(owners) = (match target {
        "object" => doc.get_mut("objects"),
        "timeline" => doc.get_mut("timeline"),
        _ => return json!({ "success": false, "error": "[CHECK] target must be object or timeline" }),
    })
    .and_then(Value::as_array_mut) else {
        return json!({ "success": false, "error": "[CHECK] target array not found" });
    };
    let Some(owner) = owners
        .iter_mut()
        .find(|owner| owner.get("id").and_then(Value::as_str) == Some(target_id))
    else {
        return json!({ "success": false, "error": format!("[CHECK] target '{}' not found", target_id) });
    };
    let Some(owner) = owner.as_object_mut() else {
        return json!({ "success": false, "error": "[CHECK] invalid target object" });
    };
    let Some(stack) = owner
        .entry("effects")
        .or_insert_with(|| json!([]))
        .as_array_mut()
    else {
        return json!({ "success": false, "error": "[CHECK] invalid effect stack" });
    };
    match operation {
        "set" => match arguments.get("effects").and_then(Value::as_array) {
            Some(effects) => *stack = effects.clone(),
            None => {
                return json!({ "success": false, "error": "[CHECK] effects array is required for set" })
            }
        },
        "add" => {
            let Some(effects) = arguments.get("effects").and_then(Value::as_array) else {
                return json!({ "success": false, "error": "[CHECK] effects array is required for add" });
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
                return json!({ "success": false, "error": format!("[CHECK] effect '{}' not found", id) });
            };
            if operation == "remove" {
                stack.remove(index);
            } else if let Some(effect) = arguments.get("effect") {
                stack[index] = effect.clone();
            } else {
                return json!({ "success": false, "error": "[CHECK] effect object is required for update" });
            }
        }
        _ => {
            return json!({ "success": false, "error": "[CHECK] operation must be set, add, update, or remove" })
        }
    }
    match motion::migrate_universal_motion_json(doc) {
        Ok(doc) => {
            json!({ "success": true, "doc": serde_json::to_value(doc).unwrap_or(Value::Null) })
        }
        Err(error) => json!({ "success": false, "error": error }),
    }
}

/// Deterministic animation telemetry for LLM inspection (K-MOT13): action
/// inventory with durations/slots, NLA/driver/marker counts, camera cuts.
fn animation_summary(doc: &motion::UniversalMotionDoc) -> Value {
    json!({
        "actions": doc.actions.iter().map(|a| json!({
            "id": a.id,
            "durationS": a.duration_s(),
            "slots": a.slot_ids(),
        })).collect::<Vec<_>>(),
        "nlaTrackEntities": doc.nla_tracks.len(),
        "fcurveChannels": doc.fcurve_channels.len(),
        "drivers": doc.drivers.len(),
        "markers": doc.markers.len(),
        "cameraCuts": doc.markers.iter().filter(|m| m.kind == motion::MarkerKind::CameraCut).count(),
    })
}

pub fn execute_universal_motion(_workspace_dir: &str, arguments: &Value) -> Value {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let Some(doc_val) = arguments.get("doc").cloned() else {
        return json!({ "success": false, "error": "[CHECK] Parameter 'doc' (Universal Motion JSON) is required" });
    };

    match action.as_str() {
        "edit_effects" => edit_effect_stack(doc_val, arguments),
        "validate" => match motion::migrate_universal_motion_json(doc_val) {
            Ok(doc) => json!({
                "success": true,
                "schema": doc.schema,
                "schemaVersion": doc.schema_version,
                "duration": doc.duration,
                "fps": doc.fps,
                "domains": motion::domain_summary(&doc),
                "animation": animation_summary(&doc),
            }),
            Err(e) => json!({ "success": false, "error": e }),
        },
        "evaluate" => {
            let t = arguments.get("t").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            match motion::evaluate_universal_motion_json(doc_val, t) {
                Ok((doc, snapshot)) => json!({
                    "success": true,
                    "domains": motion::domain_summary(&doc),
                    "snapshot": snapshot,
                }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        }
        "apply" => {
            let Some(scene_id) = arguments
                .get("sceneId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({ "success": false, "error": "[CHECK] Parameter 'sceneId' is required when action is 'apply'" });
            };
            let migrated = match motion::migrate_universal_motion_json(doc_val) {
                Ok(d) => d,
                Err(e) => return json!({ "success": false, "error": e }),
            };
            let duration_s = arguments
                .get("duration")
                .and_then(Value::as_f64)
                .map(|d| d as f32)
                .unwrap_or(migrated.duration)
                .max(0.1);
            let domains = motion::domain_summary(&migrated);
            let doc_json = match serde_json::to_string(&migrated) {
                Ok(s) => s,
                Err(e) => return json!({ "success": false, "error": e.to_string() }),
            };
            match scene_core::scene_registry::with_unified_scene_mut(scene_id, |scene| {
                scene.set_motion_doc(&doc_json, duration_s)
            }) {
                Ok(frames) => json!({
                    "success": true,
                    "sceneId": scene_id,
                    "duration": duration_s,
                    "bakedFrames": frames,
                    "domains": domains,
                    "animation": animation_summary(&migrated),
                    "output": format!("Applied Universal Motion document to UnifiedScene '{}' ({} baked frames, {:.2}s).", scene_id, frames, duration_s)
                }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        }
        other => json!({
            "success": false,
            "error": format!("[CHECK] invalid universal_motion action '{}' (use validate|evaluate|edit_effects|apply)", other)
        }),
    }
}
