//! Mesh operator: bevel (`geometry::core::model::ops::bevel`, parity G41 split).

mod entry;
mod general;
mod poly2d;
mod prism;
mod vertex_only;

pub use entry::{
    bevel_edges, bevel_edges_ex, bevel_edges_with_curve_profile, bevel_edges_with_profile,
    bevel_edges_with_warning, bevel_edges_weighted, mark_bevel_boundary_seam,
    mark_bevel_boundary_sharp, BevelAmountType, BevelMiter, BevelOptions,
};
pub use vertex_only::{bevel_vertices, bevel_vertices_with_warning};

pub(crate) use poly2d::*;
pub(crate) use prism::*;
