mod build;
mod codec;
mod core;
mod geom;
mod kernels;
mod stacks;
mod traverse;
mod types;

pub use core::{SelfIntersectionSplit, TriBvh};
pub use geom::closest_pt_on_tri;
