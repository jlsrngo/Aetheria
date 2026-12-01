//! `visual_search` — Zero-ML 256-bit Silhouette + Top-64 Palette Visual Reference Search tool.

use crate::paths::resolve_workspace_root;
use crate::studio::visual_hash::search_visual_references;
use crate::tool::path_guard::resolve_isolated_path;
use serde_json::{json, Value};

pub fn visual_search_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "visual_search",
            "description": "Search workspace extracted reference frames, img/, and skill assets using Zero-ML 256-bit silhouette + palette matching and optional BM25 keywords.",
            "parameters": {
                "type": "object",
                "properties": {
                    "queryImage": { "type": "string", "description": "Optional workspace-relative image path to find visually similar references" },
                    "queryText": { "type": "string", "description": "Optional BM25 keyword filter combined cleanly with visual similarity" },
                    "limit": { "type": "integer", "description": "Maximum ranked hits to return (1..=50, default 10)" }
                }
            }
        }
    })
}

pub fn execute_visual_search(workspace_dir: &str, args: &Value) -> Value {
    let ws_root = match resolve_workspace_root(Some(workspace_dir)) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let query_image_path = match args
        .get("queryImage")
        .or_else(|| args.get("query_image"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(rel) => match resolve_isolated_path(workspace_dir, rel) {
            Ok(p) => Some(p),
            Err(e) => return json!({ "ok": false, "error": e }),
        },
        None => None,
    };

    let query_text = args
        .get("queryText")
        .or_else(|| args.get("query_text"))
        .or_else(|| args.get("query"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(10) as usize;

    match search_visual_references(&ws_root, query_image_path.as_deref(), query_text, limit) {
        Ok(hits) => json!({ "ok": true, "count": hits.len(), "hits": hits }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}
