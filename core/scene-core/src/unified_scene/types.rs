//! Public unified-scene data model and evaluated-frame records.
use super::prelude::*;

/// Generic rendering/shading style parameters for [`UnifiedScene`] (data-driven via `StylePackSpec`).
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

/// Selectable final render backend for [`UnifiedScene`]:
/// `AetheriaWgpu` (primary real-time GPU renderer) or `JolteonCpu` (optional offline CPU OpenPBR & visual oracle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "backend", rename_all = "snake_case")]
pub enum RenderBackend {
    AetheriaWgpu,
    JolteonCpu { path_traced: bool, spp: u32 },
}

/// High-level semantic character action verbs & sequence specs (re-exported from `motion-core`).
pub use motion::{CharacterActionKind, CharacterActionSequence, CharacterActionStep};

/// Editable per-bone keyframe track entry layered smoothly over the compiled action sequence (`MVC §2.7`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoneKeyframe {
    pub bone: String,
    pub time_s: f32,
    /// Additive Euler XYZ rotation in degrees in Forma Z-up bone space.
    pub rotation_deg: [f32; 3],
    /// Optional additive position offset `[dx, dy, dz]` in meters (Forma Z-up).
    #[serde(default)]
    pub position_offset: Option<[f32; 3]>,
    /// Optional interpolation curve name (`smoothstep` default, `linear`, `ease_in_out`).
    #[serde(default)]
    pub ease: Option<String>,
}

/// Portable cloth attachment specification shared between Rust `motion-core::XpbdSoftBody`
/// and browser `apps/src/lib/physics/tinyNedoAdapter.ts` (`TinyNedoClothAdapter`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothBindingSpec {
    pub entity_id: String,
    pub parent_bone: String,
    pub pinned_vertices: Vec<usize>,
    pub gravity: [f32; 3],
    pub damping: f32,
    pub stiffness: f32,
    /// Real Forma rest mesh positions converted to glTF/Studio Y-up meters for `TinyNedoClothAdapter`.
    #[serde(default)]
    pub rest_positions_yup: Vec<[f32; 3]>,
    /// Real Forma triangulated cloth indices for `TinyNedoClothAdapter`.
    #[serde(default)]
    pub indices: Vec<u32>,
}

/// Live bone-aligned body collision capsule in Y-up meters shared with Studio's `TinyNedoClothAdapter`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyCapsuleSummary {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

/// Stable entity record inside [`UnifiedScene`] referencing its owning subsystem artifacts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneEntity {
    pub id: String,
    pub parent_id: Option<String>,
    /// PARBONE: rigidly follow this bone's rest→pose delta (kernel parity
    /// K-RIG1; Blender object-to-bone parenting with keep transform).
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

/// Deformed/rest render mesh + scalar PBR properties for one evaluated entity.
#[derive(Debug, Clone)]
pub struct EvaluatedPartGeometry {
    pub entity_id: String,
    pub mesh_data: MeshData,
    /// Display sRGB RGBA base color read from Forma `PolyMesh`.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    /// K-MAT17 animated shader-graph scalar params resolved this frame for
    /// this entity (F-Curves/keyframes merged with `mat:` drivers; drivers win).
    pub shader_params: std::collections::BTreeMap<String, f32>,
}

/// One evaluated Grease Pencil stroke for a frame (kernel K-GP-A3):
/// datablock name, layer position in datablock order, the stroke
/// after keyframe interpolation + curve-type sampling, the layer
/// properties (K-GP24) evaluated at the same frame, and the
/// material override (K-GP24).
#[derive(Debug, Clone)]
pub struct EvaluatedGpStroke {
    pub datablock: String,
    pub layer_index: usize,
    pub stroke: crate::grease_pencil::GpStroke,
    pub props: crate::grease_pencil::GpLayerProps,
    /// K-GP24 layer/stroke material name (None when unresolved).
    pub material: Option<String>,
    /// K-GP6 layer blend mode for this stroke's layer.
    pub blend_mode: crate::grease_pencil::GpBlendMode,
    /// K-GP6 resolving mask (datablock + layer name), if any.
    pub mask_datablock: Option<String>,
    pub mask_layer: Option<String>,
    pub mask_invert: bool,
    /// False when the layer is hidden or consumed purely as a mask
    /// source (evaluated strokes are kept for the mask pass).
    pub layer_visible: bool,
    /// K-GP17 onion ghost fade factor (`None` = current frame stroke).
    pub onion_fade: Option<f32>,
    /// K-GP17 ghost direction (before = tinted with `color_before`).
    pub onion_before: bool,
    /// K-GP25 render motion-blur accumulation weight (1 = opaque).
    pub alpha_scale: f32,
}

