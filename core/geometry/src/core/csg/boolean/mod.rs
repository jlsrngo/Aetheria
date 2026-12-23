
mod arrange;
mod assemble;
mod bvh;
mod classify;
mod clip;
mod diagnostics;
mod imesh;
mod ops;
mod overlap;
mod predicates;
mod prelude;
mod repair;
mod types;

#[cfg(test)]
mod tests;

pub use diagnostics::{diagnose_bad_edges, diagnose_boolean_pair};
pub use imesh::{imesh_boolean_op, imesh_self_union};
pub use ops::{
    boolean_batch, boolean_op, boolean_op_opts, boolean_op_with_solver, boolean_self_union,
    BoolOptions, BoolSolver,
};
pub use overlap::{
    check_overlapping_components, check_self_intersections, check_self_intersections_with_witness,
    has_overlapping_components, has_self_intersections, OverlapCheck, SELF_INTERSECTION_BUDGET,
};
pub use types::BoolOp;

pub(crate) use assemble::PreparedCsgA;
pub(crate) use bvh::*;
pub(crate) use classify::*;
pub(crate) use clip::*;
pub(crate) use diagnostics::surface_sample_decisive;
pub(crate) use overlap::connected_face_groups;
pub(crate) use predicates::{orient2d_sign, orient3d_sign};
pub use predicates::{exact_point_in_solid_parity, BigRat};
pub(crate) use repair::*;
pub(crate) use types::{BoolTolerances, OutTri, PolyVerts, Tri, PLANE_EPS};
