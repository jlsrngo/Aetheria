//! Workspace Project Registry (`crate::film`).
//!
//! All active 3D video production runs natively through `crate::engine::video_export`
//! (`UnifiedScene` -> `wgpu`/`jolteon-cpu` -> FFmpeg MP4/AAC) with zero legacy 2D HTML or Chrome/Edge CDP dependency.

pub mod project_registry;
