//! Ultra-fast, zero-HashMap, tolerance-guided BVH-localized CSG boolean engine
//! with deterministic repair pipeline and perturbation retry.
//!
//! Algorithm (inspired by Zhou et al. 2016 "Mesh Arrangements for Solid Geometry"):
//! 1. Normalize operands into a shared unit cube around their combined AABB center so all
//!    floating-point tolerances stay scale-invariant across arbitrary part dimensions.
//! 2. Build lightweight flat binary AABB-BVHs over triangles of A and B (~20-50 us).
//! 3. Partition A into A_hit (triangles whose AABB overlaps at least one triangle of B)
//!    and A_far (guaranteed non-intersecting!). Do the same for B -> B_hit, B_far.
//! 4. Classify A_far against solid B (and B_far against solid A) in O(log N) per triangle
//!    using BVH-accelerated ray-parity / Generalized Winding Number (no splitting ever!).
//! 5. Subdivide ONLY each triangle `ta` in A_hit against ONLY the ~2-8 triangles `tb` of B
//!    that actually overlap `ta`'s AABB (and vice versa for B_hit) using stack-inline
//!    `SmallVec<[Vec3; 8]>` polygons - zero global BSP fragmentation, zero String clones!
//! 6. Classify each tiny subdivided fragment via BVH winding number (with coplanar
//!    normal tie-breaking when a fragment lies on a face of the opposing mesh).
//! 7. Sort-based spatial vertex welding + deterministic opposing-tri cancellation +
//!    spatial-grid T-junction elimination + seam snapping + folded-flap pruning.
//! 8. Deterministic perturbation retry (2 nudged `(shift, scale)` attempts) on grazing curved seams,
//!    un-normalizing the final mesh back to world coordinates.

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
