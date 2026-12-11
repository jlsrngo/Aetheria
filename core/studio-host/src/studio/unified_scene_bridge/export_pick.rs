//! `POST /api/studio/unified/export` and `pick` handlers.
use crate::engine::bridges::glb_reader::LoadedGltfModel;
use crate::engine::bridges::jolteon_bridge::pick_meshes_with_jolteon_bvh;
use crate::paths::{contains_path, resolve_workspace_root};
use crate::tool::path_guard::resolve_isolated_path;
use axum::{http::StatusCode, response::IntoResponse, Json};
use base64::Engine as _;
use serde_json::json;

use super::types::{
    UnifiedExportRequest, UnifiedExportResponse, UnifiedPickRequest, UnifiedPickResponse,
};
use scene_core::scene_registry::{build_studio_camera, compute_frame_target_yup, scene_registry};

/// `POST /api/studio/unified/export` — Exports glTF 2.0 `.glb` (rigged rest or posed frame),
/// validates roundtrip via `LoadedGltfModel`, and optionally saves inside the isolated workspace.
pub async fn handle_unified_export(Json(req): Json<UnifiedExportRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<(StatusCode, serde_json::Value), String> {
        let format = req
            .format
            .as_deref()
            .unwrap_or("glb")
            .trim()
            .to_ascii_lowercase();

        let bytes = {
            let reg = scene_registry()
                .lock()
                .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
            let scene = reg
                .get(&req.scene_id)
                .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;
            if format == "posed_glb" {
                scene.export_evaluated_frame_glb_bytes(req.time_s)?
            } else {
                scene.export_glb_bytes()?
            }
        };

        let loaded = LoadedGltfModel::load_from_bytes(&bytes, "unified_export.glb")
            .map_err(|e| format!("GLB roundtrip validation failed: {e}"))?;
        let mesh_count = loaded.meshes.len();
        let primitive_count: usize = loaded.meshes.iter().map(|m| m.primitives.len()).sum();

        if let Some(rel_out) = req
            .output_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    return Ok((
                        StatusCode::BAD_REQUEST,
                        json!({ "success": false, "error": e }),
                    ));
                }
            };
            let ws_str = ws_root.to_string_lossy().to_string();
            let target = match resolve_isolated_path(&ws_str, rel_out) {
                Ok(p) if contains_path(&ws_root, &p) => p,
                Ok(_) | Err(_) => {
                    return Ok((
                        StatusCode::FORBIDDEN,
                        json!({
                            "success": false,
                            "error": format!("Export path '{}' escapes isolated workspace", rel_out)
                        }),
                    ));
                }
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create export parent directory: {e}"))?;
            }
            std::fs::write(&target, &bytes)
                .map_err(|e| format!("Failed to write GLB export: {e}"))?;

            let resp = UnifiedExportResponse {
                scene_id: req.scene_id,
                format,
                byte_length: bytes.len(),
                mesh_count,
                primitive_count,
                validated: true,
                saved_path: Some(target.to_string_lossy().to_string()),
                glb_base64: None,
            };
            return Ok((StatusCode::OK, json!({ "success": true, "data": resp })));
        }

        let resp = UnifiedExportResponse {
            scene_id: req.scene_id,
            format,
            byte_length: bytes.len(),
            mesh_count,
            primitive_count,
            validated: true,
            saved_path: None,
            glb_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
        };
        Ok((StatusCode::OK, json!({ "success": true, "data": resp })))
    })
    .await;

    match result {
        Ok(Ok((status, val))) => (status, Json(val)).into_response(),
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
            Json(json!({ "success": false, "error": format!("Unified export worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/pick` — Performs exact perspective ray-triangle picking against
/// evaluated character meshes at `timeS` so clicking inside the Studio viewport selects a 3D part.
pub async fn handle_unified_pick(Json(req): Json<UnifiedPickRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedPickResponse, String> {
        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let frame = scene.evaluate_at(req.time_s)?;
        let auto_target = compute_frame_target_yup(&frame);
        let camera = build_studio_camera(
            req.camera_orbit_deg,
            req.camera_pitch_deg,
            req.camera_distance,
            req.camera_pan,
            auto_target,
        );
        let aspect = req.aspect.unwrap_or(384.0 / 448.0).clamp(0.25, 4.0);
        let forward = (camera.target - camera.eye).normalize_or_zero();
        let right = forward.cross(camera.up).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let half_h = (camera.fov_deg.to_radians() * 0.5).tan();
        let half_w = half_h * aspect;
        let ndc_x = req.u.clamp(0.0, 1.0) * 2.0 - 1.0;
        let ndc_y = 1.0 - req.v.clamp(0.0, 1.0) * 2.0;
        let ray_dir = (forward + right * (ndc_x * half_w) + up * (ndc_y * half_h)).normalize();

        let named_meshes: Vec<(&str, &render_gpu::mesh::MeshData)> = scene
            .build_order
            .iter()
            .filter_map(|id| frame.parts.get(id).map(|p| (id.as_str(), &p.mesh_data)))
            .collect();
        let hit = pick_meshes_with_jolteon_bvh(&named_meshes, camera.eye, ray_dir);
        let (best_id, hit_point, distance) = match hit {
            Some((id, t)) => (
                Some(id),
                Some((camera.eye + ray_dir * t).to_array()),
                Some(t),
            ),
            None => (None, None, None),
        };
        Ok(UnifiedPickResponse {
            entity_id: best_id,
            hit_point,
            distance,
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response(),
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
            Json(json!({ "success": false, "error": format!("Unified pick worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
