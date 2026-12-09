//! JSON-RPC 2.0 MCP message framing & scoped tool dispatcher.

use crate::mcp::scope::{enforce_mcp_tool_allowed, scoped_mcp_tools};
use crate::paths::resolve_workspace_root;
use crate::tool::execute_tool_call;
use crate::tool::profiles::McpScope;
use crate::ENGINE_VERSION;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JsonRpcRequest {
    #[serde(default = "default_jsonrpc")]
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_jsonrpc() -> String {
    "2.0".to_string()
}

pub fn rpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

pub fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

pub async fn dispatch_mcp_rpc(
    req: JsonRpcRequest,
    scope: McpScope,
    workspace_hint: Option<&str>,
    call_id: &str,
) -> Option<Value> {
    let method = req.method.trim();
    if method == "notifications/initialized" || method == "notifications/cancelled" {
        return None;
    }
    let id = match req.id {
        Some(v) if !v.is_null() => v,
        _ => return None,
    };

    let resp = match method {
        "initialize" => rpc_result(
            id,
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {
                    "tools": { "listChanged": false },
                    "logging": {}
                },
                "serverInfo": {
                    "name": "aetheria-engine",
                    "version": ENGINE_VERSION
                }
            }),
        ),
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(
            id,
            json!({
                "tools": scoped_mcp_tools(scope)
            }),
        ),
        "tools/call" => {
            let raw_name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if raw_name.trim().is_empty() {
                return Some(rpc_error(id, -32602, "Missing required params.name"));
            }
            let canonical = match enforce_mcp_tool_allowed(scope, raw_name) {
                Ok(c) => c,
                Err(reason) => return Some(rpc_error(id, -32602, reason)),
            };

            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            let ws_arg = args
                .get("workspaceDir")
                .or_else(|| args.get("workspace"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let ws_raw = ws_arg.or_else(|| workspace_hint.map(str::trim).filter(|s| !s.is_empty()));
            let ws_path = match resolve_workspace_root(ws_raw) {
                Ok(p) => p,
                Err(e) => return Some(rpc_error(id, -32602, e)),
            };
            let ws_str = ws_path.to_string_lossy().to_string();

            let caps = crate::tool::capability::capability_catalog();
            let mut dispatch_args = args;
            if let Some(cap) = caps.iter().find(|c| c.name == canonical) {
                let declared_props = cap
                    .input_schema
                    .get("properties")
                    .and_then(Value::as_object);
                if let Some(obj) = dispatch_args.as_object_mut() {
                    for routing_key in ["workspaceDir", "workspace"] {
                        if !declared_props.is_some_and(|p| p.contains_key(routing_key)) {
                            obj.remove(routing_key);
                        }
                    }
                }
                let ctx_snap =
                    crate::session::agent_turn::project_context::build_project_context(&ws_str);
                if let Err(err) = crate::tool::capability::validate_tool_call(
                    cap,
                    &dispatch_args,
                    &ctx_snap,
                    scope,
                ) {
                    let err_msg = err.to_string();
                    let structured = json!({
                        "ok": false,
                        "code": err.code(),
                        "error": err_msg,
                        "retryable": false
                    });
                    return Some(rpc_result(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": err_msg }],
                            "isError": true,
                            "structuredContent": structured
                        }),
                    ));
                }
            }

            let out =
                execute_tool_call("mcp", "mcp", call_id, canonical, &dispatch_args, &ws_str).await;
            let is_error = out.get("ok").and_then(|v| v.as_bool()) == Some(false)
                || out.get("error").and_then(|v| v.as_str()).is_some();
            let text = serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string());
            rpc_result(
                id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": is_error,
                    "structuredContent": out
                }),
            )
        }
        other => rpc_error(id, -32601, format!("Method not found: {}", other)),
    };
    Some(resp)
}
