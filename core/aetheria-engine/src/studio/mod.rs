//! Aetheria Nexus Render Backend Engine (Pure Rust)
//!
//! Submodules:
//! - `types`: All studio data structures, presets, telemetry, and request payloads.
//! - `compositions` & `composition_scanner`: Composition preset storage and TSX `<Composition>` discovery.
//! - `renderer`: Video render job background execution and stdout streaming.
//! - `assets` & `media_stream`: Static files scanner, CRUD, media vault, and HTTP 206 video streamer.
//! - `gpu`: Hardware accelerator detection (NVENC / AMF / QSV) and telemetry.
//! - `subtitles`: TikTok viral subtitle and caption chunking.
//! - `scheduler`: Social media auto-posting queue and background daemon.
//! - `script_generator`: AI script generator.
//! - `presets` & `video_reference`: Voicebox preset studio and video reference extractor.
//! - `motion`, `motion_linter` & `film_inspector`: HTML motion film routes, determinism linter, and project inspector.
//! - `film_static_server`, `ffmpeg_pipeline`, `cdp_ws` & `html_renderer`: Pure-Rust headless browser CDP + FFmpeg renderer.

pub mod ai_benchmark;
pub mod asset_ops;
pub mod asset_registry;
pub mod assets;
pub mod builtin_runtime;
pub mod character_preview;
pub mod character_style;
pub mod compositional_kernel;
pub(crate) mod cdp_pool;
pub mod cdp_ws;
pub mod composition_scanner;
pub mod compositions;
pub mod feature_selector;
pub mod ffmpeg_pipeline;
pub mod fidelity_guard;
pub mod film_continuity;
pub mod film_inspector;
pub mod film_project;
pub mod film_qc;
pub mod film_static_server;
pub mod film_timeline_ops;
pub mod forma_texture_painter;
pub mod gpu;
pub mod html_renderer;
pub mod media_stream;
pub mod microstock;
pub mod motion;
pub(crate) mod motion_blur;
pub mod motion_linter;
pub mod motion_orchestrator;
pub mod motion_registry;
pub mod physics_bridge;
pub mod presets;
pub(crate) mod preview_browser;
pub mod preview_capture;
pub mod project_registry;
pub mod proxy_preview;
pub mod render_cache;
pub mod renderer;
pub mod rig_bridge;
pub mod scene_plan;
// [AKAN DIKEMBANGKAN] Modul sosial media & scheduler di-skip dari build default (`--features social`)
#[cfg(feature = "social")]
pub mod scheduler;
pub mod script_generator;
#[cfg(feature = "social")]
pub mod social_publisher;
pub mod stage_extractor;
pub mod styles;
pub mod subtitles;
pub mod types;
pub mod universal_construction;
pub mod universal_interpreter;
pub mod visual_eval;
pub mod visual_hash;

#[cfg(feature = "social")]
use axum::routing::delete;
use axum::{
    routing::{get, post},
    Router,
};

pub use compositions::default_presets;
#[cfg(feature = "social")]
pub use scheduler::start_scheduler_daemon;
pub use types::{
    CompositionPreset, GpuTelemetry, NexusStaticFile, RenderJob, ScheduledPost, SubtitleCue,
};

