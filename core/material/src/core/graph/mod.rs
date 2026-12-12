//! Material Graph — declarative MaterialGraph IR, compiled evaluator, swatch procedural
//! evaluation, quality invariants, data-driven presets, and smart-mask layers.

pub mod evaluator;
pub mod invariants;
pub mod ir;
pub mod layers;
pub mod presets;
pub mod procedural;
pub mod shader_math;
pub mod wgsl;
