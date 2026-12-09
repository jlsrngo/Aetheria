//! Core Compositional Arbitrary Rigging, Constraints, Drivers & Forma DQS/GVB/CoR Skinning (`rigging::core`).

pub mod bonedry_bridge;
pub mod colliders;
pub mod constraints;
pub mod gvb;
pub mod rig_scene;
pub mod skeleton;
pub mod skinning;

pub use crate::bonedry_bind::{SkinPoseConfig, SkinQualityReport};
pub use bonedry_bridge::{
    compute_forma_polyhedral_inertia, forma_poly_to_bonedry_mesh, lint_rig_with_bonedry,
    solve_cone_limited_fabrik_chain, solve_two_bone_analytic_ik, RigHygieneReport,
};
pub use colliders::{
    compute_body_capsules_yup, compute_body_sphere_colliders_zup, BodyCapsuleCollider,
    BodySphereCollider,
};
pub use constraints::{evaluate_rig_constraints, DriverChannel, RigConstraint};
pub use gvb::{
    bind_forma_mesh_geodesic_voxel, compute_cor_centers, detect_skin_collapse,
    evaluate_cor_skinning, evaluate_forma_skin_quality, SkinCollapseReport,
};
pub use rig_scene::RigSystem;
pub use skeleton::{evaluate_indexed_fk, BoneWorldPose, JointLimits, RigBone, RigSkeleton};
pub use skinning::{
    bind_forma_mesh_auto, bind_forma_mesh_rigid, compute_heat_auto_weights,
    compute_inverse_quartic_weights, evaluate_dqs_skinning, evaluate_lbs_skinning,
    point_segment_distance, DualQuat, SkinBinding, VertexWeights,
};
