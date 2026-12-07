//! U-28: Isolated Social & Aggregator Credential Vault (`tiktok`, `youtube`, `instagram`,
//! `buffer`, `publer`, `metricool`) backed by `cred_store` with strict secret masking.

use crate::cred_store::{
    get_credential, load_store_from_disk, remove_credential, set_credential, CredentialEntry,
};
use crate::paths::now_iso;
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const SOCIAL_PROVIDERS: &[&str] = &[
    "tiktok",
    "youtube",
    "instagram",
    "buffer",
    "publer",
    "metricool",
];

pub fn normalize_social_provider(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tiktok" | "tiktok (p0)" => Ok("tiktok"),
        "youtube" | "shorts" | "youtube shorts" => Ok("youtube"),
        "instagram" | "reels" | "instagram reels" => Ok("instagram"),
        "buffer" => Ok("buffer"),
        "publer" => Ok("publer"),
        "metricool" => Ok("metricool"),
        other => Err(format!(
            "[PERIKSA] Provider sosial '{}' tidak dikenal (nilai valid: [{}])",
            other,
            SOCIAL_PROVIDERS.join(", ")
        )),
    }
}

pub fn social_cred_key(provider: &str) -> String {
    format!("social:{}", provider)
}

pub fn mask_secret(secret: &str) -> String {
    let t = secret.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.len() <= 8 {
        return "••••••••".to_string();
    }
    format!("{}••••{}", &t[..4], &t[t.len() - 4..])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialAccountSummary {
    pub provider: String,
    pub connected: bool,
    pub handle: String,
    pub auth_method: String,
    pub token_preview: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectSocialAccountPayload {
    pub provider: String,
    pub handle: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub auth_method: Option<String>,
    pub expires_at: Option<u64>,
}

pub fn get_social_credential(provider: &str) -> Option<CredentialEntry> {
    let norm = normalize_social_provider(provider).ok()?;
    get_credential(&social_cred_key(norm))
}

pub fn list_social_account_summaries() -> Vec<SocialAccountSummary> {
    let store = load_store_from_disk();
    SOCIAL_PROVIDERS
        .iter()
        .map(|&prov| {
            let key = social_cred_key(prov);
            if let Some(entry) = store.entries.get(&key) {
                SocialAccountSummary {
                    provider: prov.to_string(),
                    connected: !entry.access_token.trim().is_empty(),
                    handle: entry.account_id.clone().unwrap_or_default(),
                    auth_method: entry
                        .account_info
                        .clone()
                        .unwrap_or_else(|| "api_key".to_string()),
                    token_preview: mask_secret(&entry.access_token),
                    updated_at: entry.updated_at.clone(),
                }
            } else {
                SocialAccountSummary {
                    provider: prov.to_string(),
                    connected: false,
                    handle: String::new(),
                    auth_method: String::new(),
                    token_preview: String::new(),
                    updated_at: String::new(),
                }
            }
        })
        .collect()
}

pub async fn handle_social_accounts_list() -> impl IntoResponse {
    let list = list_social_account_summaries();
    Json(json!({ "data": { "accounts": list } }))
}

pub async fn handle_social_account_connect(
    Json(payload): Json<ConnectSocialAccountPayload>,
) -> impl IntoResponse {
    let prov = match normalize_social_provider(&payload.provider) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let token = payload.access_token.as_deref().map(str::trim).unwrap_or("");
    if token.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("[PERIKSA] accessToken wajib diisi untuk menghubungkan provider '{}'", prov) })),
        )
            .into_response();
    }
    let handle = payload
        .handle
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('@') {
                s.to_string()
            } else {
                format!("@{}", s)
            }
        })
        .unwrap_or_else(|| format!("@{}", prov));
    let auth_method = payload
        .auth_method
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("api_key")
        .to_string();

    let key = social_cred_key(prov);
    let entry = CredentialEntry {
        source: key.clone(),
        access_token: token.to_string(),
        refresh_token: payload.refresh_token.filter(|s| !s.trim().is_empty()),
        expires_at: payload.expires_at,
        client_id: payload.client_id.filter(|s| !s.trim().is_empty()),
        client_secret: payload.client_secret.filter(|s| !s.trim().is_empty()),
        account_id: Some(handle.clone()),
        account_info: Some(auth_method.clone()),
        updated_at: now_iso(),
        ..Default::default()
    };
    set_credential(entry);
    let summary = SocialAccountSummary {
        provider: prov.to_string(),
        connected: true,
        handle,
        auth_method,
        token_preview: mask_secret(token),
        updated_at: now_iso(),
    };
    (StatusCode::OK, Json(json!({ "data": summary }))).into_response()
}

