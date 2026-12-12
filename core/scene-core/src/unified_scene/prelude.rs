//! Imports shared by the unified-scene submodules.
pub(super) use crate::bridges::forma_bridge::{poly_mesh_to_mesh_data, z_up_to_y_up};
pub(super) use crate::bridges::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, hullyeah_unwrap_and_pack_forma_mesh, ConditioningOp,
    ConditioningProvenance,
};
pub(super) use crate::bridges::jolteon_bridge::{
    render_parts_direct_offline_cpu, render_parts_direct_offline_cpu_ex, DirectJolteonPart,
    OfflineDof, OfflineRenderOptions,
};
pub(super) use crate::bridges::rig_core_bridge::{
    build_skinned_mesh_data_with_poses, export_arbitrary_rig_glb_with_materials_and_animation,
    export_evaluated_parts_glb_bytes, EvaluatedGlbPart, RigGlbAnimationClip,
};
pub(super) use crate::datablocks::{
    BakedMaterialDatablock, DatablockStore, EvaluatedFrameKey, MaterialDatablockKey,
};
pub(super) use crate::depsgraph::{DeterministicHasher, SceneDepsgraph};
pub(super) use crate::forma_texture_painter::bake_part_with_material_system_ext;
pub(super) use crate::style_pack::FaceLook;
pub(super) use crate::style_pack::{resolve_style_pack, StylePackSpec};
pub(super) use crate::universal_construction::{
    plan_and_build_session, ConstructionBuildResult, ConstructionIr,
};
pub(super) use geometry::core::verify::mesh_deterministic_hash;
pub(super) use geometry::core::PolyMesh;
pub(super) use geometry::lang::session::FormaSession;
pub(super) use glam::{Mat4, Vec3};
pub(super) use material::lang::{eval_material_doc, MaterialSystem};
pub(super) use material::{BakedMaterialMaps, PresetRegistry, ToonOverride};
pub(super) use motion::lang::eval_motion_json;
pub(super) use motion::{
    BodyCreationSettings, GroundState, JoltCharacterVirtual, JoltPhysicsSystem, JoltRagdoll,
    PhysicsAdapter, SimulationWorld, XpbdSoftBody, XpbdSoftBodyConfig, XpbdSphereCollider,
};
pub(super) use render_gpu::camera::Camera3D;
pub(super) use render_gpu::mesh::MeshData;
pub(super) use render_gpu::renderer::{
    DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace,
};
pub(super) use render_gpu::schema::NprV3Settings;
pub(super) use rigging::lang::{eval_rig_script_with_meshes, RigObservation};
pub(super) use rigging::{
    bind_forma_mesh_auto, bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid,
    evaluate_forma_skin_quality, BoneWorldPose, RigHygieneReport, RigSystem, SkinPoseConfig,
    SkinQualityReport,
};
pub(super) use serde::{Deserialize, Serialize};
pub(super) use std::collections::BTreeMap;
pub(super) use std::sync::Arc;
