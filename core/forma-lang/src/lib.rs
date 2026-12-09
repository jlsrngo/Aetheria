//! Fase 3 transitional re-export shim for `forma-lang` -> [`geometry::lang`].

#[expect(
    clippy::wildcard_imports,
    reason = "Fase 3 transitional re-export shim preserving forma-lang public surface"
)]
pub use geometry::lang::*;
