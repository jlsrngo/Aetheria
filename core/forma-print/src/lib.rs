//! Fase 3 transitional re-export shim for `forma-print` -> [`geometry::print`].

#[expect(
    clippy::wildcard_imports,
    reason = "Fase 3 transitional re-export shim preserving forma-print public surface"
)]
pub use geometry::print::*;
