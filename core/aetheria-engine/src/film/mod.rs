//! Isolated 2D / HTML5 Canvas / SVG Motion Film & FFmpeg Video Pipeline (`crate::film`).
//!
//! Kept strictly separate from both the Core 3D Engine (`crate::engine`) and the thin
//! Studio UI/HTTP Bridge (`crate::studio`).

pub mod ai_benchmark;
pub mod builtin_runtime;
pub(crate) mod cdp_pool;
pub mod cdp_ws;
pub mod composition_scanner;
pub mod compositions;
pub mod ffmpeg_pipeline;
pub mod fidelity_guard;
pub mod film_continuity;
pub mod film_inspector;
pub mod film_project;
pub mod film_qc;
pub mod film_static_server;
pub mod film_timeline_ops;
pub mod html_renderer;
pub mod motion;
pub(crate) mod motion_blur;
pub mod motion_linter;
pub(crate) mod preview_browser;
pub mod preview_capture;
pub mod project_registry;
pub mod proxy_preview;
pub mod render_cache;
pub mod renderer;
pub mod stage_extractor;
pub mod types;
pub mod universal_interpreter;
pub mod visual_eval;
pub mod visual_hash;
