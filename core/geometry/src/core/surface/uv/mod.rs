//! Pure-Rust LSCM (Least Squares Conformal Maps) UV Unwrapping + Rotating-Calipers
//! Orientation + MaxRects Best-Short-Side-Fit (BSSF) UV Atlas Packer.
//!
//! Zero external crates; populates `Face::uvs` directly for non-overlapping `[0, 1]^2`
//! game-engine / baking-ready `TEXCOORD_0` export in glTF 2.0.
mod api;
mod charts;
mod cuts;
pub mod layers;
mod lscm;
mod minimize;
mod pack;
pub mod projections;
mod relax;
mod types;

pub use api::{
    collect_split_oracle_groups, unwrap_lscm, unwrap_lscm_with_policy, unwrap_with_options,
};
pub use cuts::{SplitOracleCandidate, SplitOracleGroup};
pub use projections::{
    cube_project, cylinder_project, follow_active_quads, lightmap_pack, project_from_view,
    reset_uvs, smart_uv_project, sphere_project, FollowMode, ViewBasis,
};
pub use layers::{udim_tile_of_uv, udim_tile_origin};
pub use types::{UnwrapOptions, UvStats};