/// Complete causal frame evaluation result across Motion -> Rig -> Forma Skinning.
#[derive(Debug, Clone)]
pub struct EvaluatedSceneFrame {
    pub time_s: f32,
    pub poses: BTreeMap<String, BoneWorldPose>,
    pub motion_applied_bones: Vec<String>,
    pub parts: BTreeMap<String, EvaluatedPartGeometry>,
    /// K-MOT9/K-MOT10 evaluated camera parameters by target path
    /// (`"camera:{id}/{param}"` from drivers and camera F-Curves).
    pub camera_params: BTreeMap<String, f64>,
    /// K-MOT9 evaluated light parameters by driver target (`"light:..."`).
    pub light_params: BTreeMap<String, f64>,
    /// K-GP-A3 evaluated Grease Pencil strokes for this frame (empty
    /// when no GP datablock is registered or the active view layer is
    /// not rendered).
    pub gp_strokes: Vec<EvaluatedGpStroke>,
    /// K-GP24 resolved GP parameter overrides (modifier and
    /// shader-FX parameters by path) for this frame.
    pub gp_parameters: BTreeMap<String, f64>,
    /// K-SIM2 evaluated soft-body vertex positions by entity id (`MOT-02`).
    pub soft_body_positions: BTreeMap<String, Vec<[f32; 3]>>,
    /// K-SIM10 sampled particle systems by entity/sim id (`MOT-02`).
    pub particles: BTreeMap<String, Vec<motion::Particle3dSample>>,
    /// K-SIM4 evaluated particle hair strands by entity id (`MOT-02`).
    pub hair_strands: BTreeMap<String, Vec<Vec<[f32; 3]>>>,
    /// K-SIM7 live volumetric gas grids by name (`MOT-02`).
    pub volume_grids: BTreeMap<String, render_cpu::cpu::volume::VolumeGridBox>,
    /// Evaluated 3D NLA sound speakers for this timestamp (world pos, velocity, active state).
    pub evaluated_speakers: Vec<crate::sequencer::audio_mix::EvaluatedSceneSpeaker>,
}

