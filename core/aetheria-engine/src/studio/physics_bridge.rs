//! Studio HTTP routes for deterministic CPU physics powered by `motion-core::physics`.
//!
//! Physics simulation is strictly owned by `motion-core` (pure CPU, deterministic),
//! completely decoupled from `aetheria-render` (GPU renderer).

use axum::{http::StatusCode, response::IntoResponse, Json};
use glam::Vec3;
use motion_core::jolt_physics::{BodyCreationSettings, JoltPhysicsSystem};
use motion_core::physics::ClothSim;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsBakeRequest {
    #[serde(default)]
    pub intent: Option<Value>,
    #[serde(default)]
    pub duration_sec: Option<f32>,
    #[serde(default)]
    pub fps: Option<f32>,
}

/// Evaluates a declarative physics intent payload using `motion-core::physics` (`PhysicsWorld` / `ClothSim`).
pub fn evaluate_intent_with_shared_cache(raw: Value) -> Result<Value, String> {
    let intent_kind = raw
        .get("intent")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "drop".to_string());
    let duration_sec = raw
        .get("durationSec")
        .or_else(|| raw.get("duration"))
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(1.5)
        .clamp(0.1, 10.0);
    let fps = raw
        .get("fps")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(30.0)
        .clamp(12.0, 120.0);
    let steps = ((duration_sec * fps).round() as usize).max(1);
    let dt = 1.0 / fps;

    if matches!(intent_kind.as_str(), "cloth" | "soft_body" | "softbody") {
        let mut cloth = ClothSim::new_grid(Vec3::new(0.0, 2.0, 0.0), 6, 6, 0.2);
        let wind = Vec3::new(1.5, 0.0, 0.0);
        for _ in 0..steps {
            cloth.step(dt, Vec3::new(0.0, -9.81, 0.0) + wind, 4);
        }
        let positions: Vec<[f32; 3]> = cloth.positions.iter().map(|p| p.to_array()).collect();
        return Ok(json!({
            "solver": "motion-core::physics::ClothSim",
            "backend": "motion-core::xpbd_softbody::XpbdSoftBody",
            "intent": intent_kind,
            "durationSec": duration_sec,
            "sampleFps": fps,
            "particleCount": positions.len(),
            "finalPositions": positions,
        }));
    }

    let mut world = JoltPhysicsSystem::new();
    world.add_body(BodyCreationSettings::static_plane("floor", Vec3::Y, 0.0));
    let start_y = raw
        .get("height")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(2.0)
        .max(0.2);
    let mass = raw
        .get("mass")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(1.0)
        .max(0.05);
    let radius = raw
        .get("radius")
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .unwrap_or(0.25)
        .max(0.05);
    let body_id = world.add_body(BodyCreationSettings::dynamic_sphere(
        "object",
        Vec3::new(0.0, start_y, 0.0),
        radius,
        mass,
    ));
    if intent_kind == "throw" || intent_kind == "toss" {
        world.set_linear_velocity(body_id, Vec3::new(2.5, 3.0, 0.0));
    }

    let mut frames = Vec::with_capacity(steps);
    for i in 0..steps {
        world.update(dt);
        if let Some(b) = world.body(body_id) {
            frames.push(json!({
                "t": (i + 1) as f32 * dt,
                "pos": b.position.to_array(),
                "vel": b.linear_velocity.to_array(),
            }));
        }
    }

    Ok(json!({
        "solver": "motion-core::jolt_physics::JoltPhysicsSystem",
        "intent": intent_kind,
        "durationSec": duration_sec,
        "sampleFps": fps,
        "frames": frames,
    }))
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

/// `POST /api/studio/physics/bake` — bakes a physics intent deterministically via `motion-core`.
pub async fn handle_physics_bake(Json(req): Json<PhysicsBakeRequest>) -> impl IntoResponse {
    let mut payload = req.intent.unwrap_or_else(|| json!({ "intent": "drop" }));
    if let Some(obj) = payload.as_object_mut() {
        if let Some(dur) = req.duration_sec {
            obj.insert("durationSec".to_string(), json!(dur));
        }
        if let Some(fps) = req.fps {
            obj.insert("fps".to_string(), json!(fps));
        }
    }
    match evaluate_intent_with_shared_cache(payload) {
        Ok(val) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "simMode": "motion_core_cpu_baked",
                "result": val,
            })),
        ),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}
