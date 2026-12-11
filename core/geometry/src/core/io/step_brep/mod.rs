//! Polyhedral-witnessed implicit lifting for pure-Rust analytic B-Rep STEP (ISO 10303-21 AP214).
//!
//! Sculta's watertight [`PolyMesh`] serves as a certified topological homotopy witness:
//! 1. Each mesh face carries an optional [`SurfaceRef`] into [`PolyMesh::surfaces`].
//! 2. Faces are validated geometrically against their analytic surface and clustered across
//!    manifold edges into topological B-Rep face regions (untagged faces stay planar facets).
//! 3. Boundary half-edges between distinct regions form maximal chains whose corner vertices are
//!    snapped via 3×3 Newton-Raphson (`f_a = f_b = f_c = 0`) and whose edges lift to closed-form
//!    `LINE`, `CIRCLE`, `ELLIPSE`, or C1 Hermite cubic `B_SPLINE_CURVE_WITH_KNOTS` projected onto
//!    `{f_a = 0, f_b = 0}` via Levenberg-Marquardt damped 2×3 Gauss-Newton.
//! 4. Every `EDGE_CURVE` is shared by exactly two `ORIENTED_EDGE`s with opposite senses (`.T.` /
//!    `.F.`), guaranteeing a watertight `CLOSED_SHELL` / `MANIFOLD_SOLID_BREP` with zero external
//!    CAD kernel dependencies.
mod curves;
mod emitters;
mod loops;
mod solid;
mod types;
mod writer;

pub(crate) use solid::append_analytic_step_solid;
pub(crate) use types::StepSolidInfo;
