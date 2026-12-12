//! Unified Scene Representation & Cross-Kernel Orchestration (`UnifiedScene`).
//!
//! Data contract connecting all specialized kernels without creating any duplicate kernel:
//!   Construction IR (`universal_construction`)
//!     -> Forma (`geometry::lang::session::FormaSession` / `geometry::core::PolyMesh`)
//!     -> Rig (`rigging::RigSystem` / `rig_lang`)
//!     -> Motion (`motion::SimulationWorld` / `motion_lang`)
//!     -> Material Core (`material::lang::MaterialSystem` / `material::BakedMaterialMaps`)
//!     -> Render (`render_gpu::renderer::RigRenderer` / `rig_core_bridge`).

mod animation;
mod construction;
mod evaluation;
mod export;
mod lookdev;
mod paint;
mod physics;
mod prelude;
mod types;
mod util;

pub use lookdev::ViewportSculptOptions;
pub use types::*;

pub(crate) use util::*;
