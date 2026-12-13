//! Aetheria Core 3D Scene Runtime (`scene-core`).
//!
//! Integrates and orchestrates the core engines into one unified 3D runtime (`UnifiedScene`,
//! `SceneDepsgraph`, `DatablockStore`, `scene_registry`, Construction IR, Lookdev, Compositor,
//! Sequencer, and native FFmpeg MP4 export) with ZERO HTTP/Axum or LLM-runtime dependencies.

pub mod anim_phases;
pub mod assembly;
pub mod asset_library;
pub mod bridges;
pub mod character_style;
pub mod cli_render;
pub mod collection;
pub mod compositional_kernel;
pub mod compositor;
pub mod construction;
pub mod datablocks;
pub mod demo_fixtures;
pub mod depsgraph;
pub mod ffmpeg_util;
pub mod grease_pencil;
pub mod interchange;
pub mod lib_override;
pub mod linked_datablocks;
pub mod lookdev;
pub mod lipsync_bake;
pub mod masks;
pub mod material_painter;
pub mod outliner;
pub mod persistence;
pub mod previs;
pub mod scene_registry;
pub mod stamp;
pub mod sequence_job;
pub mod sequencer;
pub mod style_pack;
pub mod timeline_markers;
pub mod unified_scene;
pub mod video_export;
pub mod viewlayer;

pub use construction as universal_construction;
pub use material_painter as forma_texture_painter;
