//! HTTP/IPC Studio Bridge for [`UnifiedScene`] (`AT-11` & `AT-12`).
//!
//! Exposes stateful Construction -> Forma -> Hullyeah -> BoneDry/RigCore -> Motion/Jolt/XPBD
//! -> Material Core -> `wgpu`/`Jolteon` Render & `.glb` Export endpoints under `/api/studio/unified/*`
//! with strict `contains_path` / `resolve_isolated_path` workspace isolation.
mod build;
mod edit;
mod evaluate;
mod export_pick;
mod mesh;
mod render;
mod summarize;
mod types;

#[cfg(test)]
mod tests;

pub use crate::tool::render::{
    render_registered_scene_video_sync, UnifiedAudioTrackInput, UnifiedRenderVideoRequest,
};
pub use scene_core::scene_registry::{
    build_studio_camera, cached_rig_renderer, compute_frame_target_yup, register_unified_scene,
    scene_registry, with_unified_scene_mut, MAX_ACTIVE_UNIFIED_SCENES,
};

pub use build::handle_unified_build;
pub use edit::handle_unified_edit;
pub use evaluate::handle_unified_evaluate;
pub use export_pick::{handle_unified_export, handle_unified_pick};
pub use mesh::handle_unified_mesh;
pub use render::{handle_unified_render, handle_unified_render_video};
pub use types::*;
