//! `POST /api/studio/unified/render` and `render-video` handlers.
use crate::engine::unified_scene::RenderBackend;
use crate::tool::render::{render_registered_scene_video_sync, UnifiedRenderVideoRequest};
use axum::{http::StatusCode, response::IntoResponse, Json};
use base64::Engine as _;
use glam::Vec3;
use render_gpu::renderer::{RenderProfile, RigRenderer};
use serde_json::json;
use std::time::Instant;

use super::types::{UnifiedRenderRequest, UnifiedRenderResponse};
use scene_core::scene_registry::{
    build_studio_camera, cached_rig_renderer, compute_frame_target_yup, scene_registry,
};

/// `POST /api/studio/unified/render` — Renders an RGBA PNG preview via `wgpu` (`AetheriaWgpu`)
/// or optional offline CPU `JolteonCpu` backend.
pub async fn handle_unified_render(Json(req): Json<UnifiedRenderRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedRenderResponse, String> {
        let t0 = Instant::now();
        let width = req.width.unwrap_or(320).clamp(64, 1280);
        let height = req.height.unwrap_or(384).clamp(64, 1280);
        let use_jolteon = req.backend.as_deref().is_some_and(|b| {
            b.eq_ignore_ascii_case("jolteon") || b.eq_ignore_ascii_case("jolteon_cpu")
        });

        let light_dir = Vec3::new(0.42, 0.74, 0.54).normalize();

        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;
        if let Some(ref profile) = req.render_profile {
            scene.render_profile = Some(super::types::parse_render_profile(profile)?);
        }

        let clear = if req.transparent_background {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            scene.visual_style.background_color
        };

        let frame_for_cam = scene.evaluate_at(req.time_s)?;
        let auto_target = compute_frame_target_yup(&frame_for_cam);
        let camera = build_studio_camera(
            req.camera_orbit_deg,
            req.camera_pitch_deg,
            req.camera_distance,
            req.camera_pan,
            auto_target,
        );

        let (rgba, summary, backend_label) = if use_jolteon {
            let spp = req.spp.unwrap_or(1);
            let (_frame, rgba, sum) = scene.render_frame_with_backend(
                RenderBackend::JolteonCpu {
                    path_traced: req.path_traced,
                    spp,
                },
                None,
                width,
                height,
                &camera,
                req.time_s,
                clear,
                light_dir,
            )?;
            (rgba, sum, "jolteon_cpu".to_string())
        } else {
            let mut renderer_guard = cached_rig_renderer()
                .lock()
                .map_err(|_| "Unified wgpu renderer lock poisoned".to_string())?;
            if renderer_guard.is_none() {
                let mut r = RigRenderer::new()?;
                r.set_render_profile(RenderProfile::NprV2);
                *renderer_guard = Some(r);
            }
            let renderer = renderer_guard
                .as_mut()
                .ok_or_else(|| "Unified wgpu renderer unavailable".to_string())?;
            let (_frame, rgba, sum) = scene.render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(renderer),
                width,
                height,
                &camera,
                req.time_s,
                clear,
                light_dir,
            )?;
            (
                rgba,
                sum.or_else(|| Some(renderer.adapter_summary().to_string())),
                "wgpu".to_string(),
            )
        };

        let png_bytes = render_gpu::encode_rgba_png(width, height, rgba)?;
        let png_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        Ok(UnifiedRenderResponse {
            scene_id: req.scene_id,
            time_s: req.time_s,
            width,
            height,
            backend: backend_label,
            png_base64,
            backend_summary: summary,
            render_ms: t0.elapsed().as_millis() as u64,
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
            Json(json!({ "success": false, "error": format!("Unified render worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/render-video` — Renders an animated 3D `UnifiedScene` directly to an
/// H.264 MP4 video via `render-gpu` (`wgpu`) or `render-cpu` + FFmpeg (+ optional audio tracks).
pub async fn handle_unified_render_video(
    Json(req): Json<UnifiedRenderVideoRequest>,
) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || render_registered_scene_video_sync(req)).await;
    match result {
        Ok(Ok(data)) => (StatusCode::OK, Json(json!({ "success": true, "data": data }))).into_response(),
        Ok(Err((status, err))) => (status, Json(json!({ "success": false, "error": err }))).into_response(),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified 3D video worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