/// Unified multi-kernel scene graph linking Construction, Forma, Rig, Motion, Material Core, and Render.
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
    /// Compiled WGSL material graph sources keyed by entity id (`MAT-02`).
    pub compiled_wgsl_materials: BTreeMap<String, String>,
    pub construction_result: Option<ConstructionBuildResult>,
    /// Pure-Rust JoltPhysics world synced behind Motion Core's `PhysicsAdapter` contract.
    pub jolt_world: Option<JoltPhysicsSystem>,
    /// Optional Jolt capsule character controller driving ground contact and obstacle response.
    pub jolt_character: Option<JoltCharacterVirtual>,
    /// Optional Jolt articulated ragdoll bound to rig bones.
    pub jolt_ragdoll: Option<JoltRagdoll>,
    /// Rest orientations of ragdoll capsule bodies (Y-up) for zero-pop delta rotation mapping.
    pub jolt_ragdoll_rest_rots: BTreeMap<String, glam::Quat>,
    /// Authoritative ground plane height (`Some(y)`) configured on `jolt_world`.
    pub jolt_ground_y: Option<f32>,
    /// Initial horizontal XZ origin of `jolt_character` for relative physics-driven root offset.
    pub jolt_origin_xz: [f32; 2],
    /// Portable cloth binding specs exported to Studio / `TinyNedoClothAdapter`.
    pub cloth_bindings: BTreeMap<String, ClothBindingSpec>,
    /// Native pure-Rust XPBD soft-body instances synchronized with `UnifiedScene` entities.
    pub active_cloths: BTreeMap<String, XpbdSoftBody>,
    /// K-SIM20 unified point caches by name (cloth cache named by entity id).
    pub point_caches: motion::PointCacheSet,
    /// K-SIM10 stepped particle systems by entity id.
    pub particle_sims: BTreeMap<String, motion::ParticleSim>,
    /// K-SIM2 soft-body solvers by entity id.
    pub soft_bodies: BTreeMap<String, motion::SoftBody>,
    /// K-SIM8 rigid-body components by entity id.
    pub rigid_bodies: BTreeMap<String, RigidBodyComponent>,
    /// K-SIM7 Mantaflow gas volume grids by name.
    pub volume_sims: BTreeMap<String, motion::VolumeGrid3D>,
    /// K-SIM4 hair systems by entity id (emitted from the entity surface).
    pub hair_systems: BTreeMap<String, motion::HairSystem>,
    /// K-SIM4 hair dynamics params by entity id.
    pub hair_params: BTreeMap<String, motion::HairSimParams>,
    /// K-SIM15 Geometry Nodes graph stacks by entity id (applied in order
    /// during evaluation, after shape-key morph, before skinning).
    pub geo_node_graphs: BTreeMap<String, Vec<geometry::nodes::GeometryNodeGraph>>,
    /// Last evaluated timestamp for deterministic cloth scrub resets.
    pub last_cloth_time_s: f32,
    /// Editable per-bone keyframe tracks layered on top of `SimulationWorld` (`MVC §2.7`).
    pub bone_keyframes: Vec<BoneKeyframe>,
    /// Provenance tags of compiled animation phases (`anticipation`, `follow_through`, `facial_articulation`, etc.).
    pub motion_phase_tags: Vec<String>,
    /// Data-driven visual/outline/toon style profile consumed by the renderer (`RENDER.md`).
    pub visual_style: VisualStyleSpec,
    /// Optional style pack ID resolved via `world_catalog::resolve_style_pack`.
    pub style_id: Option<String>,
    /// Optional render profile override supplied by an applied style pack.
    pub render_profile: Option<RenderProfile>,
    /// Optional NprV3 outline/shading settings supplied by an applied style pack.
    pub npr_v3_settings: Option<NprV3Settings>,
    /// Optional continuous facial style parameters resolved from the active style pack.
    pub face_look: Option<FaceLook>,
    /// Incremental dependency graph tracking per-entity and scene-level revisions & dirty flags.
    pub depsgraph: SceneDepsgraph,
    /// Shared `Arc`-backed datablock cache for canonical rest meshes, baked materials, and evaluated frames.
    pub datablocks: DatablockStore,
    /// Non-destructive procedural modifier stacks per entity (`geometry::modifiers::ModifierStack`).
    pub modifier_stacks: BTreeMap<String, geometry::modifiers::ModifierStack>,
    /// Procedural modifier property F-Curves `(entity_id, modifier_idx, param)` evaluated per frame.
    pub modifier_fcurves: BTreeMap<(String, usize, String), (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    /// Optional sorted `(time_s, rms)` envelope samples driving facial lip-sync shape keys.
    pub lipsync_rms_track: Vec<(f32, f32)>,
    /// Smile bias `[0..1]` mixed during RMS lip-sync evaluation.
    pub lipsync_smile_bias: f32,
    /// Optional sorted `(time_s, phoneme, intensity)` viseme lip-sync track (`A|E|I|O|U|M|F|rest`).
    pub viseme_track: Vec<(f32, String, f32)>,
    /// Procedural 3D particle emitters (`(id, origin_yup, spec, intensity)`) evaluated via `motion-core`.
    pub emitter_specs: Vec<(String, [f32; 3], motion::EmitterSpecV1, f32)>,
    /// Animated material parameter keyframes `(entity_id, param_name, time_s, value)`.
    pub material_keyframes: Vec<(String, String, f32, f32)>,
    /// K-MOT1 reusable action datablocks by action id (shared across entities).
    pub action_registry: BTreeMap<String, motion::ActionClip>,
    /// K-MOT2 per-entity AnimData (active action/NLA/tweak/overrides/drivers).
    pub anim_data: BTreeMap<String, motion::AnimData>,
    /// K-MOT11 material-parameter F-Curves by `(entity_id, param)`; evaluated
    /// through `FcurveSpec` and taking precedence over the legacy linear
    /// `material_keyframes` above (which remain as sugar).
    pub material_fcurves: BTreeMap<(String, String), (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    /// K-MOT10 camera-parameter F-Curves by `"{camera_id}/{param}"` (fov, focus_distance, f_stop...).
    pub camera_fcurves: BTreeMap<String, (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    /// K-MOT6/K-MOT10 timeline markers (word-sync, beats, camera cuts, pose tags).
    pub timeline_markers: Vec<motion::TimelineMarker>,
    /// K-REN22 view layers + active layer name (`None` = all entities render).
    pub view_layers: Vec<ViewLayerSpec>,
    pub active_view_layer: Option<String>,
    /// Full K-WF2 view layers (layer collections, cryptomatte flags);
    /// when non-empty they take precedence over legacy specs in
    /// outliner/lookdev consumers.
    pub view_layers_full: Vec<crate::viewlayer::ViewLayer>,
    /// Optional multi-shot camera & transition timeline (`scene_core::sequencer::ShotSequencer`).
    pub sequencer: Option<crate::sequencer::ShotSequencer>,
    /// Optional post-render lookdev pass chain (`scene_core::compositor::CompositorStack`).
    pub compositor: Option<crate::compositor::CompositorStack>,
    /// Optional branching compositor DAG applied after the pass chain
    /// (K-CMP1.4; final image = unique Viewer output, see
    /// `CompositorDag::apply_to_rgba8`).
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    /// Viewport presentation mode for the DAG in previews (K-CMP1.4);
    /// final video export always composites.
    pub compositor_viewport_mode: crate::compositor::ViewportCompositorMode,
    /// Persistent spatial sculpt session cache per entity `(mesh_revision, SculptSession)`
    /// for amortized multi-dab viewport sculpting without whole-mesh re-indexing.
    pub sculpt_sessions: BTreeMap<String, (u64, geometry::core::deform::SculptSession)>,
    /// K-MAT6 per-entity texture-paint sessions (canvas + mesh revision +
    /// dirty flag for incremental GPU texture upload).
    pub paint_sessions: BTreeMap<String, PaintSession>,
    /// Hierarchical collection tree (K-WF1; empty root by default —
    /// entities not placed in collections are unaffected).
    pub collections: crate::collection::CollectionTree,
    /// Receiver/blocker light linking (K-WF2; empty = all lights
    /// affect all entities).
    pub light_linking: crate::viewlayer::LightLinkingSet,
    /// K-GP-A3 Grease Pencil datablocks by name (first-class 2D-in-3D
    /// objects evaluated into `EvaluatedSceneFrame::gp_strokes`).
    pub grease_pencil_datablocks: BTreeMap<String, crate::grease_pencil::GreasePencilDatablock>,
    /// B4 Rig2D entities placed in the 3D scene (evaluated at export).
    pub rig2d_placements: Vec<crate::bridges::rig2d_bridge::Rig2dPlacement>,
    /// K-GP24 GP parameter overrides by path (e.g. `modifier:...`,
    /// `fx:...`), each an F-Curve set resolved per frame.
    pub gp_parameter_overrides: BTreeMap<String, (Vec<motion::ScalarKeyframe>, motion::FcurveSpec)>,
    /// K-GP17: include onion ghost strokes in evaluated frames
    /// (viewport preview only; final render/export keeps it off).
    pub gp_onion_preview: bool,
    /// Optional VSE audio/video timeline mixed down into exported renders.
    pub vse_audio_stack: Option<crate::sequencer::StripStack>,
    /// Decoded mono PCM sources keyed by strip/speaker `id` (`48 kHz` canonical).
    pub vse_audio_sources: BTreeMap<String, Vec<f32>>,
    /// Scene-level 3D NLA sound speakers evaluated per-frame (spatial + Doppler).
    pub audio_speakers: Vec<crate::sequencer::audio_mix::SceneSpeaker>,
}

/// K-SIM8 rigid-body component kind (Blender Active/Passive/Animated).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigidBodyKind {
    Active,
    Passive,
    Kinematic,
}

/// K-SIM8 collision shape selector for `attach_rigid_body_entity`.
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

/// K-SIM8 rigid-body component bound to a scene entity.
#[derive(Debug, Clone)]
pub struct RigidBodyComponent {
    pub entity_id: String,
    pub body_id: motion::JoltBodyId,
    pub kind: RigidBodyKind,
    pub init_position: glam::Vec3,
    pub init_rotation: glam::Quat,
}

/// K-MAT6 live texture-paint session for one entity.
#[derive(Debug, Clone)]
pub struct PaintSession {
    pub canvas: material::PaintCanvas,
    pub mesh_revision: u64,
    pub dirty: bool,
}

/// One render view layer (Blender `ViewLayer` subset, K-REN22).
/// Entities listed in `holdout_entities` or `indirect_only_entities` are
/// excluded from the active layer's primary-visibility parts in
/// `evaluate_at` (v1 semantics: indirect contributions are not yet
/// differentiated in the GPU path — see `LAPORAN-STATUS-PARITAS-RENDERING.md`).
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
    /// Per-layer sample-count override for the JolteonCpu backend.
    #[serde(default)]
    pub samples_override: Option<u32>,
    /// Per-layer material override label (carried for lookdev consumers).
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
