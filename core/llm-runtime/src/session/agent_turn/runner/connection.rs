//! Provider connection resolution (base URL, API key, HTTP client) for a turn.

use serde_json::Value;

pub(crate) struct TurnConnection {
    pub(crate) is_local_bridge: bool,
    pub(crate) base_url: String,
    pub(crate) api_key: String,
    pub(crate) client: reqwest::Client,
}

pub(crate) async fn resolve_provider_connection(
    session_id: &str,
    provider_id: &str,
    current_provider_id: &str,
    cfg: &Value,
) -> TurnConnection {
    let is_local_bridge = provider_id == "antigravity" || provider_id == "local-cli";
    let mut base_url = cfg
        .pointer(&format!("/provider/{}/options/baseURL", provider_id))
        .or_else(|| cfg.pointer(&format!("/provider/{}/api/url", provider_id)))
        .or_else(|| cfg.pointer(&format!("/provider/{}/api", provider_id)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/options/baseURL", provider_id)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/api/url", provider_id)))
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| {
            if provider_id == "9router" {
                "http://127.0.0.1:20128/v1".to_string()
            } else {
                crate::bridge::get_bridge_base_url()
            }
        });
    if is_local_bridge {
        let active_port = crate::bridge::ensure_bridge_running().await;
        base_url = format!("http://127.0.0.1:{}/v1", active_port);
    }

    let mut api_key = cfg
        .pointer(&format!("/provider/{}/options/apiKey", provider_id))
        .or_else(|| cfg.pointer(&format!("/provider/{}/request/body/apiKey", provider_id)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/options/apiKey", provider_id)))
        .or_else(|| cfg.pointer(&format!("/providers/{}/request/body/apiKey", provider_id)))
        .and_then(|v| v.as_str())
        .unwrap_or("local-cli-bridge")
        .to_string();

    crate::session::session::with_store(|store| {
        if let Some(sm) = store.sessions.get(session_id).and_then(|s| s.get("model")) {
            if let Some(u) = sm
                .get("baseURL")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                base_url = u.trim_end_matches('/').to_string();
            }
            if let Some(k) = sm
                .get("apiKey")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                api_key = k.to_string();
            }
        }
    });

    let request_timeout_ms = cfg
        .pointer(&format!(
            "/provider/{}/options/timeout",
            current_provider_id
        ))
        .or_else(|| {
            cfg.pointer(&format!(
                "/providers/{}/options/timeout",
                current_provider_id
            ))
        })
        .or_else(|| {
            cfg.pointer(&format!(
                "/providers/{}/settings/timeout",
                current_provider_id
            ))
        })
        .and_then(|v| v.as_u64())
        .filter(|&ms| ms >= 50)
        .unwrap_or(180_000);
    // Use per-read idle timeout instead of total wall timeout so long high-output streams
    // (e.g. 50 KB+ code writes taking >140s) stay alive as long as bytes are streaming.
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .read_timeout(std::time::Duration::from_millis(request_timeout_ms))
        .build()
        .unwrap_or_default();

    TurnConnection {
        is_local_bridge,
        base_url,
        api_key,
        client,
    }
}
