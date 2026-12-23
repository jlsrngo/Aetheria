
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
