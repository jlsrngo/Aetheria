//! Zero-restart `aetheria-engine --mcp` Stdio <-> Streamable HTTP Bridge.
//!
//! Strict stdio rule: `stdout` carries ONLY line-delimited JSON-RPC 2.0 responses;
//! every diagnostic/log goes exclusively to `stderr`.
//! On every incoming JSON-RPC request line, re-reads `~/.aetheria/engine-info.json`
//! and `~/.aetheria/dev-server-password` (validating loopback target) so restarting the
//! main daemon never breaks active external MCP clients (Claude Code / Codex / Cursor).

use crate::paths::aetheria_dot_dir;
use crate::server_auth::init_server_credentials;
use crate::tool::profiles::McpScope;
use base64::Engine;
use serde_json::Value;
use std::io::{BufRead, Write};
use std::time::Duration;

fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.trim().to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

fn read_daemon_endpoint_and_auth() -> Option<(String, String)> {
    let dot = aetheria_dot_dir();
    let info_raw = std::fs::read_to_string(dot.join("engine-info.json")).ok()?;
    let info: Value = serde_json::from_str(&info_raw).ok()?;
    let host = info
        .get("hostname")
        .and_then(|v| v.as_str())
        .unwrap_or("127.0.0.1");
    if !is_loopback_host(host) {
        return None;
    }
    let port = info.get("port").and_then(|v| v.as_u64())?;
    if port == 0 || port > 65535 {
        return None;
    }
    let pw_raw = std::fs::read_to_string(dot.join("dev-server-password")).ok()?;
    let trimmed = pw_raw.trim();
    if !trimmed.contains(':') {
        return None;
    }
    let auth_header = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(trimmed.as_bytes())
    );
    Some((format!("http://{}:{}/mcp", host, port), auth_header))
}

async fn forward_line_to_mcp(
    client: &reqwest::Client,
    line: &str,
    workspace_override: Option<&str>,
    scope: McpScope,
    session_id: &mut Option<String>,
) -> Option<String> {
    let scope_hdr = match scope {
        McpScope::ReadOnly => "readonly",
        McpScope::StudioAuthor => "studio",
        McpScope::StudioRender => "render",
    };

    if let Some((url, auth)) = read_daemon_endpoint_and_auth() {
        let mut req = client
            .post(&url)
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .header("X-Aetheria-Mcp-Scope", scope_hdr);
        if let Some(ws) = workspace_override {
            req = req.header("X-Aetheria-Workspace", ws);
        }
        if let Some(ref sid) = session_id {
            req = req.header("Mcp-Session-Id", sid);
        }
        match req.body(line.to_string()).send().await {
            Ok(resp) => {
                if let Some(new_sid) = resp
                    .headers()
                    .get("mcp-session-id")
                    .and_then(|v| v.to_str().ok())
                {
                    *session_id = Some(new_sid.to_string());
                }
                let status = resp.status();
                let txt = resp.text().await.unwrap_or_default();
                if status.as_u16() == 202 || txt.trim().is_empty() {
                    return None;
                }
                return Some(txt);
            }
            Err(err) => {
                eprintln!("[aetheria-mcp] daemon forward unavailable ({}), using local in-process dispatch", err);
            }
        }
    }

    // In-process fallback when daemon is down or restarting (zero dropped calls)
    let (user, pass) = init_server_credentials();
    let local_auth = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", user, pass).as_bytes())
    );
    let mut headers = vec![
        ("Authorization".to_string(), local_auth),
        ("Content-Type".to_string(), "application/json".to_string()),
        ("X-Aetheria-Mcp-Scope".to_string(), scope_hdr.to_string()),
    ];
    if let Some(ws) = workspace_override {
        headers.push(("X-Aetheria-Workspace".to_string(), ws.to_string()));
    }
    if let Some(ref sid) = session_id {
        headers.push(("Mcp-Session-Id".to_string(), sid.clone()));
    }

    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use tower::ServiceExt;

    let mut req_builder = Request::builder().method("POST").uri("/mcp");
    for (k, v) in &headers {
        req_builder = req_builder.header(k.as_str(), v.as_str());
    }
    let req = match req_builder.body(Body::from(line.as_bytes().to_vec())) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[aetheria-mcp] failed building local MCP request: {e}");
            return None;
        }
    };
    let resp = match crate::mcp::router().oneshot(req).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[aetheria-mcp] local MCP dispatch failed: {e}");
            return None;
        }
    };
    let status = resp.status().as_u16();
    for (hk, hv) in resp.headers() {
        if hk.as_str().eq_ignore_ascii_case("mcp-session-id") {
            if let Ok(s) = hv.to_str() {
                if !s.trim().is_empty() {
                    *session_id = Some(s.to_string());
                }
            }
        }
    }
    let body = to_bytes(resp.into_body(), 16 * 1024 * 1024)
        .await
        .map(|b| b.to_vec())
        .unwrap_or_default();
    let txt = String::from_utf8_lossy(&body).trim().to_string();
    if status == 202 || txt.is_empty() {
        None
    } else {
        Some(txt)
    }
}

pub fn run_mcp_stdio_bridge(workspace_override: Option<String>, scope: McpScope) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed creating Tokio runtime for MCP stdio bridge");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .unwrap_or_default();

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out_lock = stdout.lock();
    let mut session_id: Option<String> = None;

    for raw_line in stdin.lock().lines() {
        let Ok(line) = raw_line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp_line) = rt.block_on(forward_line_to_mcp(
            &client,
            trimmed,
            workspace_override.as_deref(),
            scope,
            &mut session_id,
        )) {
            if let Ok(compact) =
                serde_json::from_str::<Value>(&resp_line).and_then(|v| serde_json::to_string(&v))
            {
                let _ = writeln!(out_lock, "{}", compact);
            } else {
                let _ = writeln!(out_lock, "{}", resp_line);
            }
            let _ = out_lock.flush();
        }
    }
}
