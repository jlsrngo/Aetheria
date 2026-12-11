//! Aetheria Unified Rigging, IK, Skinning, Lint & Language Kernel (`rigging`).
//!
//! Consolidates:
//! - [`bind`], [`solve`], [`lint`]: GVB/CoR skinning, IK/FABRIK/XPBD solvers, and organic
//!   hygiene linters.
//! - [`core`]: High-level arbitrary `RigSystem`, Forma DQS/GVB/CoR binding, body colliders,
//!   plus the low-level rig graph, clip, math, mesh, DSL, and transactional state kernel.
//! - [`lang`]: Rig-Pipe formal GBNF grammar, parser, and transactional evaluator.

pub mod bind;
pub mod core;
pub mod lang;
pub mod lint;
pub mod shapekeys;
pub mod solve;

pub use core::{
    bind_forma_mesh_auto, bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid, bridge,
    colliders, compute_body_capsules_yup, compute_body_sphere_colliders_zup, compute_cor_centers,
    compute_forma_polyhedral_inertia, compute_heat_auto_weights, compute_inverse_quartic_weights,
    bind_forma_mesh_bbw, bind_forma_mesh_bone_heat, bone_envelope_weight, compute_bbw_weights,
    compute_bone_heat_weights,
    compute_envelope_factors, compute_envelope_weights, constraints,
    detect_skin_collapse, evaluate_cor_skinning, evaluate_deform_stack, evaluate_driver_system,
    evaluate_dqs_skinning, evaluate_rbf_system, pose_descriptor,
    evaluate_dqs_skinning_scaled, evaluate_forma_skin_quality, evaluate_indexed_fk,
    evaluate_lbs_skinning, mix_envelope_weights, BbwParams, DeformStackEntry, DeformStackKind,
    EnvelopeMixMode, MeshDeformBinding, SurfaceDeformPin,
    WeightBrushMode, WeightEditFalloff, WeightFalloff, WeightMixMode, WeightTransferMode,
    bake_twist_bones_for_mesh, bone_weight_mask, clean_weights, compute_mirror_pairs,
    distribute_twist_pose, levels_weights, limit_total_weights, mirror_weights,
    normalize_all_weights, prune_bone_weights, quantize_weights, selection_mask_from_faces,
    transfer_weights, weight_paint_stroke, weight_vg_edit, weight_vg_mix, weight_vg_proximity,
    evaluate_rig_constraints, forma_poly_to_rig_mesh, gvb, lint_rig_hygiene,
    bone_effectively_visible, bone_head_trajectory, bone_screen_positions, bones_in_box,
    bones_in_frustum, bones_in_lasso, bones_to_selection_set, motion_path_tangents,
    pick_bone, pick_bones_sorted, point_segment_distance, resample_path_uniform, rig_scene,
    set_collection_solo, set_collection_visible, skeleton, skinning,
    solve_cone_limited_fabrik_chain,
    solve_two_bone_analytic_ik, BodyCapsuleCollider, BodySphereCollider, BoneWorldPose,
    DriverChannel, DriverCombination, DriverInstance, DriverSpace, DriverTarget, DriverVariable,
    DrvChannel, DualQuat, JointLimits, RbfCenter, RbfSystem, RigBone, RigConstraint,
    RigHygieneReport, RigSkeleton,
    RigSystem, RigifyOutput, RigifyWidgetSpec, SkinBinding, SkinCollapseReport, SkinPoseConfig,
    SkinQualityReport, VertexWeights, WidgetKind, apply_ik_fk_switch, apply_pose_asset,
    assign_widget_shapes, blend_pose_assets, capture_pose, mirror_pose_asset, PoseAsset,
    PoseBoneTransform, PoseLibrary,
    collect_widget_meshes, generate_rigify, generate_widget_mesh, widget_mesh_for_bone,
    BoneWidgetKind,
};
