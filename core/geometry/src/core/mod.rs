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

pub mod analytic;
pub mod boolean;
pub mod bvh;
pub mod curves;
pub mod deform;
pub mod export;
pub mod export_opts;
pub mod features;
pub mod import;
pub mod instancing;
pub mod invariants;
pub mod math;
pub mod mesh;
pub mod ops;
pub mod primitives;
pub mod quality;
pub mod remesh;
pub mod render;
pub mod repair;
pub mod scene;
pub mod sdf;
pub mod selector;
pub mod spatial;
pub mod step_brep;
pub mod surface_signals;
pub mod surface_view;
pub mod surfaces;
pub mod sweep;
pub mod tangents;
pub mod transfer;
pub mod units;
pub mod uv;
pub mod uv_gbuffer;
pub mod uv_policy;
pub mod verify;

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
