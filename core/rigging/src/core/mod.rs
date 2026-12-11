//! Core Compositional Arbitrary Rigging, Constraints, Drivers & Forma DQS/GVB/CoR Skinning
//! (`rigging::core`), plus the low-level rig graph, clip, math, mesh, DSL, and transactional
//! state kernel.
//!
//! Grouped by concern: [`graph`] (rig DAG & scene), [`anim`] (clips, cloth, DSL, 2D kernel),
//! [`deform`] (GVB/CoR/DQS/LBS), and [`drivers`] (constraints). Every module is also
//! re-exported at `core::<module>` so existing public paths stay stable.

pub mod anim;
pub mod deform;
pub mod drivers;
pub mod generate;
pub mod graph;

pub use anim::{addon, clip, cloth, d2, dsl, dsl_spec, gamedev};
pub use deform::{gvb, skinning};
pub use drivers::constraints;
pub use graph::{bridge, colliders, math, mesh, picking, pose_library, rig, rig_scene, skeleton, tx, widgets};
pub use picking::{
    bone_effectively_visible, bone_screen_positions, bones_in_box, bones_in_frustum,
    bones_in_lasso, bones_to_selection_set, pick_bone, pick_bones_sorted, set_collection_solo,
    set_collection_visible,
};
pub use widgets::{
    assign_widget_shapes, collect_widget_meshes, generate_widget_mesh, widget_mesh_for_bone,
    BoneWidgetKind,
};
pub use graph::pose_library::{
    apply_pose_asset, blend_pose_assets, capture_pose, mirror_pose_asset, PoseAsset,
    PoseBoneTransform, PoseLibrary,
};

pub use crate::bind::{SkinPoseConfig, SkinQualityReport};
pub use addon::{
    AddonManifest, BoneDryAddon, ExportArtifact, ExportContext, ExportContext2D, ExporterAddon,
    LintIssue, LintReport, LintRuleAddon, LintSeverity, RigProfileAddon, SweptCollision,
};
pub use bridge::{
    compute_forma_polyhedral_inertia, forma_poly_to_rig_mesh, lint_rig_hygiene,
    solve_cone_limited_fabrik_chain, solve_two_bone_analytic_ik, RigHygieneReport,
};
pub use clip::{Clip, JointTrack, LinkTrack};
pub use cloth::{
    ClothGarment3D, ClothMaterial, ClothPin3D, ClothTrack3D, GroomCurves3D, GroomTrack3D,
};
pub use colliders::{
    compute_body_capsules_yup, compute_body_sphere_colliders_zup, BodyCapsuleCollider,
    BodySphereCollider,
};
pub use constraints::{evaluate_rig_constraints, DriverChannel, RigConstraint};
pub use drivers::driver_system::{
    evaluate_driver_system, evaluate_rbf_system, pose_descriptor, DriverCombination,
    DriverInstance, DriverSpace, DriverTarget, DriverVariable, DrvChannel, RbfCenter, RbfSystem,
};
pub use generate::catalog::{
    add_limb_feature, add_spine_head_feature, build_metarig, metarig_catalog, tag_metarig_bones,
};
pub use generate::rigify::{
    apply_ik_fk_switch, generate_rigify, RigifyOutput, RigifyWidgetSpec, WidgetKind,
};
pub use d2::{
    Aabb2, Clip2D, ClothGarment2D, ClothPin2D, ClothTrack2D, DeformMode2D, DrawOrderEvent2D,
    EqualityConstraint2D, IkConstraint2D, IkSolver2DKind, Joint2D, JointKind2D, JointTrack2D,
    Link2D, LinkTrack2D, MassProps2D, Mat2, Mesh2D, PathConstraint2D, PathSpacing2D, Rig2D, Rot2,
    Shape2D, SkinnedMesh2D, Style2D, SvgImportOptions, SvgPart, Transform2D,
    TransformConstraint2D, Vec2,
};
pub use gamedev::{
    AnimEvent, EquippedProp2D, EquippedProp3D, FacialTrack, HitboxKind, HitboxWindow2D,
    HitboxWindow3D, RootMotionMode, SlotSwap2D, SmearArc2D, SmearArc3D, Socket2D, Socket3D,
    StateMachineSpec, StateNodeSpec, StateTransitionSpec,
};
pub use gvb::{
    bind_forma_mesh_geodesic_voxel, compute_cor_centers, detect_skin_collapse,
    evaluate_cor_skinning, evaluate_forma_skin_quality, SkinCollapseReport,
};
pub use math::{Aabb, DMat, Mat3, Quat, ThinSvd, Transform, Vec3};
pub use mesh::{Axis, MaterialPbr, TriMesh};
pub use rig::{
    ActuatorSpec, DeformMode, EqualityConstraint, Joint, JointId, JointKind, Link, LinkId,
    MassProperties, PistonSpec, RigGraph, SkinnedMesh, TendonSpec,
};
pub use rig_scene::RigSystem;
pub use skeleton::{
    bone_head_trajectory, evaluate_indexed_fk, motion_path_tangents, resample_path_uniform,
    BoneWorldPose, JointLimits, RigBone, RigSkeleton,
};
pub use skinning::{
    bind_forma_mesh_auto, bind_forma_mesh_bbw, bind_forma_mesh_bone_heat,
    bind_forma_mesh_rigid, bone_envelope_weight, compute_bbw_weights, compute_bone_heat_weights,
    compute_envelope_factors,
    compute_envelope_weights, compute_heat_auto_weights, compute_inverse_quartic_weights,
    evaluate_deform_stack, evaluate_dqs_skinning, evaluate_dqs_skinning_scaled,
    evaluate_lbs_skinning, mix_envelope_weights, point_segment_distance, BbwParams,
    DeformStackEntry, DeformStackKind, DualQuat, EnvelopeMixMode, MeshDeformBinding,
    SkinBinding, SurfaceDeformPin, VertexWeights, WeightBrushMode, WeightEditFalloff,
    WeightFalloff, WeightMixMode, WeightTransferMode, bake_twist_bones_for_mesh,
    bone_weight_mask, clean_weights, compute_mirror_pairs, distribute_twist_pose,
    levels_weights, limit_total_weights, mirror_weights,
    normalize_all_weights, prune_bone_weights, quantize_weights, selection_mask_from_faces,
    transfer_weights, weight_paint_stroke, weight_vg_edit, weight_vg_mix, weight_vg_proximity,
};
pub use tx::{SceneDomain, SceneState, TxStore};
