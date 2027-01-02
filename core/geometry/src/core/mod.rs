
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
    attributes, features, geometry_set, instancing, invariants, measure, mesh, ops, pointcloud,
    primitives, quality, scene, selector, text_object, verify,
};
pub use queries::{bvh, spatial};
pub use shaping::{contour_fit, curves, deform, dyntopo, lattice, remesh, repair, surfaces, sweep};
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
