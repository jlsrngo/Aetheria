//! Pilar 2: 5-Tier G-Buffer Stylized Outline & Medoid SSAA Resolve (`RenderProfile::NprV3`).
//!
//! Keeps `Legacy` and `NprV2` 100% untouched for regression invariance while adding:
//! - Downlevel-safe 4-attachment MRT Pass 1 (`shaded`, `normal_z`, `albedo`, `R32Uint object_id`)
//! - Union-Find connected-component mesh ID assignment with `1e-5 * radius` vertex welding
//! - Fullscreen 5-tier outline cascade Pass 2 (`toon` -> `gbuffer_outline.wgsl`)
//! - Perceptual OKLab Medoid SSAA downsample Pass 3 (`S=2` -> `W x H`) cleanly eliminating halos

mod components;
mod outline;
mod pipeline;
mod prelude;
mod render;
mod targets;
mod types;

#[cfg(test)]
mod tests;

pub use components::compute_connected_component_ids;
pub(crate) use types::GbufferTargets;
pub use types::GpuPassBuffers;
pub(crate) use pipeline::GbufferPipeline;
pub use types::{GBUFFER_OUTLINE_WGSL, MEDOID_RESOLVE_WGSL, TOON_GBUFFER_WGSL};
