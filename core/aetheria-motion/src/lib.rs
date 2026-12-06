//! Aetheria Motion Facade (`aetheria-motion`).
//!
//! Thin compatibility facade re-exporting `motion-core` (Motion & Physics Kernel) and
//! `motion-lang` (Motion Grammar, Parser, Semantic Validator & Evaluator), mirroring
//! Forma's `core/forma-core` + `core/forma-lang` crate structure.

pub use motion_core::*;
pub use motion_lang::{eval_motion_json, eval_universal_motion_doc, SPEC_MOTION_GBNF};
