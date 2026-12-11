//! `POST /api/studio/unified/evaluate` handler.
use crate::engine::unified_scene::UnifiedScene;
use axum::{http::StatusCode, response::IntoResponse, Json};
use glam::Vec3;
use serde_json::json;

use super::types::{BonePoseSummary, UnifiedEvaluateRequest, UnifiedEvaluateResponse};
use scene_core::scene_registry::scene_registry;

/// `POST /api/studio/unified/evaluate` — Evaluates poses, Jolt ground contact, and XPBD cloth at `timeS`.
pub async fn handle_unified_evaluate(Json(req): Json<UnifiedEvaluateRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedEvaluateResponse, String> {
        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let (ground_state, foot_y) = if req.step_physics {
            let vel = req
                .horizontal_vel
                .map(Vec3::from_array)
                .unwrap_or(Vec3::ZERO);
            let (gs, fy, _contacts) = scene.step_jolt_physics(15, 1.0 / 60.0, vel)?;
            (format!("{gs:?}"), fy)
        } else if let Some(ref ch) = scene.jolt_character {
            (format!("{:?}", ch.ground_state), ch.foot_y())
        } else {
            ("Disabled".to_string(), 0.0)
        };

        let cloth_max_displacement = if req.step_cloth {
            scene.step_cloth(req.time_s, 10, 1.0 / 60.0)?
        } else {
            0.0
        };

        let frame = scene.evaluate_at(req.time_s)?;
        let bone_poses = frame
            .poses
            .iter()
            .map(|(k, p)| {
                (
                    k.clone(),
                    BonePoseSummary {
                        head: p.world_head.to_array(),
                        tail: p.world_tail.to_array(),
                    },
                )
            })
            .collect();

        let body_capsules = UnifiedScene::compute_body_capsules_yup(&frame.poses);
        Ok(UnifiedEvaluateResponse {
            scene_id: req.scene_id,
            time_s: frame.time_s,
            motion_applied_bones: frame.motion_applied_bones,
            bone_poses,
            part_count: frame.parts.len(),
            ground_state,
            foot_y,
            cloth_max_displacement,
            cloth_bindings: scene.cloth_bindings.values().cloned().collect(),
            body_capsules,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => {
            (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response()
        }
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified evaluate worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
