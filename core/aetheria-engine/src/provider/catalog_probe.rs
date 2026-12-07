//! Live Provider Health, Model-Fetch & Connectivity Test HTTP Handlers.

use super::config::read_aetheria_config;
use crate::bridge::LOCAL_CLI_BRIDGE_PORT;
use crate::cred_store::register_local_cli_to_config;
use axum::{
    extract::Path as AxumPath,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

pub async fn handle_ui_provider_id_test(
    AxumPath(pid): AxumPath<String>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
    let cfg = read_aetheria_config();
    let base_url = cfg
        .pointer(&format!("/provider/{}/options/baseURL", pid))
        .or_else(|| cfg.pointer(&format!("/provider/{}/api/url", pid)))
        .or_else(|| cfg.pointer(&format!("/provider/{}/api", pid)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/options/baseURL", pid)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/api/url", pid)))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let api_key = cfg
        .pointer(&format!("/provider/{}/options/apiKey", pid))
        .or_else(|| cfg.pointer(&format!("/provider/{}/request/body/apiKey", pid)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/options/apiKey", pid)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/request/body/apiKey", pid)))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .or_else(|| {
            cfg.pointer(&format!("/provider/{}/defaultModel", pid))
                .and_then(|v| v.as_str())
        })
        .or_else(|| {
            cfg.pointer(&format!("/provider/{}/models", pid))
                .and_then(|v| v.as_object())
                .and_then(|m| m.keys().next().map(|s| s.as_str()))
        })
        .unwrap_or("kiro/auto")
        .to_string();
    let prompt = body
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("Reply with one short line confirming this provider connection is working.")
        .to_string();

    run_provider_chat_test(&base_url, &api_key, &model, &prompt).await
}

pub async fn run_provider_chat_test(
    base_url: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Response {
    let base = base_url.trim_end_matches('/');
    if base.is_empty() {
        return Json(json!({
            "ok": false,
            "error": "baseURL is required",
            "data": {
                "success": false,
                "status": 400,
                "error": "baseURL is required",
                "prompt": prompt,
                "model": model
            }
        }))
        .into_response();
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .unwrap_or_default();

    let mut req = client
        .post(format!("{}/chat/completions", base))
        .header("Content-Type", "application/json")
        .json(&json!({
            "model": model,
            "messages": [{ "role": "user", "content": prompt }],
            "max_tokens": 128,
            "stream": false
        }));
    if !api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", api_key));
    }

    match req.send().await {
        Ok(r) => {
            let status_code = r.status().as_u16();
            if r.status().is_success() {
                let data: Value = r.json().await.unwrap_or_else(|_| json!({}));
                let reply = data
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Connected!")
                    .to_string();
                Json(json!({
                    "ok": true,
                    "data": {
                        "success": true,
                        "status": status_code,
                        "reply": reply,
                        "prompt": prompt,
                        "model": model
                    }
                }))
                .into_response()
            } else {
                let err_txt = r.text().await.unwrap_or_default();
                Json(json!({
                    "ok": false,
                    "error": format!("HTTP {}: {}", status_code, err_txt),
                    "data": {
                        "success": false,
                        "status": status_code,
                        "error": format!("HTTP {}: {}", status_code, err_txt),
                        "prompt": prompt,
                        "model": model
                    }
                }))
                .into_response()
            }
        }
        Err(e) => Json(json!({
            "ok": false,
            "error": e.to_string(),
            "data": {
                "success": false,
                "status": 500,
                "error": e.to_string(),
                "prompt": prompt,
                "model": model
            }
        }))
        .into_response(),
    }
}

pub async fn handle_providers_fetch_models(Json(body): Json<Value>) -> Response {
    let base_url = body
        .get("baseUrl")
        .or_else(|| body.get("baseURL"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    let api_key = body.get("apiKey").and_then(|v| v.as_str()).unwrap_or("");
    if base_url.is_empty() {
        return Json(json!({ "data": { "models": [] } })).into_response();
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let mut req = client.get(format!("{}/models", base_url));
    if !api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", api_key));
    }
    let mut models = Vec::new();
    if let Ok(r) = req.send().await {
        if let Ok(data) = r.json::<Value>().await {
            if let Some(arr) = data.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        models.push(Value::String(id.to_string()));
                    }
                }
            }
        }
    }
    Json(json!({ "data": { "models": models } })).into_response()
}

pub async fn handle_providers_status() -> Response {
    register_local_cli_to_config(LOCAL_CLI_BRIDGE_PORT);
    let cfg = read_aetheria_config();
    let mut list = Vec::new();
    if let Some(prov_map) = cfg.get("provider").and_then(|v| v.as_object()) {
        for (pid, pval) in prov_map {
            let api_key = pval
                .pointer("/options/apiKey")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let base_url = pval
                .pointer("/options/baseURL")
                .or_else(|| pval.get("api"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let masked = if api_key.len() > 8 {
                format!("{}••••{}", &api_key[..4], &api_key[api_key.len() - 4..])
            } else if !api_key.is_empty() {
                "••••••••".to_string()
            } else {
                String::new()
            };
            let models: Vec<String> = pval
                .get("models")
                .and_then(|v| v.as_object())
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            list.push(json!({
                "id": pid,
                "name": pval.get("name").and_then(|v| v.as_str()).unwrap_or(pid),
                "connected": !api_key.is_empty() || !base_url.is_empty(),
                "baseURL": base_url,
                "maskedKey": masked,
                "models": models
            }));
        }
    }
    Json(json!({
        "providers": list,
        "activeModel": cfg.get("model").and_then(|v| v.as_str()).unwrap_or("")
    }))
    .into_response()
}

pub async fn handle_providers_test(Json(body): Json<Value>) -> Response {
    let base_url = body
        .get("baseUrl")
        .or_else(|| body.get("baseURL"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    let api_key = body.get("apiKey").and_then(|v| v.as_str()).unwrap_or("");
    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("gpt-4o");
    let prompt = body
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("Reply with one short line confirming this provider connection is working.");

    if body.get("model").is_some() || body.get("prompt").is_some() {
        return run_provider_chat_test(base_url, api_key, model, prompt).await;
    }

    if base_url.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "baseURL is required" })),
        )
            .into_response();
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let mut req = client.get(format!("{}/models", base_url));
    if !api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", api_key));
    }
    match req.send().await {
        Ok(r) if r.status().is_success() => Json(json!({
            "ok": true,
            "data": { "success": true, "status": 200, "reply": "Connected", "prompt": prompt, "model": model }
        }))
        .into_response(),
        Ok(r) => Json(json!({
            "ok": false,
            "error": format!("Status {}", r.status()),
            "data": { "success": false, "status": r.status().as_u16(), "error": format!("Status {}", r.status()), "prompt": prompt, "model": model }
        }))
        .into_response(),
        Err(e) => Json(json!({
            "ok": false,
            "error": e.to_string(),
            "data": { "success": false, "status": 500, "error": e.to_string(), "prompt": prompt, "model": model }
        }))
        .into_response(),
    }
}
