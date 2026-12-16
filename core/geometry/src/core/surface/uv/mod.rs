//! Pure-Rust LSCM (Least Squares Conformal Maps) UV Unwrapping + Rotating-Calipers
//! Orientation + MaxRects Best-Short-Side-Fit (BSSF) UV Atlas Packer.
//!
//! Zero external crates; populates `Face::uvs` directly for non-overlapping `[0, 1]^2`
//! game-engine / baking-ready `TEXCOORD_0` export in glTF 2.0.
pub mod abf;
mod api;
mod charts;
mod cuts;
pub mod edit;
pub mod layers;
mod lscm;
mod minimize;
mod pack;
pub mod projections;
mod relax;
mod types;

pub use abf::{unwrap_abf, unwrap_abf_with_options};
pub use api::{
    collect_split_oracle_groups, unwrap_lscm, unwrap_lscm_with_policy, unwrap_with_options,
};
pub use cuts::{SplitOracleCandidate, SplitOracleGroup};
pub use pack::{pack_uvs_with_options, UvPackOptions};
pub use projections::{
    cube_project, cube_project_ex, cylinder_project, follow_active_quads, lightmap_pack,
    project_from_view, reset_uvs, smart_uv_project, sphere_project, FollowMode, ViewBasis,
};
pub use edit::{
    checker_texture, copy_mirrored_uvs, copy_uvs_isomorphic, export_uv_layout_png,
    export_uv_layout_svg, paste_uvs_isomorphic, select_by_winding, select_overlap,
    select_shortest_path, select_similar_area, uv_align, uv_arrange_islands, uv_islands,
    uv_rip_island, uv_sculpt_grab, uv_sculpt_pinch, uv_sculpt_relax, uv_stitch_islands,
    uv_stretch_heatmap, uv_weld, UvAlignMode, UvAlignPosition, UvClipboard,
};
pub use layers::{udim_tile_of_uv, udim_tile_origin, UvTransferReport};
pub use types::{UnwrapOptions, UvStats, UvUnwrapMethod};
