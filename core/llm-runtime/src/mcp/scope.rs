//! Scope policy for `/mcp` and `aetheria-engine --mcp` (Pilar 7B).
//!
//! Server-level enforcement guarantees `bash`, `codemode`, `task`, and `webfetch`
//! are never exposed in `tools/list` and never executable in `tools/call`.

use crate::tool::profiles::{
    check_tool_allowed_runtime, filter_tools_for_profile, McpScope, ToolProfile,
};
use crate::tool::{build_tool_definitions, json_repair::canonicalize_tool_name};
use axum::http::HeaderMap;
use serde_json::{json, Value};

pub fn parse_scope_from_headers(headers: &HeaderMap) -> McpScope {
    headers
        .get("x-aetheria-mcp-scope")
        .or_else(|| headers.get("mcp-scope"))
        .and_then(|v| v.to_str().ok())
        .map(McpScope::from_str_lossy)
        .unwrap_or(McpScope::StudioAuthor)
}

pub fn scoped_mcp_tools(scope: McpScope) -> Vec<Value> {
    let filtered =
        filter_tools_for_profile(ToolProfile::McpScoped(scope), build_tool_definitions());
    filtered
        .into_iter()
        .filter_map(|t| {
            let fn_obj = t.get("function")?;
            let name = fn_obj.get("name")?.as_str()?;
            let description = fn_obj
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let input_schema = fn_obj
                .get("parameters")
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            Some(json!({
                "name": name,
                "description": description,
                "inputSchema": input_schema
            }))
        })
        .collect()
}

pub fn enforce_mcp_tool_allowed<'a>(scope: McpScope, raw_name: &'a str) -> Result<&'a str, String> {
    let canonical = canonicalize_tool_name(raw_name);
    if matches!(canonical, "bash" | "codemode" | "task" | "webfetch") {
        return Err(format!(
            "MCP server policy denies high-risk tool '{}' (resolved from '{}')",
            canonical, raw_name
        ));
    }
    check_tool_allowed_runtime(ToolProfile::McpScoped(scope), canonical)?;
    Ok(canonical)
}
