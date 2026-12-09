//! Active workspace knowledge loader (`{workspace}/.aetheria/knowledge.json`).

use crate::paths::{aetheria_dot_dir, normalize_workspace_path};
use serde_json::{json, Value};
use std::path::Path;

const MAIN_NODE_ID: &str = "main-ai-node";

fn is_visible(n: &Value) -> bool {
    n.get("id").and_then(|v| v.as_str()) != Some("aetheria-rulebook")
        && n.get("type").and_then(|v| v.as_str()) != Some("rules")
}

/// Active (AI-visible) knowledge nodes for prompt context.
pub fn get_active_knowledge_for_workspace(workspace_path: &str) -> Vec<Value> {
    let dir = if workspace_path.trim().is_empty() {
        let scratch = aetheria_dot_dir().join("scratch");
        let _ = std::fs::create_dir_all(&scratch);
        scratch.to_string_lossy().to_string()
    } else {
        workspace_path.to_string()
    };
    let path = Path::new(&normalize_workspace_path(&dir))
        .join(".aetheria")
        .join("knowledge.json");
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let parsed: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
    parsed
        .get("nodes")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|n| {
            n.get("id").and_then(|v| v.as_str()) != Some(MAIN_NODE_ID)
                && is_visible(n)
                && n.get("active").and_then(|v| v.as_bool()).unwrap_or(true)
        })
        .cloned()
        .collect()
}
