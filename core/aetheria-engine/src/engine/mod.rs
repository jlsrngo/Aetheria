//! Aetheria Core 3D Engine Orchestrator (`crate::engine`).
//!
//! Integrates and orchestrates the 6 authoritative core engines into one unified 3D runtime
//! (`UnifiedScene`) without duplicating any domain kernel:
//! 1. **Sculta / Forma** (`forma-core`, `forma-lang`, `forma-print`) — sole geometry authority
//! 2. **Hullyeah** (`hullyeah-core`) — sole mesh conditioning authority
//! 3. **BoneDry** (`bonedry-*`, `rig-core`, `rig-lang`) — sole rigging, IK & skinning authority
//! 4. **Jolteon** (`jolteon-ir`, `jolteon-bvh`, `jolteon-cpu`) — sole spatial BVH4 & CPU OpenPBR oracle
//! 5. **Motion Core** (`motion-core`, `motion-lang`) — sole motion, JoltPhysics & XPBD authority
//! 6. **Material Core** (`material-core`, `material-lang`) — sole material graph & texture baking authority

pub mod bridges;
pub mod character_style;
pub mod compositional_kernel;
pub mod construction;
pub mod demo_fixtures;
pub mod feature_selector;
pub mod material_painter;
pub mod motion_orchestrator;
pub mod motion_registry;
pub mod physics_bridge;
pub mod scene_plan;
pub mod style_pack;
pub mod unified_scene;
pub mod video_export;

pub use construction as universal_construction;
pub use material_painter as forma_texture_painter;
