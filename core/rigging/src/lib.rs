//! Aetheria Unified Rigging, IK, Skinning, Lint & Language Kernel (`rigging`).
//!
//! Consolidates:
//! - [`bonedry_core`], [`bonedry_bind`], [`bonedry_solve`], [`bonedry_lint`]: Low-level GVB,
//!   CoR skinning, IK/FABRIK/XPBD solvers, and organic hygiene linters.
//! - [`core`]: High-level arbitrary `RigSystem`, Forma DQS/GVB/CoR binding, and body colliders.
//! - [`lang`]: Rig-Pipe formal GBNF grammar, parser, and transactional evaluator.

pub mod bonedry_bind;
pub mod bonedry_core;
pub mod bonedry_lint;
pub mod bonedry_solve;
pub mod core;
pub mod lang;
pub mod shapekeys;

pub use core::{
    bind_forma_mesh_auto, bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid, bonedry_bridge,
    colliders, compute_body_capsules_yup, compute_body_sphere_colliders_zup, compute_cor_centers,
    compute_forma_polyhedral_inertia, compute_heat_auto_weights, compute_inverse_quartic_weights,
    constraints, detect_skin_collapse, evaluate_cor_skinning, evaluate_dqs_skinning,
    evaluate_forma_skin_quality, evaluate_indexed_fk, evaluate_lbs_skinning,
    evaluate_rig_constraints, forma_poly_to_bonedry_mesh, gvb, lint_rig_with_bonedry,
    point_segment_distance, rig_scene, skeleton, skinning, solve_cone_limited_fabrik_chain,
    solve_two_bone_analytic_ik, BodyCapsuleCollider, BodySphereCollider, BoneWorldPose,
    DriverChannel, DualQuat, JointLimits, RigBone, RigConstraint, RigHygieneReport, RigSkeleton,
    RigSystem, SkinBinding, SkinCollapseReport, SkinPoseConfig, SkinQualityReport, VertexWeights,
};