pub async fn handle_social_account_revoke(
    AxumPath(provider): AxumPath<String>,
) -> impl IntoResponse {
    let prov = match normalize_social_provider(&provider) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let key = social_cred_key(prov);
    let _ = remove_credential(&key);
    (
        StatusCode::OK,
        Json(json!({ "data": { "provider": prov, "revoked": true } })),
    )
        .into_response()
}

pub async fn handle_social_account_refresh(
    AxumPath(provider): AxumPath<String>,
) -> impl IntoResponse {
    let prov = match normalize_social_provider(&provider) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let Some(mut entry) = get_social_credential(prov) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("[PERIKSA] Provider '{}' belum terhubung di vault.", prov) })),
        )
            .into_response();
    };
    let Some(ref_tok) = entry.refresh_token.clone().filter(|s| !s.trim().is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("[PERIKSA] Provider '{}' memakai API key statis tanpa OAuth refreshToken.", prov) })),
        )
            .into_response();
    };
    let token_url = match prov {
        "tiktok" => "https://open.tiktokapis.com/v2/oauth/token/",
        "youtube" => "https://oauth2.googleapis.com/token",
        "instagram" => "https://graph.instagram.com/refresh_access_token",
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("[PERIKSA] Provider '{}' tidak mendukung OAuth token refresh.", prov) })),
            )
                .into_response();
        }
    };
    let client = reqwest::Client::new();
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", ref_tok.as_str()),
        ("client_id", entry.client_id.as_deref().unwrap_or("")),
        (
            "client_secret",
            entry.client_secret.as_deref().unwrap_or(""),
        ),
    ];
    match client.post(token_url).form(&form).send().await {
        Ok(resp) if resp.status().is_success() => {
            let v: serde_json::Value = resp.json().await.unwrap_or_default();
            if let Some(new_tok) = v.get("access_token").and_then(|x| x.as_str()) {
                entry.access_token = new_tok.to_string();
                entry.updated_at = now_iso();
                set_credential(entry.clone());
                return (
                    StatusCode::OK,
                    Json(json!({
                        "data": {
                            "provider": prov,
                            "refreshed": true,
                            "tokenPreview": mask_secret(new_tok)
                        }
                    })),
                )
                    .into_response();
            }
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("OAuth refresh {} tidak mengembalikan access_token.", prov) })),
            )
                .into_response()
        }
        Ok(resp) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("OAuth refresh {} ditolak dengan HTTP {}.", prov, resp.status()) })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("Gagal menghubungi endpoint OAuth refresh {}: {}", prov, e) })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_providers_and_masks_secrets_without_leak() {
        assert_eq!(normalize_social_provider("TikTok (P0)").unwrap(), "tiktok");
        assert_eq!(normalize_social_provider("reels").unwrap(), "instagram");
        assert_eq!(normalize_social_provider("shorts").unwrap(), "youtube");
        assert!(normalize_social_provider("unknown_net")
            .unwrap_err()
            .contains("[PERIKSA]"));

        let masked = mask_secret("sk_live_super_secret_token_9912");
        assert!(!masked.contains("super_secret"));
        assert!(masked.starts_with("sk_l"));
        assert!(masked.ends_with("9912"));
        assert_eq!(mask_secret("short"), "••••••••");
    }
}
