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
                        "enum": ["validate", "evaluate", "compile"],
                        "description": "Operation to perform on the Universal Motion JSON."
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
                    "height": { "type": "integer", "description": "Optional stage height (default 1920)." }
                },
                "required": ["action", "doc"]
            }
        }
    })
}

pub fn execute_universal_motion(workspace_dir: &str, arguments: &Value) -> Value {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let Some(doc_val) = arguments.get("doc").cloned() else {
        return json!({ "success": false, "error": "[PERIKSA] Parameter 'doc' (Universal Motion JSON) wajib disediakan" });
    };

    match action.as_str() {
        "validate" => match aetheria_motion::migrate_universal_motion_json(doc_val) {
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
            let width = arguments.get("width").and_then(Value::as_u64).unwrap_or(1080) as u32;
            let height = arguments.get("height").and_then(Value::as_u64).unwrap_or(1920) as u32;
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
            "error": format!("[PERIKSA] universal_motion action '{}' tidak valid (gunakan validate|evaluate|compile)", other)
        }),
    }
}
