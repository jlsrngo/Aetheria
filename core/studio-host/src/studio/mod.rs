//! Aetheria Studio — Thin UI ↔ Engine HTTP/IPC Bridge (`crate::studio`).
//!
//! Strictly connects Studio UI (`apps/`) to:
//! - Core 3D Engine Orchestrator (`crate::engine`: `UnifiedScene`, Construction IR, Motion, Physics, Kernels)
//! - Native 3D Project Registry & Scene Manifests (`crate::film`)
//! - Workspace assets, media streaming, GPU telemetry, and Studio presets/skills.
//!
//! Contains ZERO domain kernels (geometry, rigging, motion, physics, material, rendering).

pub mod assets;
pub mod engine_routes;
pub mod gpu;
pub mod media_stream;
pub mod presets;
pub mod types;
pub mod unified_scene_bridge;
pub mod viewport;

use axum::{
    routing::{get, post},
    Router,
};

pub use types::{GpuTelemetry, NexusStaticFile};

pub fn router() -> Router {
    Router::new()
        // 1. Unified 3D Engine Bridge (Construction -> Sculta -> Hullyeah -> BoneDry -> Motion -> Material -> Jolteon/wgpu Render -> GLB)
        .route(
            "/api/studio/unified/build",
            post(unified_scene_bridge::handle_unified_build),
        )
        .route(
            "/api/studio/unified/evaluate",
            post(unified_scene_bridge::handle_unified_evaluate),
        )
        .route(
            "/api/studio/unified/render",
            post(unified_scene_bridge::handle_unified_render),
        )
        .route(
            "/api/studio/unified/render-video",
            post(unified_scene_bridge::handle_unified_render_video),
        )
        .route(
            "/api/studio/unified/export",
            post(unified_scene_bridge::handle_unified_export),
        )
        .route(
            "/api/studio/unified/pick",
            post(unified_scene_bridge::handle_unified_pick),
        )
        .route(
            "/api/studio/unified/edit",
            post(unified_scene_bridge::handle_unified_edit),
        )
        .route(
            "/api/studio/unified/mesh",
            post(unified_scene_bridge::handle_unified_mesh),
        )
        .route(
            "/api/studio/viewport/models",
            get(viewport::handle_viewport_models),
        )
        .route(
            "/api/studio/viewport/render",
            post(viewport::handle_viewport_render),
        )
        .route(
            "/api/studio/construction/build",
            post(engine_routes::handle_universal_construction_build),
        )
        .route(
            "/api/studio/kernels/grammars",
            get(engine_routes::handle_get_kernel_grammars),
        )
        .route(
            "/api/studio/kernels/evaluate",
            post(engine_routes::handle_evaluate_compositional_scene),
        )
        .route(
            "/api/studio/motion/sample",
            post(engine_routes::handle_post_motion_sample),
        )
        // 2. Workspace Assets, Media Streaming, GPU Telemetry & Studio Presets/Skills
        .route(
            "/api/get-static-files",
            post(assets::handle_get_static_files).get(assets::handle_get_static_files),
        )
        .route(
            "/api/write-static-file",
            post(assets::handle_write_static_file),
        )
        .route(
            "/api/delete-static-file",
            post(assets::handle_delete_static_file),
        )
        .route(
            "/api/studio/ws-asset/*relpath",
            get(assets::handle_ws_asset),
        )
        .route(
            "/api/studio/gpu-telemetry",
            post(gpu::handle_gpu_telemetry).get(gpu::handle_gpu_telemetry),
        )
        .route(
            "/api/studio/stream-video",
            get(media_stream::handle_stream_video),
        )
        .route(
            "/api/studio/voice-presets",
            post(presets::handle_get_voice_presets).get(presets::handle_get_voice_presets),
        )
        .route(
            "/api/studio/voice-presets/save",
            post(presets::handle_save_voice_preset),
        )
        .route(
            "/api/studio/voice-presets/test",
            post(presets::handle_test_voice_preset),
        )
        // 3. Workspace Project Registry Routes
        .route(
            "/api/studio/projects",
            get(crate::film::project_registry::handle_list_projects),
        )
        .route(
            "/api/studio/projects/select",
            post(crate::film::project_registry::handle_select_project),
        )
        .route(
            "/api/studio/projects/create",
            post(crate::film::project_registry::handle_create_project),
        )
        .route(
            "/api/studio/projects/delete",
            post(crate::film::project_registry::handle_delete_project),
        )
}
