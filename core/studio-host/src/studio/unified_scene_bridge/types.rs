//! Unified-scene bridge DTOs (requests, responses, edits).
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

/// Parses a viewport shading / render-profile name (K-REN24):
/// `legacy|solid`, `npr_v2|preview`, `npr_v3|rendered`.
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
    /// Required structured `ConstructionIr` planned by AI/user (arbitrary character/creature/prop)
    /// for production construction. Must be present unless `use_demo_fixture` is explicitly `true`.
    pub construction_ir: Option<ConstructionIr>,
    /// Explicit opt-in flag (`false` by default) to build the isolated 17-part humanoid demo/benchmark
    /// fixture when `construction_ir` is omitted. Never enabled silently in production.
    #[serde(default)]
    pub use_demo_fixture: bool,
    /// Optional explicit Rig-Lang script used alongside `constructionIr` on the single Universal path.
    pub rig_script: Option<String>,
    /// Optional StylePack ID or workspace `*.style.json` path applied to the scene.
    pub style_pack: Option<String>,
    /// Optional natural-language action prompt compiled into a `CharacterActionSequence`.
    pub prompt: Option<String>,
    /// K-REN24 viewport shading profile (`legacy|npr_v2|npr_v3`, aliases `solid|preview|rendered`).
    #[serde(default)]
    pub render_profile: Option<String>,
    /// Optional inline Material Core JSON document overriding auto-synthesized materials.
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
    /// K-REN24 viewport shading profile override for this render.
    #[serde(default)]
    pub render_profile: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedPickRequest {
    pub scene_id: String,
    #[serde(default)]
    pub time_s: f32,
    /// Normalized horizontal click coordinate in `[0, 1]` (left -> right).
    pub u: f32,
    /// Normalized vertical click coordinate in `[0, 1]` (top -> bottom).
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
    AnimeStroke {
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
    /// Translation delta `[dx, dy, dz]` in Studio Y-up meters (converted to Forma Z-up).
    pub translate: Option<[f32; 3]>,
    /// Euler rotation delta `[rx, ry, rz]` in degrees around entity centroid.
    pub rotate_deg: Option<[f32; 3]>,
    /// Uniform/per-axis scale multiplier `[sx, sy, sz]` around entity centroid.
    pub scale: Option<[f32; 3]>,
    pub material: Option<UnifiedMaterialEdit>,
    /// Interactive viewport brush (`sculpt`, `weight_paint`, `texture_paint`) at a 3D hit point.
    pub brush: Option<UnifiedBrushEdit>,
    /// Landmark-guided quad retopology on `entity_id`.
    #[serde(default)]
    pub retopo_landmarks: Option<UnifiedRetopoLandmarksInput>,
    /// Extract connected face set IDs from `entity_id` into a new standalone entity.
    #[serde(default)]
    pub extract_face_set: Option<UnifiedExtractFaceSetInput>,
    /// Non-destructive procedural modifier stack (`geometry::modifiers::ModifierStack`) for `entity_id`.
    pub modifier_stack: Option<geometry::modifiers::ModifierStack>,
    /// Stylized anime stroke FX or slash arc part (`geometry::stroke_fx`).
    pub stroke_fx: Option<UnifiedStrokeFxInput>,
    /// Lip-sync RMS `(time_s, rms)` envelope samples driving facial `ShapeKeyBank`.
    pub lipsync_rms_track: Option<Vec<(f32, f32)>>,
    pub lipsync_smile_bias: Option<f32>,
    /// Phoneme viseme timeline `(time_s, phoneme, intensity)` driving facial `ShapeKeyBank`.
    #[serde(default)]
    pub viseme_track: Option<Vec<(f32, String, f32)>>,
    /// Dynamic GPU lookdev & postFX settings (`extraLights`, `ssaoStrength`, `bloomStrength`, `dofStrength`, `pcssSoftness`, `agxTonemap`).
    #[serde(default)]
    pub lookdev_fx: Option<render_gpu::schema::NprV3Settings>,
    /// Convenience dynamic point/spot lights merged into active `NprV3Settings.extra_lights`.
    #[serde(default)]
    pub extra_lights: Option<Vec<render_gpu::schema::GpuExtraLight>>,
    /// Multi-shot sequencer timeline (`scene_core::sequencer::ShotSequencer`).
    pub sequencer: Option<scene_core::sequencer::ShotSequencer>,
    /// Post-render compositor pass chain (`scene_core::compositor::CompositorStack`).
    pub compositor: Option<scene_core::compositor::CompositorStack>,
    /// Branching compositor DAG applied after the pass chain (K-CMP1.4).
    #[serde(default)]
    pub compositor_dag: Option<scene_core::compositor::CompositorDag>,
    /// Viewport presentation mode for the DAG (K-CMP1.4).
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
    /// K-MAT19 per-vertex UVs (x,y interleaved) for the UV Editor panel.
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
    /// Live Y-up world positions for each cloth entity's pinned vertices at `timeS`,
    /// driving `TinyNedoClothAdapter.step(..., pinTargets, bodyCapsules)` at 60fps in Studio.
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
