//! Local-CLI Authentication, OAuth, Token Harvest, Sign-In & Refresh HTTP Handlers.

use crate::bridge::LOCAL_CLI_BRIDGE_PORT;
use crate::cred_store::{
    clear_logged_out, get_all_credentials, get_oauth_status, harvest_all,
    refresh_credential_source, register_local_cli_to_config, remove_credential,
    start_oauth_session,
};
use axum::{
    extract::Path as AxumPath,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

pub async fn handle_local_cli_login(Json(body): Json<Value>) -> Response {
    let target = body.get("target").and_then(|v| v.as_str()).unwrap_or("");
    match target {
        "antigravity-logout" => {
            remove_credential("antigravity");
            Json(json!({
                "data": { "success": true, "message": "Signed out from Antigravity." }
            }))
            .into_response()
        }
        "opencode-logout" => {
            remove_credential("opencode");
            Json(json!({
                "data": { "success": true, "message": "Signed out from OpenCode." }
            }))
            .into_response()
        }
        "claude" | "codex" | "opencode-terminal" | "antigravity-cli" => {
            let source_to_clear = match target {
                "antigravity-cli" => "antigravity",
                "opencode-terminal" => "opencode",
                other => other,
            };
            clear_logged_out(source_to_clear);
            let cmd_str = match target {
                "claude" => "claude",
                "codex" => "codex",
                "opencode-terminal" => "opencode auth login",
                "antigravity-cli" => "agy login",
                _ => "cmd",
            };
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "start", "cmd", "/k", cmd_str])
                    .spawn();
            }
            Json(json!({
                "data": {
                    "success": true,
                    "message": format!("Launched '{}' in terminal window.", cmd_str)
                }
            }))
            .into_response()
        }
        _ => Json(json!({
            "data": {
                "success": true,
                "message": "Built-in Rust Local-CLI Bridge is active."
            }
        }))
        .into_response(),
    }
}

pub async fn handle_local_cli_oauth_start(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(|v| v.as_str())
        .unwrap_or("kiro");
    let open_browser = body
        .get("openBrowser")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    match start_oauth_session(target, open_browser).await {
        Ok(data) => Json(json!({ "data": data })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e, "data": { "status": "error", "message": e } })),
        )
            .into_response(),
    }
}

pub async fn handle_local_cli_oauth_status(Json(body): Json<Value>) -> Response {
    let req_id = body.get("requestId").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(st) = get_oauth_status(req_id) {
        Json(json!({
            "data": {
                "requestId": st.request_id,
                "target": st.target,
                "status": st.status,
                "message": st.message,
                "authUrl": st.auth_url
            }
        }))
        .into_response()
    } else {
        Json(json!({
            "data": {
                "requestId": req_id,
                "target": "unknown",
                "status": "error",
                "message": "OAuth session not found"
            }
        }))
        .into_response()
    }
}

pub async fn handle_local_cli_refresh(Json(body): Json<Value>) -> Response {
    let target = body
        .get("source")
        .or_else(|| body.get("target"))
        .and_then(|v| v.as_str());
    let action = body
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("refresh");

    if action == "logout" {
        if let Some(t) = target {
            remove_credential(t);
            register_local_cli_to_config(LOCAL_CLI_BRIDGE_PORT);
            return Json(json!({
                "ok": true,
                "data": { "success": true, "message": format!("Signed out from {}.", t) }
            }))
            .into_response();
        }
    }

    harvest_all();
    let creds = get_all_credentials();
    let mut results = serde_json::Map::new();
    let mut any_ok = false;
    for (src, entry) in creds {
        if let Some(t) = target {
            if t != src {
                continue;
            }
        }
        let ok = refresh_credential_source(&src, &entry).await.is_some();
        if ok {
            any_ok = true;
        }
        results.insert(src, Value::Bool(ok));
    }
    register_local_cli_to_config(LOCAL_CLI_BRIDGE_PORT);
    Json(json!({
        "ok": true,
        "results": results,
        "data": {
            "success": any_ok || target.is_none(),
            "message": if any_ok {
                "Token refreshed successfully."
            } else if target.is_some() {
                "Failed to refresh token. Please sign in again."
            } else {
                "Credentials re-harvested."
            }
        }
    }))
    .into_response()
}

pub async fn handle_local_cli_delete(AxumPath(source): AxumPath<String>) -> Response {
    let removed = remove_credential(&source);
    register_local_cli_to_config(LOCAL_CLI_BRIDGE_PORT);
    Json(json!({ "ok": removed })).into_response()
}
