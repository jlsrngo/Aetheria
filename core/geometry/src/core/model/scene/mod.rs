//! Transactional multi-part modeling scene with O(1) copy-on-write snapshots,
//! automatic topological invariant checks, and a compact (~100-token) LLM observation channel.
mod builders;
mod export;
mod history_tx;
mod modifiers;
mod mutate;
mod observe;
mod parts;
mod preview;
mod query;
mod state;
mod types;

#[cfg(test)]
mod tests;

pub use types::{Observation, Scene, SceneError, SceneInstance, SceneTransaction};
