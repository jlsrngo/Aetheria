//! sculta-core: Headless, transactional, agent-native 3D polyhedral modeling kernel.
//!
//! Designed around:
//! - Double-precision polyhedral meshes with persistent topological lineage/tags
//! - Semantic & geometric selectors (zero reliance on fragile integer indices)
//! - Tolerance-guided BVH-localized CSG booleans with coplanar tie-breaking, repair, and perturbation retry
//! - Catmull-Clark subdivision, polyhedral bevel, extrude, inset, revolve, sweep, shell, solidify, deformers
//! - Copy-on-write (Arc) transactional snapshots/rollback and automatic topological invariants
//! - Compact (~100-token) spatial/topological observation & delta channel
//! - Native binary GLB (glTF 2.0 Y-up), analytic B-Rep STEP AP214, 3MF, OBJ, and binary STL export
//! - A scene-level model length unit (default metre) that unit-aware exporters (3MF, STEP, GLB) honour
//!
//! Grouped by concern: [`model`] (mesh/scene), [`csg`] (booleans & implicits), [`shaping`]
//! (deformers & sweeps), [`surface`] (signals, tangents, UV), [`io`] (import/export),
//! [`queries`] (BVH & spatial), [`foundation`] (math & units), and [`render`] (headless
//! preview). Every module is also re-exported at `core::<module>` so existing public
//! paths stay stable.

pub mod csg;
pub mod foundation;
pub mod io;
pub mod model;
pub mod queries;
pub mod render;
pub mod shaping;
pub mod surface;

pub use csg::{analytic, boolean, metaball, sdf};
pub use foundation::{math, units};
pub use io::{alembic, export, export_opts, import, step_brep};
pub use model::{
    attributes, features, geometry_set, instancing, invariants, mesh, ops, pointcloud, primitives,
    quality, scene, selector, text_object, verify,
};
pub use queries::{bvh, spatial};
pub use shaping::{curves, deform, dyntopo, lattice, remesh, repair, surfaces, sweep};
pub use surface::{
    surface_signals, surface_view, tangents, transfer, uv, uv_gbuffer, uv_policy,
};

pub use analytic::{AnalyticSurface, SurfaceRef, MIN_ANALYTIC_CURVED_SEGS};
pub use bvh::{ClosestPoint, MeshBvh, RayHit};
pub use export_opts::{ExportSettings, GlbOptions};
pub use features::{CylindricalFeature, MeshFeatures, PlanarRegion, WallThicknessReport};
pub use invariants::{LintFinding, LintOptions, LintProfile, LintReport, LintSeverity, MeshInvariants};
pub use mesh::{Face, LineageId, Material, Pivot, PolyMesh};
pub use repair::{fair_mesh_cotangent, repair_topology, RepairStats};
pub use scene::{Observation, Scene, SceneError};
pub use selector::{EdgeSelector, FaceSelector};
pub use spatial::{ClearanceReport, ContactKind, PartContact, SectionReport};
pub use units::Unit;
pub use uv_gbuffer::{SurfacePoint, UvGBuffer, UvIslandPartition, UvSeamEdge};
pub use verify::{
    adaptive_face_budget, check_sliceability, compute_volumetric_iou, mesh_deterministic_hash,
    points_inside_winding, verify_mesh_against_reference, verify_uv_layout, SliceabilityReport,
    UvLayoutAudit, VerifyOptions, VerifyResult,
};
