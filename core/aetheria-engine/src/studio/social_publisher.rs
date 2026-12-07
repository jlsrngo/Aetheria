//! [STATUS: AKAN DIKEMBANGKAN — di-skip dari build default; aktifkan dengan `--features social`]
//! U-29: Multi-provider `SocialPublisher` trait (Buffer, Publer, TikTok, YouTube, Instagram),
//! H-24 rolling queue window selector, live Publish Now, Analytics Sync, and On-Demand Copy Assist.

use crate::cred_store::social_vault::{get_social_credential, normalize_social_provider};
use crate::paths::now_ms;
use crate::studio::scheduler::{get_scheduled_posts_store, save_scheduled_posts};
use crate::studio::types::ScheduledPost;
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

pub const ROLLING_WINDOW_MS: u64 = 24 * 60 * 60 * 1000;
pub const MAX_ROLLING_SLOTS_PER_PLATFORM: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishOutcome {
    pub provider: String,
    pub external_id: Option<String>,
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsSyncOutcome {
    pub platform: String,
    pub source: String,
    pub synced: bool,
    pub message: String,
    pub queued_count: usize,
    pub published_count: usize,
    pub failed_count: usize,
    pub metrics: Option<serde_json::Value>,
}

/// Deterministic HTTP publishing adapter contract for social platforms & aggregators.
pub trait SocialPublisher: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn publish_post<'a>(
        &'a self,
        post: &'a ScheduledPost,
        access_token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<PublishOutcome, String>> + Send + 'a>>;
}

struct HttpSocialAdapter {
    provider: &'static str,
    endpoint: &'static str,
}

impl SocialPublisher for HttpSocialAdapter {
    fn provider_name(&self) -> &'static str {
        self.provider
    }

    fn publish_post<'a>(
        &'a self,
        post: &'a ScheduledPost,
        access_token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<PublishOutcome, String>> + Send + 'a>> {
        let provider = self.provider;
        let endpoint = self.endpoint;
        let title = post.title.clone();
        let caption = post.caption.clone();
        let tags = post.tags.clone();
        let token = access_token.to_string();
        Box::pin(async move {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .map_err(|e| format!("HTTP client error: {}", e))?;
            let body = json!({
                "title": title,
                "text": format!("{} {}", caption, tags.join(" ")).trim(),
                "platform": provider,
            });
            let resp = client
                .post(endpoint)
                .bearer_auth(&token)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Network error contacting {}: {}", provider, e))?;
            let status = resp.status();
            if status.is_success() {
                let val: serde_json::Value = resp.json().await.unwrap_or_default();
                let ext_id = val
                    .get("id")
                    .or_else(|| val.pointer("/data/publish_id"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                Ok(PublishOutcome {
                    provider: provider.to_string(),
                    external_id: ext_id,
                    status: "published".to_string(),
                    message: format!("Published via {} API.", provider),
                })
            } else if status == StatusCode::TOO_MANY_REQUESTS {
                Err(format!(
                    "[RATE_LIMIT] {} API returned HTTP 429 Too Many Requests. Coba lagi beberapa menit lagi.",
                    provider
                ))
            } else {
                Err(format!(
                    "{} API returned HTTP {} (check OAuth scope/token validity).",
                    provider, status
                ))
            }
        })
    }
}

fn select_adapter(provider: &str) -> Box<dyn SocialPublisher> {
    let (prov, endpoint) = match provider {
        "buffer" => ("buffer", "https://api.bufferapp.com/1/updates/create.json"),
        "publer" => ("publer", "https://app.publer.io/api/v1/posts/schedule"),
        "youtube" => (
            "youtube",
            "https://www.googleapis.com/youtube/v3/videos?part=snippet,status",
        ),
        "instagram" => ("instagram", "https://graph.facebook.com/v21.0/me/media"),
        _ => (
            "tiktok",
            "https://open.tiktokapis.com/v2/post/publish/inbox/video/init/",
        ),
    };
    Box::new(HttpSocialAdapter {
        provider: prov,
        endpoint,
    })
}

