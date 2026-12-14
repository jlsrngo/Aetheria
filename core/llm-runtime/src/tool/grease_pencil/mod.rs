//! Agent tool `grease_pencil` — exposes the Grease Pencil datablock
//! (kernels K-GP1..K-GP28, D1..D10) to the LLM agent: create/evaluate
//! datablocks and export SVG/PDF/GLB from workspace files.

mod definition;
mod dispatch;

#[cfg(test)]
mod tests;

pub use definition::grease_pencil_tool_definition;
pub use dispatch::execute_grease_pencil;
