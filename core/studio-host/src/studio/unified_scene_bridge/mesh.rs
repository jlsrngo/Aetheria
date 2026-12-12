//! `POST /api/studio/unified/mesh` handler.
use crate::engine::unified_scene::UnifiedScene;
use axum::{http::StatusCode, response::IntoResponse, Json};
use glam::Vec3;
use serde_json::json;
use std::collections::BTreeMap;

use super::types::{UnifiedMeshPartSnapshot, UnifiedMeshRequest, UnifiedMeshResponse};
use scene_core::scene_registry::scene_registry;

/// `POST /api/studio/unified/mesh` — Returns evaluated Y-up mesh buffers, per-part PBR scalars,
/// live body capsules, and pinned cloth targets for Studio's 60fps WebGL2 + `tinyNeDO` viewport.
pub async fn handle_unified_mesh(Json(req): Json<UnifiedMeshRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedMeshResponse, String> {
        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let frame = scene.evaluate_at(req.time_s)?;
        let rest_poses = scene
            .rig
            .as_ref()
            .map(|r| r.evaluate())
            .transpose()?
            .unwrap_or_default();
        let body_capsules = UnifiedScene::compute_body_capsules_yup(&frame.poses);

        let mut parts = Vec::with_capacity(scene.build_order.len());
        for id in &scene.build_order {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let nv = part.mesh_data.vertices.len();
            let mut positions = Vec::with_capacity(nv * 3);
            let mut normals = Vec::with_capacity(nv * 3);
            let mut uvs = Vec::with_capacity(nv * 2);
            let mut sum = [0.0f32; 3];
            for v in &part.mesh_data.vertices {
                positions.extend_from_slice(&v.pos);
                normals.extend_from_slice(&v.normal);
                uvs.extend_from_slice(&v.uv);
                sum[0] += v.pos[0];
                sum[1] += v.pos[1];
                sum[2] += v.pos[2];
            }
            let inv = if nv > 0 { 1.0 / (nv as f32) } else { 0.0 };
            let centroid = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
            parts.push(UnifiedMeshPartSnapshot {
                id: id.clone(),
                positions,
                normals,
                uvs,
                indices: part.mesh_data.indices.clone(),
                base_color: part.base_color,
                metallic: part.metallic,
                roughness: part.roughness,
                is_cloth: scene.cloth_bindings.contains_key(id),
                centroid,
            });
        }

        // Compute live Y-up pin targets for every attached cloth entity so browser tinyNeDO follows bone motion.
        let mut cloth_pin_targets = BTreeMap::new();
        for (cid, spec) in &scene.cloth_bindings {
            let delta_z = match (
                frame.poses.get(&spec.parent_bone),
                rest_poses.get(&spec.parent_bone),
            ) {
                (Some(cur), Some(rest)) => cur.world_head - rest.world_head,
                _ => Vec3::ZERO,
            };
            let delta_yup = crate::engine::bridges::forma_bridge::z_up_to_y_up(
                geometry::core::math::Vec3::new(
                    delta_z.x as f64,
                    delta_z.y as f64,
                    delta_z.z as f64,
                ),
            );
            let targets: Vec<[f32; 3]> = spec
                .pinned_vertices
                .iter()
                .filter_map(|&vi| spec.rest_positions_yup.get(vi).copied())
                .map(|p| {
                    [
                        p[0] + delta_yup[0],
                        p[1] + delta_yup[1],
                        p[2] + delta_yup[2],
                    ]
                })
                .collect();
            cloth_pin_targets.insert(cid.clone(), targets);
        }

        Ok(UnifiedMeshResponse {
            scene_id: req.scene_id,
            time_s: frame.time_s,
            parts,
            body_capsules,
            cloth_pin_targets,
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
            Json(json!({ "success": false, "error": format!("Unified mesh worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
