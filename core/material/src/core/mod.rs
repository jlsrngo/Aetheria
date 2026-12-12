//! Material Core — deterministic MaterialGraph IR, procedural generators, noise, blending,
//! smart masks, map baking, texture packing, facial surfaces, paint, and invariants.
//!
//! Grouped by concern: [`graph`] (IR & evaluation), [`synthesis`] (noise & generators),
//! [`image`] (buffers, color, packing), and [`baking`] (geometry-aware baking & paint).
//! Every module is also re-exported at `core::<module>` so existing public paths stay stable.

pub mod baking;
pub mod graph;
pub mod image;
pub mod synthesis;

pub use baking::{bake, facial_surface, maps, paint};
pub use graph::{evaluator, invariants, ir, layers, presets, procedural, shader_math, wgsl};
pub use image::{blend, color_math, colorspace, image_buf, pack, pbr_map, tile};
pub use synthesis::{filters, generators, micro_detail, noise3d};
