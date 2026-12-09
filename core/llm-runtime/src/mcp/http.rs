//! Streamable HTTP `/mcp` router (`POST`, `GET`, `DELETE`) with `Mcp-Session-Id`
//! and SSE `notifications/progress` + 15-second keepalive & disconnect abort handling.

use crate::mcp::protocol::{dispatch_mcp_rpc, rpc_error, JsonRpcRequest};
use crate::mcp::scope::parse_scope_from_headers;
use crate::paths::gen_id;
use crate::session::get_event_sender;
use crate::tool::profiles::McpScope;
use axum::{
    body::Body,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_stream::wrappers::UnboundedReceiverStream;

#[derive(Debug, Clone)]
struct McpSessionEntry {
    scope: McpScope,
    workspace: Option<String>,
}

static MCP_SESSIONS: OnceLock<Mutex<HashMap<String, McpSessionEntry>>> = OnceLock::new();

fn session_store() -> &'static Mutex<HashMap<String, McpSessionEntry>> {
    MCP_SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn workspace_from_headers(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-aetheria-workspace")
        .or_else(|| headers.get("x-aetheria-directory"))
        .or_else(|| headers.get("x-opencode-directory"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            h.abort();
        }
    }
}

pub fn router() -> Router {
    Router::new().route(
        "/mcp",
        post(handle_mcp_post)
            .get(handle_mcp_get)
            .delete(handle_mcp_delete),
    )
}

async fn handle_mcp_post(headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let req: JsonRpcRequest = match serde_json::from_value(body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(rpc_error(
                    Value::Null,
                    -32700,
                    format!("Parse error: {}", e),
                )),
            )
                .into_response();
        }
    };

    let incoming_sid = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut scope = parse_scope_from_headers(&headers);
    let mut ws_hint = workspace_from_headers(&headers);

    if let Some(ref sid) = incoming_sid {
        if let Ok(guard) = session_store().lock() {
            if let Some(entry) = guard.get(sid) {
                if headers.get("x-aetheria-mcp-scope").is_none() {
                    scope = entry.scope;
                }
                if ws_hint.is_none() {
                    ws_hint = entry.workspace.clone();
                }
            }
        }
    }

    let session_id = if req.method.trim() == "initialize" {
        let sid = incoming_sid.unwrap_or_else(|| gen_id("mcp"));
        if let Ok(mut guard) = session_store().lock() {
            guard.insert(
                sid.clone(),
                McpSessionEntry {
                    scope,
                    workspace: ws_hint.clone(),
                },
            );
        }
        sid
    } else {
        incoming_sid.unwrap_or_else(|| gen_id("mcp"))
    };

    let wants_sse = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("text/event-stream"));
    let progress_token = req
        .params
        .get("_meta")
        .and_then(|m| m.get("progressToken"))
        .cloned();

    let call_id = gen_id("mcp_call");

    if wants_sse && req.method.trim() == "tools/call" && progress_token.is_some() {
        let ptok = progress_token.unwrap_or(Value::Null);
        let (tx, rx) = mpsc::unbounded_channel::<Result<String, std::convert::Infallible>>();
        let mut bus_rx = get_event_sender().subscribe();
        let call_id_filter = call_id.clone();

        let worker = tokio::spawn(async move {
            let fut = dispatch_mcp_rpc(req, scope, ws_hint.as_deref(), &call_id);
            tokio::pin!(fut);
            let mut keepalive = tokio::time::interval(Duration::from_secs(15));
            keepalive.tick().await;
            loop {
                tokio::select! {
                    res = &mut fut => {
                        if let Some(rpc_val) = res {
                            let _ = tx.send(Ok(format!("data: {}\n\n", rpc_val)));
                        }
                        break;
                    }
                    evt = bus_rx.recv() => {
                        if let Ok(val) = evt {
                            let evt_type = val.pointer("/payload/type").and_then(|v| v.as_str());
                            let evt_cid = val.pointer("/payload/properties/callID").and_then(|v| v.as_str());
                            if evt_type == Some("session.next.tool.progress") && evt_cid == Some(call_id_filter.as_str()) {
                                let pct = val.pointer("/payload/properties/percent").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                let msg = val.pointer("/payload/properties/preview").and_then(|v| v.as_str()).unwrap_or("");
                                let notif = json!({
                                    "jsonrpc": "2.0",
                                    "method": "notifications/progress",
                                    "params": {
                                        "progressToken": ptok,
                                        "progress": pct,
                                        "total": 100,
                                        "message": msg
                                    }
                                });
                                let _ = tx.send(Ok(format!("data: {}\n\n", notif)));
                            }
                        }
                    }
                    _ = keepalive.tick() => {
                        if tx.send(Ok(": keepalive\n\n".to_string())).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        let mut drop_guard = Some(AbortOnDrop(Some(worker)));
        let stream = futures_util::stream::unfold(
            (UnboundedReceiverStream::new(rx), drop_guard.take()),
            |(mut s, guard)| async move {
                use futures_util::StreamExt;
                s.next().await.map(|item| (item, (s, guard)))
            },
        );

        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .header("mcp-session-id", session_id)
            .body(Body::from_stream(stream))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }

    match dispatch_mcp_rpc(req, scope, ws_hint.as_deref(), &call_id).await {
        Some(val) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header("mcp-session-id", session_id)
            .body(Body::from(val.to_string()))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => Response::builder()
            .status(StatusCode::ACCEPTED)
            .header("mcp-session-id", session_id)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::ACCEPTED.into_response()),
    }
}

async fn handle_mcp_get(headers: HeaderMap) -> Response {
    let sid = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| gen_id("mcp"));

    let (tx, rx) = mpsc::unbounded_channel::<Result<String, std::convert::Infallible>>();
    tokio::spawn(async move {
        let mut keepalive = tokio::time::interval(Duration::from_secs(15));
        loop {
            keepalive.tick().await;
            if tx.send(Ok(": keepalive\n\n".to_string())).is_err() {
                break;
            }
        }
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("mcp-session-id", sid)
        .body(Body::from_stream(UnboundedReceiverStream::new(rx)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn handle_mcp_delete(headers: HeaderMap) -> Response {
    if let Some(sid) = headers.get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        if let Ok(mut guard) = session_store().lock() {
            guard.remove(sid.trim());
        }
    }
    StatusCode::NO_CONTENT.into_response()
}
