//! Fase 3 transitional re-export shim for `forma-core` -> [`geometry::core`].

#[expect(
    clippy::wildcard_imports,
    reason = "Fase 3 transitional re-export shim preserving forma-core public surface"
)]
pub use geometry::core::*;
