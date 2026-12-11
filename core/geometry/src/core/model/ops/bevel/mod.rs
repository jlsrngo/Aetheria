//! Mesh operator: bevel (`geometry::core::model::ops::bevel`, parity G41 split).

mod entry;
mod general;
mod poly2d;
mod prism;

pub use entry::{bevel_edges, bevel_edges_with_profile, bevel_edges_with_warning};

pub(crate) use poly2d::*;
pub(crate) use prism::*;
