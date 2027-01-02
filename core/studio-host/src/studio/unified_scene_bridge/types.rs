use crate::engine::bridges::hullyeah_bridge::ConditioningProvenance;
use crate::engine::unified_scene::{
    BodyCapsuleSummary, BoneKeyframe, CharacterActionSequence, ClothBindingSpec,
};
use crate::engine::universal_construction::ConstructionIr;
use rigging::RigHygieneReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_true() -> bool {
    true
}

pub fn parse_render_profile(name: &str) -> Result<render_gpu::renderer::RenderProfile, String> {
    use render_gpu::renderer::RenderProfile;
    match name.trim().to_ascii_lowercase().as_str() {
        "legacy" | "solid" => Ok(RenderProfile::Legacy),
        "npr_v2" | "nprv2" | "preview" | "material_preview" => Ok(RenderProfile::NprV2),
        "npr_v3" | "nprv3" | "rendered" | "eevee" => Ok(RenderProfile::NprV3),
        other => Err(format!(
            "[CHECK] unknown render_profile '{other}' (use legacy|npr_v2|npr_v3)"
        )),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedBuildRequest {
    pub scene_id: Option<String>,
    pub object_id: Option<String>,
    pub construction_ir: Option<ConstructionIr>,
    #[serde(default)]
    pub use_demo_fixture: bool,
    pub rig_script: Option<String>,
    pub style_pack: Option<String>,
    pub prompt: Option<String>,
    #[serde(default)]
    pub render_profile: Option<String>,
    pub material_doc: Option<String>,
    #[serde(default = "default_true")]
    pub condition_torso: bool,
    #[serde(default = "default_true")]
    pub bake_materials: bool,
    pub sequence: Option<CharacterActionSequence>,
    pub ragdoll_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedEntitySummary {
    pub id: String,
    pub part_type: String,
    pub parent: Option<String>,
    pub rig_group: Option<String>,
    pub mesh_revision: u64,
    pub conditioning_provenance: Option<ConditioningProvenance>,
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
    pub has_baked_material: bool,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedBuildResponse {
    pub scene_id: String,
    pub object_id: String,
    pub duration_sec: f32,
    pub sequence: CharacterActionSequence,
    pub entities: Vec<UnifiedEntitySummary>,
    pub rig_hygiene: RigHygieneReport,
    pub cloth_bindings: Vec<ClothBindingSpec>,
    pub baked_material_count: usize,
    pub motion_frame_count: usize,
    pub ragdoll_enabled: bool,
    pub ragdoll_body_count: usize,
    pub bone_keyframes: Vec<BoneKeyframe>,
    pub motion_phase_tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedEvaluateRequest {
    pub scene_id: String,
    #[serde(default)]
    pub time_s: f32,
    #[serde(default)]
    pub step_physics: bool,
    #[serde(default)]
    pub step_cloth: bool,
    pub horizontal_vel: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BonePoseSummary {
    pub head: [f32; 3],
    pub tail: [f32; 3],
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedEvaluateResponse {
    pub scene_id: String,
    pub time_s: f32,
    pub motion_applied_bones: Vec<String>,
    pub bone_poses: BTreeMap<String, BonePoseSummary>,
    pub part_count: usize,
    pub ground_state: String,
    pub foot_y: f32,
    pub cloth_max_displacement: f32,
    pub cloth_bindings: Vec<ClothBindingSpec>,
    pub body_capsules: Vec<BodyCapsuleSummary>,
    pub ragdoll_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedRenderRequest {
    pub scene_id: String,
    #[serde(default)]
    pub time_s: f32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub backend: Option<String>,
    #[serde(default)]
    pub path_traced: bool,
    pub spp: Option<u32>,
    #[serde(default)]
    pub camera_orbit_deg: f32,
    pub camera_pitch_deg: Option<f32>,
    pub camera_distance: Option<f32>,
    pub camera_pan: Option<[f32; 2]>,
    #[serde(default)]
    pub transparent_background: bool,
    #[serde(default)]
    pub render_profile: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedPickRequest {
    pub scene_id: String,
    #[serde(default)]
    pub time_s: f32,
    pub u: f32,
    pub v: f32,
    pub aspect: Option<f32>,
    #[serde(default)]
    pub camera_orbit_deg: f32,
    pub camera_pitch_deg: Option<f32>,
    pub camera_distance: Option<f32>,
    pub camera_pan: Option<[f32; 2]>,
    #[serde(default)]
    pub transparent_background: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedPickResponse {
    pub entity_id: Option<String>,
    pub hit_point: Option<[f32; 3]>,
    pub distance: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedMaterialEdit {
    pub base_color: Option<[f32; 3]>,
    pub metallic: Option<f32>,
    pub roughness: Option<f32>,
    pub preset: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedBrushEdit {
    pub mode: String,
    pub hit_point: [f32; 3],
    pub radius: Option<f32>,
    pub strength: Option<f32>,
    pub color: Option<[f32; 3]>,
    pub sculpt_kind: Option<String>,
    pub bone_name: Option<String>,
    #[serde(default)]
    pub falloff: Option<String>,
    #[serde(default)]
    pub cavity_automask: Option<f64>,
    #[serde(default)]
    pub cavity_invert: Option<bool>,
    #[serde(default)]
    pub dyntopo_max_edge: Option<f64>,
    #[serde(default)]
    pub dir: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedRetopoLandmarksInput {
    pub curves: Vec<Vec<[f32; 3]>>,
    #[serde(default)]
    pub max_angle_deg: Option<f64>,
    #[serde(default)]
    pub retopo: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedExtractFaceSetInput {
    pub set_ids: Vec<u32>,
    pub target_entity_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UnifiedStrokeFxInput {
    #[serde(alias = "animeStroke")]
    StrokeFx {
        entity_id: String,
        points: Vec<geometry::stroke_fx::StrokePoint>,
        #[serde(default)]
        radial_sides: Option<usize>,
        #[serde(default)]
        color: Option<[f32; 4]>,
        #[serde(default)]
        emissive: Option<[f32; 3]>,
    },
    SlashArc {
        entity_id: String,
        origin: [f64; 3],
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        max_width: f64,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        color: Option<[f32; 4]>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedEditRequest {
    pub scene_id: String,
    pub entity_id: Option<String>,
    pub translate: Option<[f32; 3]>,
    pub rotate_deg: Option<[f32; 3]>,
    pub scale: Option<[f32; 3]>,
    pub material: Option<UnifiedMaterialEdit>,
    pub brush: Option<UnifiedBrushEdit>,
    #[serde(default)]
    pub retopo_landmarks: Option<UnifiedRetopoLandmarksInput>,
    #[serde(default)]
    pub extract_face_set: Option<UnifiedExtractFaceSetInput>,
    pub modifier_stack: Option<geometry::modifiers::ModifierStack>,
    #[serde(default)]
    pub geo_node_graphs: Option<Vec<geometry::nodes::GeometryNodeGraph>>,
    pub stroke_fx: Option<UnifiedStrokeFxInput>,
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
    pub lipsync_smile_bias: Option<f32>,
    #[serde(default)]
    pub viseme_track: Option<Vec<(f32, String, f32)>>,
    #[serde(default)]
    pub lookdev_fx: Option<render_gpu::schema::NprV3Settings>,
    #[serde(default)]
    pub extra_lights: Option<Vec<render_gpu::schema::GpuExtraLight>>,
    pub sequencer: Option<scene_core::sequencer::ShotSequencer>,
    pub compositor: Option<scene_core::compositor::CompositorStack>,
    #[serde(default)]
    pub compositor_dag: Option<scene_core::compositor::CompositorDag>,
    #[serde(default)]
    pub compositor_viewport_mode: scene_core::compositor::ViewportCompositorMode,
    pub sequence: Option<CharacterActionSequence>,
    pub bone_keyframes: Option<Vec<BoneKeyframe>>,
    pub ragdoll_enabled: Option<bool>,
    #[serde(default = "default_true")]
    pub rebake_material: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedMeshRequest {
    pub scene_id: String,
    #[serde(default)]
    pub time_s: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedMeshPartSnapshot {
    pub id: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub is_cloth: bool,
    pub centroid: [f32; 3],
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedMeshResponse {
    pub scene_id: String,
    pub time_s: f32,
    pub parts: Vec<UnifiedMeshPartSnapshot>,
    pub body_capsules: Vec<BodyCapsuleSummary>,
    pub cloth_pin_targets: BTreeMap<String, Vec<[f32; 3]>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedEditResponse {
    pub scene_id: String,
    pub duration_sec: f32,
    pub entities: Vec<UnifiedEntitySummary>,
    pub cloth_bindings: Vec<ClothBindingSpec>,
    pub baked_material_count: usize,
    pub motion_frame_count: usize,
    pub ragdoll_enabled: bool,
    pub ragdoll_body_count: usize,
    pub bone_keyframes: Vec<BoneKeyframe>,
    pub motion_phase_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedRenderResponse {
    pub scene_id: String,
    pub time_s: f32,
    pub width: u32,
    pub height: u32,
    pub backend: String,
    pub png_base64: String,
    pub backend_summary: Option<String>,
    pub render_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedExportRequest {
    pub scene_id: String,
    pub format: Option<String>,
    #[serde(default)]
    pub time_s: f32,
    pub workspace_dir: Option<String>,
    pub output_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedExportResponse {
    pub scene_id: String,
    pub format: String,
    pub byte_length: usize,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub validated: bool,
    pub saved_path: Option<String>,
    pub glb_base64: Option<String>,
}
