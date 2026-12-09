//! Lightweight Workspace Project, Visual Hash, and Read-Only Legacy Film Compatibility (`crate::film`).
//!
//! All active 3D video production runs natively through `crate::engine::video_export`
//! (`UnifiedScene` -> `wgpu`/`jolteon-cpu` -> FFmpeg MP4/AAC) with zero Chrome/Edge CDP dependency.

pub mod builtin_runtime;
pub mod film_inspector;
pub mod motion;
pub mod motion_linter;
pub mod project_registry;
pub mod proxy_preview;
pub mod visual_hash;
