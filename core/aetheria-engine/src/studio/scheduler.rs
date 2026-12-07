//! [STATUS: AKAN DIKEMBANGKAN — di-skip dari build default; aktifkan dengan `--features social`]
//! Studio background scheduler and auto-posting queue daemon.

use super::types::{CancelPostPayload, SchedulePostPayload, ScheduledPost};
use crate::paths::{aetheria_dot_dir, gen_id, now_ms};
use axum::{response::IntoResponse, Json};
use serde_json::json;
use std::sync::{OnceLock, RwLock};

static SCHEDULED_POSTS: OnceLock<RwLock<Vec<ScheduledPost>>> = OnceLock::new();

pub fn get_scheduled_posts_store() -> &'static RwLock<Vec<ScheduledPost>> {
    SCHEDULED_POSTS.get_or_init(|| {
        let file_path = aetheria_dot_dir().join("nexus_scheduled_posts.json");
        if file_path.exists() {
            if let Ok(content) = std::fs::read_to_string(&file_path) {
                if let Ok(loaded) = serde_json::from_str::<Vec<ScheduledPost>>(&content) {
                    return RwLock::new(loaded);
                }
            }
        }
        RwLock::new(Vec::new())
    })
}

pub fn save_scheduled_posts() {
    let posts = get_scheduled_posts_store()
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let file_path = aetheria_dot_dir().join("nexus_scheduled_posts.json");
    if let Ok(json) = serde_json::to_string_pretty(&*posts) {
        let _ = std::fs::write(file_path, json);
    }
}

pub fn start_scheduler_daemon() {
    tokio::spawn(async move {
        println!("[nexus-scheduler] Background Rolling-Queue Daemon active (30s polling)");
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;
            let now = now_ms();
            let due_posts: Vec<ScheduledPost> = {
                let guard = get_scheduled_posts_store()
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                let window_ids = super::social_publisher::compute_rolling_push_candidates(
                    &guard,
                    now,
                    super::social_publisher::ROLLING_WINDOW_MS,
                    super::social_publisher::MAX_ROLLING_SLOTS_PER_PLATFORM,
                );
                guard
                    .iter()
                    .filter(|p| {
                        window_ids.contains(&p.id)
                            && p.scheduled_time <= now
                            && p.next_retry_at.is_none_or(|nr| now >= nr)
                    })
                    .cloned()
                    .collect()
            };
            let mut updated = false;
            for post in due_posts {
                let res = super::social_publisher::publish_post_via_adapter(&post).await;
                let mut log_status = "published";
                let mut log_err: Option<String> = None;
                {
                    let mut guard = get_scheduled_posts_store()
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(item) = guard.iter_mut().find(|p| p.id == post.id) {
                        match &res {
                            Ok(_) => {
                                item.status = "published".to_string();
                                item.error = None;
                                item.next_retry_at = None;
                            }
                            Err(e) => {
                                item.retry_count = item.retry_count.saturating_add(1);
                                item.error = Some(e.clone());
                                log_err = Some(e.clone());
                                if item.retry_count < 3 {
                                    let backoff_ms = 60_000u64 * (1u64 << (item.retry_count - 1));
                                    item.status = "scheduled".to_string();
                                    item.next_retry_at = Some(now.saturating_add(backoff_ms));
                                    log_status = "retrying";
                                } else {
                                    item.status = "failed".to_string();
                                    item.next_retry_at = None;
                                    log_status = "failed";
                                }
                            }
                        }
                        updated = true;
                    }
                }
                crate::session::message::emit_event(
                    "global",
                    if res.is_ok() {
                        "studio.post_published"
                    } else {
                        "studio.post_log"
                    },
                    json!({
                        "id": post.id,
                        "title": post.title,
                        "platform": post.platform,
                        "status": log_status,
                        "error": log_err,
                        "timestamp": now
                    }),
                );
            }
            if updated {
                save_scheduled_posts();
            }
        }
    });
}

pub async fn handle_schedule_post(Json(payload): Json<SchedulePostPayload>) -> impl IntoResponse {
    let id = gen_id("post");
    let post = ScheduledPost {
        id: id.clone(),
        title: payload.title,
        video_path: payload.video_path,
        caption: payload.caption,
        tags: payload.tags,
        platform: payload.platform,
        scheduled_time: payload.scheduled_time,
        status: "scheduled".to_string(),
        error: None,
        created_at: now_ms(),
        retry_count: 0,
        next_retry_at: None,
    };

    {
        let mut posts = get_scheduled_posts_store()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        posts.push(post.clone());
    }
    save_scheduled_posts();

    Json(json!({
        "success": true,
        "data": post
    }))
}

pub async fn handle_schedule_list() -> impl IntoResponse {
    let posts = get_scheduled_posts_store()
        .read()
        .unwrap_or_else(|e| e.into_inner());
    Json(json!({
        "success": true,
        "data": &*posts
    }))
}

pub async fn handle_schedule_cancel(Json(payload): Json<CancelPostPayload>) -> impl IntoResponse {
    let mut posts = get_scheduled_posts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let initial_len = posts.len();
    posts.retain(|p| p.id != payload.id);
    let removed = posts.len() < initial_len;
    if removed {
        drop(posts);
        save_scheduled_posts();
    }
    Json(json!({
        "success": removed,
        "id": payload.id
    }))
}
