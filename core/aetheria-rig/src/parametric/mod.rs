//! Universal Parametric Creation Engine (`docs/architecture/universal-parametric-engine/`).
//!
//! Target architecture layers:
//! - Part 5: Module scaffold & `PropCatalog` `OnceLock` cache
//! - Part 6: `geometry_core` (primitives, curves/profiles, extrude/revolve/sweep/loft/subdivide)
//! - Part 7: `generator` (declarative JSON schema, cycle detection, recursion limit, seeded RNG)
//! - Part 8: `grammar` (shape grammar operators & construction planning)
//! - Part 9: `domains` (composable building, tree, road, vehicle, furniture, machine)
//! - Part 10: `scene_desc` (universal scene description & `PropSpec.generator`)
//! - Part 11: `style_desc` (descriptive style slots & cel material mapping)
//! - Part 12: `qa_loop` (quantitative geometry lint & refinement diagnostics)
//! - Part 13: `cache` (bounded deterministic parametric mesh cache)

pub mod cache;
pub mod domains;
pub mod forma_bridge;
pub mod generator;
pub mod geometry_core;
pub mod grammar;
pub mod qa_loop;
pub mod scene_desc;
pub mod style_desc;

pub const PARAMETRIC_ENGINE_VERSION: u32 = 1;
