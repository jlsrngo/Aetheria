//! Verified Project Context Inspection Tool (`get_project_context` — Pilar 9).

use crate::session::agent_turn::project_context::{
    build_project_context, retrieve_context, ContextDomain, ContextQuery,
};
use serde_json::{json, Value};

pub fn get_project_context_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "get_project_context",
            "description": "Return the verified, revision-tracked project context snapshot (or a task-specific slice across scene, rig, camera, timeline, assets, references, diagnostics). Call before planning or mutating workspace assets.",
            "parameters": {
                "type": "object",
                "properties": {
                    "domains": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional domain filter: scene, rig, camera, timeline, assets, references, diagnostics."
                    },
                    "entityIds": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional scene, rig, or asset IDs/paths to focus on."
                    },
                    "promptKeywords": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional task keywords used to auto-select relevant domains."
                    },
                    "maxTokens": {
                        "type": "integer",
                        "description": "Optional rough token budget to trim large asset/evidence arrays."
                    },
                    "full": {
                        "type": "boolean",
                        "description": "When true, returns the full ProjectContextSnapshot instead of a task slice."
                    }
                }
            }
        }
    })
}

pub fn execute_get_project_context(workspace_dir: &str, arguments: &Value) -> Value {
    let snapshot = build_project_context(workspace_dir);
    let want_full = arguments
        .get("full")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if want_full {
        return json!({
            "ok": true,
            "open": snapshot.project.open,
            "revision": snapshot.revision,
            "snapshot": snapshot,
        });
    }

    let domains = arguments
        .get("domains")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter_map(ContextDomain::parse)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let entity_ids = arguments
        .get("entityIds")
        .or_else(|| arguments.get("entity_ids"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let prompt_keywords = arguments
        .get("promptKeywords")
        .or_else(|| arguments.get("prompt_keywords"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let max_tokens = arguments
        .get("maxTokens")
        .or_else(|| arguments.get("max_tokens"))
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let slice = retrieve_context(
        &snapshot,
        &ContextQuery {
            domains,
            entity_ids,
            prompt_keywords,
            max_tokens,
        },
    );

    json!({
        "ok": true,
        "open": slice.open,
        "revision": slice.revision,
        "context": slice,
    })
}
