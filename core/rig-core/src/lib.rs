//! rig-core: Compositional Arbitrary Rigging, Constraints, Drivers & Forma DQS Skinning Kernel.
//!
//! Mirrors `forma-core` (Geometry) and `motion-core` (Motion & Physics):
//! pure-CPU, zero GPU dependency, WASM-safe, and free of hardcoded humanoid presets.

pub mod constraints;
pub mod gvb;
pub mod rig_scene;
pub mod skeleton;
pub mod skinning;

pub use constraints::{evaluate_rig_constraints, DriverChannel, RigConstraint};
pub use gvb::{
    bind_forma_mesh_geodesic_voxel, compute_cor_centers, detect_skin_collapse,
    evaluate_cor_skinning, SkinCollapseReport,
};
pub use rig_scene::RigSystem;
pub use skeleton::{BoneWorldPose, JointLimits, RigBone, RigSkeleton};
pub use skinning::{
    bind_forma_mesh_auto, bind_forma_mesh_rigid, evaluate_dqs_skinning, evaluate_lbs_skinning,
    SkinBinding, VertexWeights,
};
