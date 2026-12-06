//! Studio HTTP routes and shared deterministic bake cache for Blender P0/Intent physics (`G-04`, `G-06`).

use aetheria_render::{
    compile_physics_intent_json, evaluate_physics_intent_cached, PhysicsBakeCache,
    PhysicsSceneSpec, PhysicsStepFrame,
};
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

fn shared_cache() -> &'static Mutex<PhysicsBakeCache> {
    static CACHE: OnceLock<Mutex<PhysicsBakeCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PhysicsBakeCache::default()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsBakeRequest {
    #[serde(default)]
    pub intent: Option<Value>,
    #[serde(default)]
    pub scene: Option<PhysicsSceneSpec>,
    #[serde(default)]
    pub duration_sec: Option<f32>,
    #[serde(default)]
    pub fps: Option<f32>,
    #[serde(default)]
    pub scrub_times: Option<Vec<f32>>,
    #[serde(default)]
    pub invalidate: bool,
}

/// Shared evaluation helper used by both `/api/studio/physics/intent` and the `physics_intent` agent tool.
pub fn evaluate_intent_with_shared_cache(raw: Value) -> Result<Value, String> {
    let intent_kind = raw
        .get("intent")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(intent_kind.as_str(), "cloth" | "soft_body" | "softbody") {
        let res = aetheria_render::physics_intent::evaluate_deformable_intent_json(raw)?;
        return serde_json::to_value(&res)
            .map_err(|e| format!("[PERIKSA] failed serializing deformable physics result: {}", e));
    }
    let mut guard = shared_cache()
        .lock()
        .map_err(|_| "[PERIKSA] physics bake cache lock poisoned".to_string())?;
    let res = evaluate_physics_intent_cached(raw, Some(&mut *guard))?;
    serde_json::to_value(&res).map_err(|e| format!("[PERIKSA] failed serializing physics result: {}", e))
}

/// `POST /api/studio/physics/intent` — strict declarative physics-only LLM route.
pub async fn handle_physics_intent(Json(raw): Json<Value>) -> impl IntoResponse {
    match evaluate_intent_with_shared_cache(raw) {
        Ok(val) => {
            let mut obj = match val {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            };
            obj.insert("ok".to_string(), Value::Bool(true));
            (StatusCode::OK, Json(Value::Object(obj)))
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

/// `POST /api/studio/physics/bake` — bakes a scene or intent deterministically and serves scrubbed samples.
pub async fn handle_physics_bake(Json(req): Json<PhysicsBakeRequest>) -> impl IntoResponse {
    let result: Result<Value, String> = (|| {
        let (scene, duration_sec, sample_fps) = if let Some(intent_val) = req.intent {
            let (_kind, s, dur, fps) = compile_physics_intent_json(intent_val)?;
            (s, dur, fps)
        } else {
            let s = req.scene.ok_or_else(|| {
                "[PERIKSA] /api/studio/physics/bake requires `intent` or `scene`".to_string()
            })?;
            (s, req.duration_sec.unwrap_or(2.0), req.fps.unwrap_or(30.0))
        };

        let mut guard = shared_cache()
            .lock()
            .map_err(|_| "[PERIKSA] physics bake cache lock poisoned".to_string())?;
        if req.invalidate {
            guard.clear();
        }
        let (bake, cache_hit) = guard.get_or_bake(&scene, duration_sec, sample_fps)?;
        let scrubbed: Vec<PhysicsStepFrame> = req
            .scrub_times
            .as_ref()
            .map(|times| times.iter().map(|&t| bake.sample_at(t)).collect())
            .unwrap_or_default();

        Ok(json!({
            "ok": true,
            "simMode": if cache_hit { "baked_playback" } else { "live_cpu_baked" },
            "bakeKey": bake.key,
            "cacheHit": cache_hit,
            "solverVersion": bake.solver_version,
            "durationSec": bake.duration_sec,
            "sampleFps": bake.sample_fps,
            "frames": bake.frames,
            "scrubbed": scrubbed,
            "contactEvents": bake.contact_events,
        }))
    })();

    match result {
        Ok(val) => (StatusCode::OK, Json(val)),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}
