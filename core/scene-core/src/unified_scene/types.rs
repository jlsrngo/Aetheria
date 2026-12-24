use super::prelude::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualStyleSpec {
    pub face_preset: String,
    pub outline_color: [f32; 4],
    pub outline_width: f32,
    pub shade_shift: f32,
    pub shade_toony: f32,
    pub rim_strength: f32,
    pub shadow_tint: [f32; 3],
    pub normal_scale: f32,
    pub background_color: [f32; 4],
}

impl Default for VisualStyleSpec {
    fn default() -> Self {
        Self {
            face_preset: "anchored_visage_stylized".to_string(),
            outline_color: [0.16, 0.11, 0.09, 1.0],
            outline_width: 0.0028,
            shade_shift: -0.08,
            shade_toony: 0.78,
            rim_strength: 0.24,
            shadow_tint: [0.76, 0.70, 0.68],
            normal_scale: 0.14,
            background_color: [0.96, 0.95, 0.93, 1.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "backend", rename_all = "snake_case")]
pub enum RenderBackend {
    AetheriaWgpu,
    JolteonCpu { path_traced: bool, spp: u32 },
}

pub use motion::{CharacterActionKind, CharacterActionSequence, CharacterActionStep};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoneKeyframe {
    pub bone: String,
    pub time_s: f32,
    pub rotation_deg: [f32; 3],
    #[serde(default)]
    pub position_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub ease: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothBindingSpec {
    pub entity_id: String,
    pub parent_bone: String,
    pub pinned_vertices: Vec<usize>,
    pub gravity: [f32; 3],
    pub damping: f32,
    pub stiffness: f32,
    #[serde(default)]
    pub rest_positions_yup: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyCapsuleSummary {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneEntity {
    pub id: String,
    pub parent_id: Option<String>,
    #[serde(default)]
    pub parent_bone: Option<String>,
    pub role: String,
    pub rig_group: Option<String>,
    pub material_id: Option<String>,
    pub forma_part: String,
    pub mesh_revision: u64,
    pub conditioning_provenance: Option<ConditioningProvenance>,
    pub bounds: ([f64; 3], [f64; 3]),
}

#[derive(Debug, Clone)]
pub struct EvaluatedPartGeometry {
    pub entity_id: String,
    pub mesh_data: MeshData,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub shader_params: std::collections::BTreeMap<String, f32>,
}

#[derive(Debug, Clone)]
pub struct EvaluatedGpStroke {
    pub datablock: String,
    pub layer_index: usize,
    pub stroke: crate::grease_pencil::GpStroke,
    pub props: crate::grease_pencil::GpLayerProps,
    pub material: Option<String>,
    pub blend_mode: crate::grease_pencil::GpBlendMode,
    pub mask_datablock: Option<String>,
    pub mask_layer: Option<String>,
    pub mask_invert: bool,
    pub layer_visible: bool,
    pub onion_fade: Option<f32>,
    pub onion_before: bool,
    pub alpha_scale: f32,
}

#[derive(Debug, Clone)]
pub struct EvaluatedSceneFrame {
    pub time_s: f32,
    pub poses: BTreeMap<String, BoneWorldPose>,
    pub motion_applied_bones: Vec<String>,
    pub parts: BTreeMap<String, EvaluatedPartGeometry>,
    pub camera_params: BTreeMap<String, f64>,
    pub light_params: BTreeMap<String, f64>,
    pub gp_strokes: Vec<EvaluatedGpStroke>,
    pub gp_parameters: BTreeMap<String, f64>,
    pub soft_body_positions: BTreeMap<String, Vec<[f32; 3]>>,
    pub particles: BTreeMap<String, Vec<motion::Particle3dSample>>,
    pub hair_strands: BTreeMap<String, Vec<Vec<[f32; 3]>>>,
    pub volume_grids: BTreeMap<String, render_cpu::cpu::volume::VolumeGridBox>,
    pub evaluated_speakers: Vec<crate::sequencer::audio_mix::EvaluatedSceneSpeaker>,
}

pub struct UnifiedScene {
    pub object_id: String,
    pub entities: BTreeMap<String, SceneEntity>,
    pub build_order: Vec<String>,
    pub session: FormaSession,
    pub rig: Option<RigSystem>,
    pub motion: Option<SimulationWorld>,
    pub motion_duration_s: f32,
    pub material_system: Option<MaterialSystem>,
    pub baked_materials: BTreeMap<String, (BakedMaterialMaps, Option<ToonOverride>)>,
    pub compiled_wgsl_materials: BTreeMap<String, String>,
    pub construction_result: Option<ConstructionBuildResult>,
    pub jolt_world: Option<JoltPhysicsSystem>,
    pub jolt_character: Option<JoltCharacterVirtual>,
    pub jolt_ragdoll: Option<JoltRagdoll>,
    pub jolt_ragdoll_rest_rots: BTreeMap<String, glam::Quat>,
    pub jolt_ground_y: Option<f32>,
    pub jolt_origin_xz: [f32; 2],
    pub cloth_bindings: BTreeMap<String, ClothBindingSpec>,
    pub active_cloths: BTreeMap<String, XpbdSoftBody>,
    pub point_caches: motion::PointCacheSet,
    pub particle_sims: BTreeMap<String, motion::ParticleSim>,
    pub soft_bodies: BTreeMap<String, motion::SoftBody>,
    pub rigid_bodies: BTreeMap<String, RigidBodyComponent>,
    pub volume_sims: BTreeMap<String, motion::VolumeGrid3D>,
    pub ocean_sims: BTreeMap<String, motion::OceanSim>,
    pub liquid_sims: BTreeMap<String, motion::LiquidSim>,
    pub dynamic_paint_canvases: BTreeMap<String, motion::DynamicPaintCanvas>,
    pub hair_systems: BTreeMap<String, motion::HairSystem>,
    pub hair_params: BTreeMap<String, motion::HairSimParams>,
    pub geo_node_graphs: BTreeMap<String, Vec<geometry::nodes::GeometryNodeGraph>>,
    pub last_cloth_time_s: f32,
    pub bone_keyframes: Vec<BoneKeyframe>,
    pub motion_phase_tags: Vec<String>,
    pub visual_style: VisualStyleSpec,
    pub style_id: Option<String>,
    pub render_profile: Option<RenderProfile>,
    pub npr_v3_settings: Option<NprV3Settings>,
    pub face_look: Option<FaceLook>,
    pub depsgraph: SceneDepsgraph,
    pub datablocks: DatablockStore,
    pub modifier_stacks: BTreeMap<String, geometry::modifiers::ModifierStack>,
    pub modifier_fcurves: BTreeMap<(String, usize, String), (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    pub lipsync_rms_track: Vec<(f32, f32)>,
    pub lipsync_smile_bias: f32,
    pub viseme_track: Vec<(f32, String, f32)>,
    pub emitter_specs: Vec<(String, [f32; 3], motion::EmitterSpecV1, f32)>,
    pub material_keyframes: Vec<(String, String, f32, f32)>,
    pub action_registry: BTreeMap<String, motion::ActionClip>,
    pub anim_data: BTreeMap<String, motion::AnimData>,
    pub material_fcurves: BTreeMap<(String, String), (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    pub camera_fcurves: BTreeMap<String, (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    pub timeline_markers: Vec<motion::TimelineMarker>,
    pub view_layers: Vec<ViewLayerSpec>,
    pub active_view_layer: Option<String>,
    pub view_layers_full: Vec<crate::viewlayer::ViewLayer>,
    pub sequencer: Option<crate::sequencer::ShotSequencer>,
    pub compositor: Option<crate::compositor::CompositorStack>,
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    pub compositor_viewport_mode: crate::compositor::ViewportCompositorMode,
    pub sculpt_sessions: BTreeMap<String, (u64, geometry::core::deform::SculptSession)>,
    pub paint_sessions: BTreeMap<String, PaintSession>,
    pub collections: crate::collection::CollectionTree,
    pub light_linking: crate::viewlayer::LightLinkingSet,
    pub grease_pencil_datablocks: BTreeMap<String, crate::grease_pencil::GreasePencilDatablock>,
    pub rig2d_placements: Vec<crate::bridges::rig2d_bridge::Rig2dPlacement>,
    pub gp_parameter_overrides: BTreeMap<String, (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    pub gp_onion_preview: bool,
    pub vse_audio_stack: Option<crate::sequencer::StripStack>,
    pub vse_audio_sources: BTreeMap<String, Vec<f32>>,
    pub audio_speakers: Vec<crate::sequencer::audio_mix::SceneSpeaker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigidBodyKind {
    Active,
    Passive,
    Kinematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigidShapeKind {
    Box,
    Sphere,
    Capsule,
    Cylinder,
    Cone,
    ConvexHull,
    Compound,
}

#[derive(Debug, Clone)]
pub struct RigidBodyComponent {
    pub entity_id: String,
    pub body_id: motion::JoltBodyId,
    pub kind: RigidBodyKind,
    pub init_position: glam::Vec3,
    pub init_rotation: glam::Quat,
}

#[derive(Debug, Clone)]
pub struct PaintSession {
    pub canvas: material::PaintCanvas,
    pub mesh_revision: u64,
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewLayerSpec {
    pub name: String,
    #[serde(default)]
    pub holdout_entities: Vec<String>,
    #[serde(default)]
    pub indirect_only_entities: Vec<String>,
    #[serde(default = "default_true_vl")]
    pub use_for_rendering: bool,
    #[serde(default)]
    pub samples_override: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_override: Option<String>,
}

fn default_true_vl() -> bool {
    true
}

impl Default for ViewLayerSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            holdout_entities: Vec::new(),
            indirect_only_entities: Vec::new(),
            use_for_rendering: true,
            samples_override: None,
            material_override: None,
        }
    }
}

impl ViewLayerSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("[CHECK] ViewLayerSpec.name is required".into());
        }
        for (label, list) in [
            ("holdoutEntities", &self.holdout_entities),
            ("indirectOnlyEntities", &self.indirect_only_entities),
        ] {
            let mut seen = std::collections::HashSet::new();
            for e in list {
                if e.trim().is_empty() || !seen.insert(e.clone()) {
                    return Err(format!("[CHECK] ViewLayer '{}' {label} contains empty/duplicate '{e}'", self.name));
                }
            }
        }
        if let Some(s) = self.samples_override {
            if s == 0 || s > 8192 {
                return Err(format!("[CHECK] ViewLayer '{}' samples_override {s} outside 1..=8192", self.name));
            }
        }
        Ok(())
    }

    pub fn excludes_entity(&self, entity_id: &str) -> bool {
        self.holdout_entities.iter().any(|e| e == entity_id)
            || self.indirect_only_entities.iter().any(|e| e == entity_id)
    }
}
