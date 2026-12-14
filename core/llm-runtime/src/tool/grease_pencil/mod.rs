//! Agent tool `grease_pencil` — exposes the Grease Pencil datablock
//! (kernels K-GP1..K-GP28, D1..D10) to the LLM agent: create/evaluate/edit
//! datablocks, apply modifiers/FX/booleans/flood-fill/lineart, and export
//! SVG/PDF/multipage-PDF/GLB from workspace files.

mod definition;
mod dispatch;

#[cfg(test)]
mod tests;

/// Embedded formal GBNF grammar for Grease Pencil datablocks and tool actions.
pub const GREASE_PENCIL_GBNF: &str =
    include_str!("../../../../../grammar/aetheria_grease_pencil.gbnf");

pub use definition::grease_pencil_tool_definition;
pub use dispatch::execute_grease_pencil;
