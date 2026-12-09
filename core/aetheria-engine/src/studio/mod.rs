//! Aetheria Studio — Thin UI ↔ Engine HTTP/IPC Bridge (`crate::studio`).
//!
//! Strictly connects Studio UI (`apps/`) to:
//! - Core 3D Engine Orchestrator (`crate::engine`: `UnifiedScene`, Construction IR, Motion, Physics, Kernels)
//! - 2D/HTML Film & Video Pipeline (`crate::film`)
//! - Workspace assets, media streaming, GPU telemetry, and Studio presets/skills.
//!
//! Contains ZERO domain kernels (geometry, rigging, motion, physics, material, rendering).

pub mod asset_registry;
pub mod assets;
pub mod gpu;
pub mod media_stream;
pub mod presets;
pub mod styles;
pub mod types;
pub mod unified_scene_bridge;

use axum::{
    routing::{get, post},
    Router,
};

pub use crate::film::compositions::default_presets;
pub use types::{CompositionPreset, GpuTelemetry, NexusStaticFile, RenderJob, SubtitleCue};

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
            "/api/studio/construction/build",
            post(crate::engine::construction::handle_universal_construction_build),
        )
        .route(
            "/api/studio/kernels/grammars",
            get(crate::engine::compositional_kernel::handle_get_kernel_grammars),
        )
        .route(
            "/api/studio/kernels/evaluate",
            post(crate::engine::compositional_kernel::handle_evaluate_compositional_scene),
        )
        .route(
            "/api/studio/motion/capabilities",
            get(crate::engine::motion_orchestrator::handle_motion_capabilities),
        )
        .route(
            "/api/studio/motion/orchestrate",
            post(crate::engine::motion_orchestrator::handle_motion_orchestrate),
        )
        .route(
            "/api/studio/physics/intent",
            post(crate::engine::physics_bridge::handle_physics_intent),
        )
        .route(
            "/api/studio/physics/bake",
            post(crate::engine::physics_bridge::handle_physics_bake),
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
            "/api/studio/asset-registry",
            get(asset_registry::handle_asset_registry).post(asset_registry::handle_asset_registry),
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
        .route(
            "/api/skills",
            get(styles::handle_list_styles).post(styles::handle_list_styles),
        )
        .route("/api/skills/add", post(styles::handle_add_style))
        .route(
            "/api/skills/:id",
            axum::routing::delete(styles::handle_delete_skill),
        )
        // 3. 2D/HTML Motion Film & Video Pipeline Routes
        .route(
            "/api/get-compositions",
            post(crate::film::compositions::handle_get_compositions)
                .get(crate::film::compositions::handle_get_compositions),
        )
        .route(
            "/api/update-default-props",
            post(crate::film::compositions::handle_update_default_props),
        )
        .route(
            "/api/save-default-props",
            post(crate::film::compositions::handle_save_default_props),
        )
        .route(
            "/api/render-media",
            post(crate::film::renderer::handle_render_media),
        )
        .route(
            "/api/render-progress",
            post(crate::film::renderer::handle_render_progress)
                .get(crate::film::renderer::handle_render_progress),
        )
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
        .route(
            "/api/studio/proxy-preview",
            get(crate::film::proxy_preview::handle_get_proxy_preview),
        )
        .route(
            "/api/studio/proxy-preview/build",
            post(crate::film::proxy_preview::handle_build_proxy_preview),
        )
        .route(
            "/api/studio/film-meta",
            get(crate::film::motion::handle_film_meta).post(crate::film::motion::handle_film_meta),
        )
        .route(
            "/api/studio/film-bundle",
            get(crate::film::motion::handle_film_bundle)
                .post(crate::film::motion::handle_film_bundle),
        )
        .route(
            "/api/studio/universal-motion/validate",
            post(crate::film::universal_interpreter::handle_validate_universal_motion),
        )
        .route(
            "/api/studio/universal-motion/evaluate",
            post(crate::film::universal_interpreter::handle_evaluate_universal_motion),
        )
        .route(
            "/api/studio/universal-motion/compile",
            post(crate::film::universal_interpreter::handle_compile_universal_motion),
        )
        .route(
            "/api/studio/film-project",
            get(crate::film::film_timeline_ops::handle_get_film_project),
        )
        .route(
            "/api/studio/film-project/timeline/op",
            post(crate::film::film_timeline_ops::handle_timeline_op),
        )
}
