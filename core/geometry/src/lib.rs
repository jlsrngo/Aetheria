//! Aetheria Unified Geometry Kernel (`geometry`).
//!
//! Consolidates:
//! - [`core`]: Double-precision polyhedral modeling kernel, CSG booleans, sculpt/deform,
//!   loft/sheet/sweep, BVH, surface signals, UV G-Buffer, and GLB/STEP/3MF/OBJ/STL exporters.
//! - [`lang`]: Declarative Pipe/Compact parsers, formal GBNF grammar, transactional session,
//!   and workflow runner.
//! - [`print`]: Pure-Rust 3D-print DFM audit, orientation, heatmap, and 3MF/STEP slicer export.

pub mod core;
pub mod lang;
pub mod modifiers;
pub mod print;
pub mod stroke_fx;

// Expose core modules and primary types at the crate root so internal `core/*` modules and
// callers can address `geometry::PolyMesh`, `geometry::Scene`, or `geometry::core::*` cleanly.
pub use core::{
    analytic, boolean, check_sliceability, compute_volumetric_iou, curves, deform, enhanced,
    export, export_opts, features, import, instancing, invariants, math, mesh, ops,
    points_inside_winding, primitives, remesh, render, scene, selector, spatial, step_brep, units,
    uv, uv_policy, verify, verify_mesh_against_reference, verify_uv_layout, AnalyticSurface,
    ClearanceReport, ClosestPoint, ContactKind, CylindricalFeature, EdgeSelector, ExportSettings,
    Face, FaceSelector, GlbOptions, KernelProfile, LineageId, LintFinding, LintOptions,
    LintProfile, LintReport, LintSeverity, Material, MeshBvh, MeshFeatures, MeshInvariants,
    Observation, PartContact, Pivot, PlanarRegion, PolyMesh, RayHit, Scene, SceneError,
    SectionReport, SliceabilityReport, SurfacePoint, SurfaceRef, Unit, UvGBuffer, UvIslandPartition,
    UvLayoutAudit, UvSeamEdge, VerifyOptions, VerifyResult, WallThicknessReport,
    MIN_ANALYTIC_CURVED_SEGS,
};
