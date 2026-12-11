//! Pure-Rust triangle-to-quad-dominant pairing (`quadrify()`), inspired by Kiln Appendix B.1 /
//! QuadLink geometric dual-edge matching with zero-allocation subcubic augmenting-path optimization.
//!
//! Pairs adjacent manifold triangles sharing an interior edge into strictly convex, consistently
//! wound quadrilaterals respecting dihedral angle, interior corner angle (`[25°, 155°]`),
//! material boundaries, part boundaries, and UV chart seams.
mod field;
mod matching;
mod quadrify;
mod retopo;
mod types;
mod valence;

pub use quadrify::{quad_uvs_continuous, quadrify_mesh, quadrify_retopo};
pub use types::{QuadFace, QuadOptions, QuadReport};
pub use valence::{count_quad_valence_stats, QuadValenceStats};