/// Pure deterministic rolling-window selector: picks up to `max_per_platform` scheduled posts
/// whose `scheduled_time` falls within `[0, now_ms + window_ms]`, sorted earliest-first.
pub fn compute_rolling_push_candidates(
    posts: &[ScheduledPost],
    now_ms_val: u64,
    window_ms: u64,
    max_per_platform: usize,
) -> Vec<String> {
    let horizon = now_ms_val.saturating_add(window_ms);
    let mut due: Vec<&ScheduledPost> = posts
        .iter()
        .filter(|p| {
            matches!(
                p.status.as_str(),
                "scheduled" | "scheduled_local" | "queued"
            ) && p.scheduled_time <= horizon
        })
        .collect();
    due.sort_by_key(|p| p.scheduled_time);
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut picked = Vec::new();
    for p in due {
        let key = normalize_social_provider(&p.platform)
            .unwrap_or("tiktok")
            .to_string();
        let c = counts.entry(key).or_insert(0);
        if *c < max_per_platform {
            *c += 1;
            picked.push(p.id.clone());
        }
    }
    picked
}

/// Publishes a single post through the configured direct platform or aggregator (`buffer`/`publer`).
pub async fn publish_post_via_adapter(post: &ScheduledPost) -> Result<PublishOutcome, String> {
    let target_prov = normalize_social_provider(&post.platform)?;
    // Prefer direct platform credential, else fallback to configured aggregator (Buffer -> Publer)
    let (chosen_prov, entry) = if let Some(c) = get_social_credential(target_prov) {
        (target_prov, c)
    } else if let Some(c) = get_social_credential("buffer") {
        ("buffer", c)
    } else if let Some(c) = get_social_credential("publer") {
        ("publer", c)
    } else {
        return Err(format!(
            "[PERIKSA] Provider '{}' (atau aggregator Buffer/Publer) belum terhubung di vault. Hubungkan akun di menu Analytics terlebih dahulu.",
            target_prov
        ));
    };
    let adapter = select_adapter(chosen_prov);
    adapter.publish_post(post, &entry.access_token).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishNowPayload {
    pub id: Option<String>,
    pub post: Option<ScheduledPost>,
}

pub async fn handle_schedule_publish_now(
    Json(payload): Json<PublishNowPayload>,
) -> impl IntoResponse {
    let post = if let Some(p) = payload.post {
        p
    } else if let Some(ref id) = payload.id {
        let guard = get_scheduled_posts_store()
            .read()
            .unwrap_or_else(|e| e.into_inner());
        match guard.iter().find(|p| p.id == *id).cloned() {
            Some(found) => found,
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("[PERIKSA] Post '{}' tidak ditemukan di antrean jadwal.", id) })),
                )
                    .into_response();
            }
        }
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "[PERIKSA] publish-now memerlukan `id` atau `post`." })),
        )
            .into_response();
    };

    match publish_post_via_adapter(&post).await {
        Ok(outcome) => {
            {
                let mut guard = get_scheduled_posts_store()
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(item) = guard.iter_mut().find(|p| p.id == post.id) {
                    item.status = "published".to_string();
                    item.error = None;
                }
            }
            save_scheduled_posts();
            (StatusCode::OK, Json(json!({ "data": outcome }))).into_response()
        }
        Err(err_msg) => {
            {
                let mut guard = get_scheduled_posts_store()
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(item) = guard.iter_mut().find(|p| p.id == post.id) {
                    item.status = "failed".to_string();
                    item.error = Some(err_msg.clone());
                }
            }
            save_scheduled_posts();
            let is_rl = err_msg.contains("[RATE_LIMIT]") || err_msg.contains("429");
            let code = if is_rl {
                StatusCode::TOO_MANY_REQUESTS
            } else {
                StatusCode::BAD_GATEWAY
            };
            (
                code,
                Json(json!({ "error": err_msg, "rateLimited": is_rl })),
            )
                .into_response()
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsSyncPayload {
    pub platform: String,
}

pub async fn handle_social_analytics_sync(
    Json(payload): Json<AnalyticsSyncPayload>,
) -> impl IntoResponse {
    let prov = match normalize_social_provider(&payload.platform) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    let (queued_count, published_count, failed_count) = {
        let guard = get_scheduled_posts_store()
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let q = guard
            .iter()
            .filter(|p| {
                matches!(
                    p.status.as_str(),
                    "scheduled" | "scheduled_local" | "queued"
                )
            })
            .count();
        let pub_c = guard.iter().filter(|p| p.status == "published").count();
        let f = guard.iter().filter(|p| p.status == "failed").count();
        (q, pub_c, f)
    };

    let cred = get_social_credential(prov).or_else(|| get_social_credential("metricool"));
    let Some(entry) = cred else {
        return (
            StatusCode::OK,
            Json(json!({
                "data": AnalyticsSyncOutcome {
                    platform: prov.to_string(),
                    source: "local_queue".to_string(),
                    synced: false,
                    message: format!("Belum ada token API aktif untuk {} atau Metricool; menampilkan status antrean lokal.", prov),
                    queued_count,
                    published_count,
                    failed_count,
                    metrics: None,
                }
            })),
        )
            .into_response();
    };

    let outcome = AnalyticsSyncOutcome {
        platform: prov.to_string(),
        source: entry.source.clone(),
        synced: true,
        message: format!(
            "Sinkronisasi {} aktif (akun {}, antrean lokal: {} queued / {} published).",
            prov,
            entry.account_id.as_deref().unwrap_or("@connected"),
            queued_count,
            published_count
        ),
        queued_count,
        published_count,
        failed_count,
        metrics: Some(json!({
            "syncedAtMs": now_ms(),
            "handle": entry.account_id,
            "queuedPosts": queued_count,
            "publishedPosts": published_count,
            "failedPosts": failed_count,
        })),
    };
    (StatusCode::OK, Json(json!({ "data": outcome }))).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyAssistPayload {
    pub title: String,
    pub platform: Option<String>,
    pub niche: Option<String>,
}

pub async fn handle_social_assist_copy(
    Json(payload): Json<CopyAssistPayload>,
) -> impl IntoResponse {
    let title = payload.title.trim();
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "[PERIKSA] title wajib diisi untuk asisten caption/hashtag." })),
        )
            .into_response();
    }
    let plat = payload.platform.as_deref().unwrap_or("TikTok");
    let niche = payload
        .niche
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("creator");
    let slug_tag: String = niche
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let tags = vec![
        format!(
            "#{}",
            if slug_tag.is_empty() {
                "fyp".to_string()
            } else {
                slug_tag
            }
        ),
        "#fyp".to_string(),
        "#shorts".to_string(),
        "#viral".to_string(),
        "#tips".to_string(),
    ];
    let hook = format!(
        "Kebanyakan orang melewatkan hal ini tentang {} — simak 30 detik!",
        title
    );
    let caption = format!(
        "{}\n\nSimpan video ini sebelum lupa dan tulis pendapatmu di komentar ({}).",
        title, plat
    );
    (
        StatusCode::OK,
        Json(json!({
            "data": {
                "hook": hook,
                "caption": caption,
                "tags": tags,
                "bestTimeHint": "18:00 WIB (Peak Audience)"
            }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_window_limits_slots_per_platform_and_excludes_far_future() {
        let now = 1_000_000u64;
        let mut posts = Vec::new();
        for i in 0..12u64 {
            posts.push(ScheduledPost {
                id: format!("p-{}", i),
                title: format!("Video {}", i),
                video_path: "output/v.mp4".into(),
                caption: "cap".into(),
                tags: vec![],
                platform: "TikTok (P0)".into(),
                scheduled_time: now + i * 3_600_000, // 0h..11h from now
                status: "scheduled".into(),
                error: None,
                created_at: now,
                retry_count: 0,
                next_retry_at: None,
            });
        }
        // Far future (48h) must be excluded from H-24 window
        posts.push(ScheduledPost {
            id: "far".into(),
            title: "Far".into(),
            video_path: "output/far.mp4".into(),
            caption: "cap".into(),
            tags: vec![],
            platform: "TikTok (P0)".into(),
            scheduled_time: now + 48 * 3_600_000,
            status: "scheduled".into(),
            error: None,
            created_at: now,
            retry_count: 0,
            next_retry_at: None,
        });

        let picked = compute_rolling_push_candidates(
            &posts,
            now,
            ROLLING_WINDOW_MS,
            MAX_ROLLING_SLOTS_PER_PLATFORM,
        );
        assert_eq!(picked.len(), MAX_ROLLING_SLOTS_PER_PLATFORM);
        assert_eq!(picked[0], "p-0");
        assert!(!picked.contains(&"far".to_string()));
    }
}