pub fn router() -> Router {
    let router = Router::new()
        .route(
            "/api/get-compositions",
            post(compositions::handle_get_compositions).get(compositions::handle_get_compositions),
        )
        .route(
            "/api/studio/compositions",
            post(compositions::handle_get_compositions).get(compositions::handle_get_compositions),
        )
        .route(
            "/api/get-static-files",
            post(assets::handle_get_static_files).get(assets::handle_get_static_files),
        )
        .route(
            "/api/studio/assets",
            post(assets::handle_get_static_files).get(assets::handle_get_static_files),
        )
        .route(
            "/api/studio/asset-registry",
            get(asset_registry::handle_asset_registry).post(asset_registry::handle_asset_registry),
        )
        .route(
            "/api/update-default-props",
            post(compositions::handle_update_default_props),
        )
        .route(
            "/api/save-default-props",
            post(compositions::handle_save_default_props),
        )
        .route("/api/render-media", post(renderer::handle_render_media))
        .route(
            "/api/render-progress",
            post(renderer::handle_render_progress).get(renderer::handle_render_progress),
        )
        .route(
            "/api/write-static-file",
            post(assets::handle_write_static_file),
        )
        .route(
            "/api/delete-static-file",
            post(assets::handle_delete_static_file),
        )
        // 1. GPU Telemetry & Hardware Accelerator
        .route(
            "/api/studio/gpu-telemetry",
            post(gpu::handle_gpu_telemetry).get(gpu::handle_gpu_telemetry),
        )
        // 2. High-Retention TikTok Caption / Subtitle Engine
        .route(
            "/api/studio/generate-subtitles",
            post(subtitles::handle_generate_subtitles),
        )
        .route(
            "/api/studio/format-captions",
            post(subtitles::handle_format_captions),
        )
        // 3. Media Vault & Native Rust GPU Video Streamer (HTTP 206 Partial Content)
        .route(
            "/api/studio/scan-media-vault",
            post(assets::handle_scan_media_vault),
        )
        .route(
            "/api/studio/stream-video",
            get(media_stream::handle_stream_video),
        )
        // Aetheria Render (wgpu 3D/2.5D GPU Renderer)
        .route(
            "/api/studio/rig/presets",
            get(rig_bridge::handle_rig_presets),
        )
        .route(
            "/api/studio/rig/clips",
            get(rig_bridge::handle_rig_clips),
        )
        .route(
            "/api/studio/rig/preview",
            get(rig_bridge::handle_rig_preview).post(rig_bridge::handle_rig_preview_post),
        )
        .route(
            "/api/studio/rig/render",
            post(rig_bridge::handle_rig_render),
        )
        .route(
            "/api/studio/rig/joints",
            post(rig_bridge::handle_rig_joints),
        )
        .route(
            "/api/studio/rig/spec",
            get(rig_bridge::handle_rig_spec_get).post(rig_bridge::handle_rig_spec_save),
        )
        .route(
            "/api/studio/rig/qa",
            post(rig_bridge::handle_rig_qa),
        )
        // 5. Creative AI Script-to-Composition Orchestrator
        .route(
            "/api/studio/generate-script",
            post(script_generator::handle_generate_script),
        )
        // 6. Voicebox Preset & Video Reference Studio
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
        // 8. Isolated Skill Manager (/add skill, /menu, slash skills in .aetheria/skills)
        .route(
            "/api/skills",
            get(styles::handle_list_styles).post(styles::handle_list_styles),
        )
        .route("/api/skills/add", post(styles::handle_add_style))
        .route(
            "/api/skills/:id",
            axum::routing::delete(styles::handle_delete_skill),
        )
        .route(
            "/api/styles",
            get(styles::handle_list_styles).post(styles::handle_list_styles),
        )
        .route("/api/styles/add", post(styles::handle_add_style))
        .route(
            "/api/styles/:id",
            axum::routing::delete(styles::handle_delete_skill),
        )
        .route(
            "/api/skills/styles",
            get(styles::handle_list_styles).post(styles::handle_list_styles),
        )
        // 9. Aetheria Motion Engine (Single-File HTML Canvas/SVG Film Inspector, Bundle & Isolated Assets)
        .route(
            "/api/studio/projects",
            get(project_registry::handle_list_projects),
        )
        .route(
            "/api/studio/projects/select",
            post(project_registry::handle_select_project),
        )
        .route(
            "/api/studio/projects/create",
            post(project_registry::handle_create_project),
        )
        .route(
            "/api/studio/projects/delete",
            post(project_registry::handle_delete_project),
        )
        .route(
            "/api/studio/proxy-preview",
            get(proxy_preview::handle_get_proxy_preview),
        )
        .route(
            "/api/studio/proxy-preview/build",
            post(proxy_preview::handle_build_proxy_preview),
        )
        .route(
            "/api/studio/film-meta",
            get(motion::handle_film_meta).post(motion::handle_film_meta),
        )
        .route(
            "/api/studio/motion/capabilities",
            get(motion_orchestrator::handle_motion_capabilities),
        )
        .route(
            "/api/studio/motion/orchestrate",
            post(motion_orchestrator::handle_motion_orchestrate),
        )
        .route(
            "/api/studio/construction/build",
            post(universal_construction::handle_universal_construction_build),
        )
        .route(
            "/api/studio/film-bundle",
            get(motion::handle_film_bundle).post(motion::handle_film_bundle),
        )
        .route("/api/studio/film-lint", post(motion::handle_film_lint))
        .route("/api/studio/film-html", get(motion::handle_film_html))
        .route(
            "/api/studio/universal-motion/validate",
            post(universal_interpreter::handle_validate_universal_motion),
        )
        .route(
            "/api/studio/universal-motion/evaluate",
            post(universal_interpreter::handle_evaluate_universal_motion),
        )
        .route(
            "/api/studio/universal-motion/compile",
            post(universal_interpreter::handle_compile_universal_motion),
        )
        .route(
            "/api/studio/physics/intent",
            post(physics_bridge::handle_physics_intent),
        )
        .route(
            "/api/studio/physics/bake",
            post(physics_bridge::handle_physics_bake),
        )
        .route(
            "/api/studio/ws-asset/*relpath",
            get(assets::handle_ws_asset),
        )
        .route("/api/files/raw/*relpath", get(assets::handle_ws_asset))
        .route("/files/raw/*relpath", get(assets::handle_ws_asset))
        // 10. Adobe Stock (Microstock) Locked Engine Mode, Preflight & CSV Packager
        .route(
            "/api/studio/microstock/profile",
            get(microstock::handle_get_profile),
        )
        .route(
            "/api/studio/microstock/manifest",
            get(microstock::handle_get_manifest).post(microstock::handle_save_manifest),
        )
        .route(
            "/api/studio/microstock/mode",
            post(microstock::handle_toggle_mode),
        )
        .route(
            "/api/studio/microstock/render",
            post(microstock::handle_microstock_render),
        )
        .route(
            "/api/studio/microstock/preflight",
            post(microstock::handle_microstock_preflight),
        )
        .route(
            "/api/studio/microstock/package",
            post(microstock::handle_microstock_package),
        )
        .route(
            "/api/studio/film-project",
            get(film_timeline_ops::handle_get_film_project),
        )
        .route(
            "/api/studio/film-project/timeline/op",
            post(film_timeline_ops::handle_timeline_op),
        )
        .route(
            "/api/studio/kernels/grammars",
            get(compositional_kernel::handle_get_kernel_grammars),
        )
        .route(
            "/api/studio/kernels/evaluate",
            post(compositional_kernel::handle_evaluate_compositional_scene),
        );

    // [AKAN DIKEMBANGKAN] Rute sosial media & scheduler di-skip dari build default (`--features social`)
    #[cfg(feature = "social")]
    let router = router
        .route(
            "/api/studio/schedule-post",
            post(scheduler::handle_schedule_post),
        )
        .route(
            "/api/studio/schedule-list",
            post(scheduler::handle_schedule_list).get(scheduler::handle_schedule_list),
        )
        .route(
            "/api/studio/schedule-cancel",
            post(scheduler::handle_schedule_cancel),
        )
        .route(
            "/api/studio/schedule-publish-now",
            post(social_publisher::handle_schedule_publish_now),
        )
        .route(
            "/api/studio/social/accounts",
            get(crate::cred_store::social_vault::handle_social_accounts_list)
                .post(crate::cred_store::social_vault::handle_social_account_connect),
        )
        .route(
            "/api/studio/social/accounts/:provider",
            delete(crate::cred_store::social_vault::handle_social_account_revoke),
        )
        .route(
            "/api/studio/social/accounts/:provider/refresh",
            post(crate::cred_store::social_vault::handle_social_account_refresh),
        )
        .route(
            "/api/studio/social/analytics-sync",
            post(social_publisher::handle_social_analytics_sync),
        )
        .route(
            "/api/studio/social/assist-copy",
            post(social_publisher::handle_social_assist_copy),
        );

    router
}
