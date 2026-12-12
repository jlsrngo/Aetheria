//! Pure-Rust LSCM (Least Squares Conformal Maps) UV Unwrapping + Rotating-Calipers
//! Orientation + MaxRects Best-Short-Side-Fit (BSSF) UV Atlas Packer.
//!
//! Zero external crates; populates `Face::uvs` directly for non-overlapping `[0, 1]^2`
//! game-engine / baking-ready `TEXCOORD_0` export in glTF 2.0.
mod api;
mod charts;
mod cuts;
mod lscm;
mod minimize;
mod pack;
mod relax;
mod types;

pub use api::{
    collect_split_oracle_groups, unwrap_lscm, unwrap_lscm_with_policy, unwrap_with_options,
};
pub use cuts::{SplitOracleCandidate, SplitOracleGroup};
pub use types::{UnwrapOptions, UvStats};
