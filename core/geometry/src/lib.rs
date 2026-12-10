//! Aetheria Unified Geometry Kernel (`geometry`).
//!
//! Consolidates:
//! - [`core`]: Double-precision polyhedral modeling kernel, CSG booleans, sculpt/deform,
//!   loft/sheet/sweep, BVH, surface signals, UV G-Buffer, and GLB/STEP/3MF/OBJ/STL exporters.
//! - [`lang`]: Declarative Pipe/Compact parsers, formal GBNF grammar, transactional session,
//!   and workflow runner.
//! - [`print`]: Pure-Rust 3D-print DFM audit, orientation, heatmap, and 3MF/STEP slicer export.

pub mod core;
pub mod grease_pencil;
pub mod lang;
pub mod modifiers;
pub mod nodes;
pub mod print;
pub mod stroke_fx;

// Expose core modules and primary types at the crate root so internal `core/*` modules and
// callers can address `geometry::PolyMesh`, `geometry::Scene`, or `geometry::core::*` cleanly.
pub use core::{
    adaptive_face_budget, alembic, analytic, attributes, boolean, bvh, check_sliceability,
    compute_volumetric_iou,
    curves, deform, dyntopo, export, export_opts, fair_mesh_cotangent, features, geometry_set, import, instancing,
    invariants, lattice, math, mesh, mesh_deterministic_hash, metaball, ops, pointcloud, points_inside_winding, primitives,
    quality, remesh, render, repair, repair_topology, scene, sdf, text_object,
    selector, spatial, step_brep, surface_signals, surface_view, surfaces, sweep, tangents,
    transfer, units, uv, uv_gbuffer, uv_policy, verify, verify_mesh_against_reference,
    verify_uv_layout, AnalyticSurface, ClearanceReport, ClosestPoint, ContactKind,
    CylindricalFeature, EdgeSelector, ExportSettings, Face, FaceSelector, GlbOptions, LineageId,
    LintFinding, LintOptions, LintProfile, LintReport, LintSeverity, Material, MeshBvh,
    MeshFeatures, MeshInvariants, Observation, PartContact, Pivot, PlanarRegion, PolyMesh, RayHit,
    RepairStats, Scene, SceneError, SectionReport, SliceabilityReport, SurfacePoint, SurfaceRef,
    Unit, UvGBuffer, UvIslandPartition, UvLayoutAudit, UvSeamEdge, VerifyOptions, VerifyResult,
    WallThicknessReport, MIN_ANALYTIC_CURVED_SEGS,
};
