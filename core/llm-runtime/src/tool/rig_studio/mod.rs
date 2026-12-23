//! Agent tool `rig_studio` — exposes Aetheria's single-authority 3D engine pipeline
//! (`ConstructionIr` -> Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core ->
//! Material Core -> Jolteon/wgpu Render -> GLB) directly to the LLM agent.

mod args;
mod definition;
mod dispatch;
mod forma;
pub mod reference_analyzer;
mod unified_character;
mod unified_motion;
mod unified_render_video;
mod universal_build;

#[cfg(test)]
mod tests;

pub use definition::rig_studio_tool_definition;
pub use dispatch::execute_rig_studio;
