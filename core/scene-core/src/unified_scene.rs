//! Unified Scene Representation & Cross-Kernel Orchestration (`UnifiedScene`).
//!
//! Data contract connecting all specialized kernels without creating any duplicate kernel:
//!   Construction IR (`universal_construction`)
//!     -> Forma (`geometry::lang::session::FormaSession` / `geometry::core::PolyMesh`)
//!     -> Rig (`rigging::RigSystem` / `rig_lang`)
//!     -> Motion (`motion::SimulationWorld` / `motion_lang`)
//!     -> Material Core (`material::lang::MaterialSystem` / `material::BakedMaterialMaps`)
//!     -> Render (`render_gpu::renderer::RigRenderer` / `rig_core_bridge`).

use crate::forma_texture_painter::bake_part_with_material_system_ext;
use crate::universal_construction::{
    plan_and_build_session, ConstructionBuildResult, ConstructionIr,
};
use render_gpu::camera::Camera3D;
use crate::bridges::jolteon_bridge::{render_parts_direct_offline_cpu, DirectJolteonPart};
use render_gpu::mesh::MeshData;
use crate::bridges::forma_bridge::{poly_mesh_to_mesh_data, z_up_to_y_up};
use crate::bridges::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, hullyeah_unwrap_and_pack_forma_mesh, ConditioningOp,
    ConditioningProvenance,
};
use render_gpu::renderer::{
    DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace,
};
use render_gpu::schema::NprV3Settings;
use crate::style_pack::{resolve_style_pack, StylePackSpec};
use crate::style_pack::FaceLook;
use crate::bridges::rig_core_bridge::{
    build_skinned_mesh_data_with_poses, export_arbitrary_rig_glb_with_materials_and_animation,
    export_evaluated_parts_glb_bytes, EvaluatedGlbPart, RigGlbAnimationClip,
};
use crate::datablocks::{
    BakedMaterialDatablock, DatablockStore, EvaluatedFrameKey, MaterialDatablockKey,
};
use crate::depsgraph::{DeterministicHasher, SceneDepsgraph};
use geometry::core::verify::mesh_deterministic_hash;
use geometry::core::PolyMesh;
use geometry::lang::session::FormaSession;
use glam::{Mat4, Vec3};
use material::{BakedMaterialMaps, PresetRegistry, ToonOverride};
use material::lang::{eval_material_doc, MaterialSystem};
use motion::{
    BodyCreationSettings, GroundState, JoltCharacterVirtual, JoltPhysicsSystem, JoltRagdoll,
    PhysicsAdapter, SimulationWorld, XpbdSoftBody, XpbdSoftBodyConfig, XpbdSphereCollider,
};
use motion::lang::eval_motion_json;
use rigging::{
    bind_forma_mesh_auto, bind_forma_mesh_geodesic_voxel, bind_forma_mesh_rigid,
    evaluate_forma_skin_quality, BoneWorldPose, RigHygieneReport, RigSystem, SkinPoseConfig,
    SkinQualityReport,
};
use rigging::lang::{eval_rig_script_with_meshes, RigObservation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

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
}

/// Complete causal frame evaluation result across Motion -> Rig -> Forma Skinning.
#[derive(Debug, Clone)]
pub struct EvaluatedSceneFrame {
    pub time_s: f32,
    pub poses: BTreeMap<String, BoneWorldPose>,
    pub motion_applied_bones: Vec<String>,
    pub parts: BTreeMap<String, EvaluatedPartGeometry>,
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
    /// Optional multi-shot camera & transition timeline (`scene_core::sequencer::ShotSequencer`).
    pub sequencer: Option<crate::sequencer::ShotSequencer>,
    /// Optional post-render lookdev pass chain (`scene_core::compositor::CompositorStack`).
    pub compositor: Option<crate::compositor::CompositorStack>,
}

fn poly_has_uvs(poly: &PolyMesh) -> bool {
    !poly.faces.is_empty()
        && poly
            .faces
            .iter()
            .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len())
}

fn build_initial_depsgraph(
    entities: &BTreeMap<String, SceneEntity>,
    session: &FormaSession,
) -> SceneDepsgraph {
    let mut dg = SceneDepsgraph::new();
    for (id, ent) in entities {
        if let Ok(poly) = session.get_poly_part(&ent.forma_part) {
            let hash = mesh_deterministic_hash(&poly);
            dg.register_entity(id, hash, poly_has_uvs(&poly));
        }
    }
    dg
}

fn poly_bbox(mesh: &PolyMesh) -> ([f64; 3], [f64; 3]) {
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        mn[0] = mn[0].min(v.x);
        mn[1] = mn[1].min(v.y);
        mn[2] = mn[2].min(v.z);
        mx[0] = mx[0].max(v.x);
        mx[1] = mx[1].max(v.y);
        mx[2] = mx[2].max(v.z);
    }
    if !mn[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (mn, mx)
    }
}

impl UnifiedScene {
    /// Builds a [`UnifiedScene`] directly from a semantic [`ConstructionIr`] using `ConstructionPlanner` + `FormaSession`.
    pub fn from_construction_ir(ir: &ConstructionIr) -> Result<Self, String> {
        let (build_res, session) = plan_and_build_session(ir)?;
        let mut comp_lookup: BTreeMap<&str, _> = BTreeMap::new();
        for c in &ir.components {
            comp_lookup.insert(c.id.as_str(), c);
        }

        let mut entities = BTreeMap::new();
        for id in &build_res.build_order {
            let poly = session.get_poly_part(id)?;
            let comp = comp_lookup.get(id.as_str());
            let prov = build_res.conditioning_provenance.get(id).cloned();
            let rev = prov.as_ref().map(|p| p.output_revision).unwrap_or(1);
            let entity = SceneEntity {
                id: id.clone(),
                parent_id: comp.and_then(|c| c.parent.clone()),
                role: comp.map(|c| c.role.clone()).unwrap_or_default(),
                rig_group: comp.and_then(|c| c.rig_group.clone()),
                material_id: comp.and_then(|c| c.material.clone()),
                forma_part: id.clone(),
                mesh_revision: rev,
                conditioning_provenance: prov,
                bounds: poly_bbox(&poly),
            };
            entities.insert(id.clone(), entity);
        }

        let depsgraph = build_initial_depsgraph(&entities, &session);

        let mut modifier_stacks = BTreeMap::new();
        for c in &ir.components {
            let mut entries = Vec::new();
            for m in &c.modifiers {
                if let crate::construction::ir::ModifierOp::Stack { modifiers } = m {
                    entries.extend(modifiers.iter().cloned());
                }
            }
            if !entries.is_empty() {
                modifier_stacks.insert(
                    c.id.clone(),
                    geometry::modifiers::ModifierStack { modifiers: entries },
                );
            }
        }

        let mut scene = Self {
            object_id: ir.object_id.clone(),
            entities,
            build_order: build_res.build_order.clone(),
            session,
            rig: None,
            motion: None,
            motion_duration_s: 0.0,
            material_system: None,
            baked_materials: BTreeMap::new(),
            construction_result: Some(build_res),
            jolt_world: None,
            jolt_character: None,
            jolt_ragdoll: None,
            jolt_ragdoll_rest_rots: BTreeMap::new(),
            jolt_ground_y: None,
            jolt_origin_xz: [0.0, 0.0],
            cloth_bindings: BTreeMap::new(),
            active_cloths: BTreeMap::new(),
            last_cloth_time_s: -1.0,
            bone_keyframes: Vec::new(),
            motion_phase_tags: Vec::new(),
            visual_style: VisualStyleSpec::default(),
            style_id: None,
            render_profile: None,
            npr_v3_settings: None,
            face_look: None,
            depsgraph,
            datablocks: DatablockStore::new(),
            modifier_stacks,
            lipsync_rms_track: Vec::new(),
            lipsync_smile_bias: 0.0,
            viseme_track: Vec::new(),
            emitter_specs: Vec::new(),
            material_keyframes: Vec::new(),
            sequencer: None,
            compositor: None,
        };
        let mod_ids: Vec<String> = scene.modifier_stacks.keys().cloned().collect();
        for id in mod_ids {
            if let Ok(poly) = scene.effective_poly_part(&id) {
                let new_hash = mesh_deterministic_hash(&poly);
                let new_bounds = poly_bbox(&poly);
                let has_uvs = poly_has_uvs(&poly);
                if let Some(ent) = scene.entities.get_mut(&id) {
                    ent.bounds = new_bounds;
                }
                scene.depsgraph.mark_part_geometry_dirty(&id, new_hash);
                if has_uvs {
                    scene.depsgraph.mark_part_uv_clean(&id, new_hash, false);
                }
            }
        }
        Ok(scene)
    }

    /// Builds a [`UnifiedScene`] directly from a Forma-Pipe script (used by the thin
    /// `compositional_kernel` adapter so all 3D evaluation passes through one authoritative runtime).
    pub fn from_forma_script(
        object_id: &str,
        forma_script: Option<&str>,
    ) -> Result<Self, String> {
        let mut session = FormaSession::new();
        if let Some(script) = forma_script.map(str::trim).filter(|s| !s.is_empty()) {
            let _obs = session.eval_script(geometry::lang::Dialect::Pipe, script, false)?;
        }
        let build_order = session.part_names();
        let mut entities = BTreeMap::new();
        for id in &build_order {
            let poly = session.get_poly_part(id)?;
            entities.insert(
                id.clone(),
                SceneEntity {
                    id: id.clone(),
                    parent_id: None,
                    role: "part".to_string(),
                    rig_group: None,
                    material_id: None,
                    forma_part: id.clone(),
                    mesh_revision: 1,
                    conditioning_provenance: None,
                    bounds: poly_bbox(&poly),
                },
            );
        }
        let depsgraph = build_initial_depsgraph(&entities, &session);
        Ok(Self {
            object_id: object_id.to_string(),
            entities,
            build_order,
            session,
            rig: None,
            motion: None,
            motion_duration_s: 0.0,
            material_system: None,
            baked_materials: BTreeMap::new(),
            construction_result: None,
            jolt_world: None,
            jolt_character: None,
            jolt_ragdoll: None,
            jolt_ragdoll_rest_rots: BTreeMap::new(),
            jolt_ground_y: None,
            jolt_origin_xz: [0.0, 0.0],
            cloth_bindings: BTreeMap::new(),
            active_cloths: BTreeMap::new(),
            last_cloth_time_s: -1.0,
            bone_keyframes: Vec::new(),
            motion_phase_tags: Vec::new(),
            visual_style: VisualStyleSpec::default(),
            style_id: None,
            render_profile: None,
            npr_v3_settings: None,
            face_look: None,
            depsgraph,
            datablocks: DatablockStore::new(),
            modifier_stacks: BTreeMap::new(),
            lipsync_rms_track: Vec::new(),
            lipsync_smile_bias: 0.0,
            viseme_track: Vec::new(),
            emitter_specs: Vec::new(),
            material_keyframes: Vec::new(),
            sequencer: None,
            compositor: None,
        })
    }

    /// Single authoritative Universal 3D construction & wiring pipeline for ANY object domain
    /// (organic character, layered garment, sculpted prop, creature, vehicle, or hard-surface assembly):
    /// `ConstructionIr -> Forma/Sculta/Loverocks -> Hullyeah -> Rig/BoneDry -> Material/TextureCraft -> Jolt/XPBD`.
    pub fn from_universal_scene(
        ir: &ConstructionIr,
        rig_script: Option<&str>,
        material_doc: Option<&str>,
        style_pack: Option<&StylePackSpec>,
        cloth_parts: &[(String, String)],
        auto_bake_materials: bool,
    ) -> Result<Self, String> {
        let mut scene = Self::from_construction_ir(ir)?;
        if let Some(rs) = rig_script.map(str::trim).filter(|s| !s.is_empty()) {
            scene.set_rig_script(rs)?;
        }
        if let Some(md) = material_doc.map(str::trim).filter(|s| !s.is_empty()) {
            scene.set_material_doc(md)?;
        }
        if let Some(pack) = style_pack {
            scene.apply_resolved_style_pack(pack)?;
        }
        scene.enable_jolt_ground_physics(0.0);
        for (cid, pbone) in cloth_parts {
            if scene.entities.contains_key(cid) {
                let _ = scene.attach_cloth_entity(cid, pbone, 0.20)?;
            }
        }
        if auto_bake_materials && scene.material_system.is_some() {
            let _ = scene.bake_materials()?;
        }
        Ok(scene)
    }

    /// Resolves and applies an embedded style pack ID or workspace `*.style.json` path onto this scene.
    /// Automatically refreshes baked Material Core textures when `face_style` changes.
    pub fn apply_style_pack(
        &mut self,
        style_ref: &str,
        project_root: Option<&std::path::Path>,
    ) -> Result<StylePackSpec, String> {
        let pack = resolve_style_pack(style_ref, project_root)?;
        self.apply_resolved_style_pack(&pack)?;
        if self.material_system.is_some() && pack.face_style.is_some() {
            let _ = self.bake_materials()?;
        }
        Ok(pack)
    }

    fn apply_resolved_style_pack(&mut self, pack: &StylePackSpec) -> Result<(), String> {
        self.style_id = Some(pack.id.clone());
        if let Some(ref prof) = pack.render_profile {
            let rp = match prof.trim().to_ascii_lowercase().as_str() {
                "npr_v3" | "nprv3" | "v3" => RenderProfile::NprV3,
                "legacy" => RenderProfile::Legacy,
                _ => RenderProfile::NprV2,
            };
            self.render_profile = Some(rp);
        }
        if pack.npr_v3_settings.is_some() {
            self.npr_v3_settings = pack.npr_v3_settings.clone();
        }
        if let Some(ref npr) = pack.npr_v3_settings {
            if let Some(ink) = npr.parsed_outline_ink_rgb() {
                self.visual_style.outline_color = [ink[0], ink[1], ink[2], 1.0];
            }
            if let Some(rim) = npr.rim_strength {
                self.visual_style.rim_strength = rim;
            }
        }
        let prev_style_hash = self.compute_style_bake_hash();
        if let Some(ref fs) = pack.face_style {
            self.face_look = Some(fs.to_face_look());
        }
        // Optional material-style lookup in `character_style.json` (explicit reference must exist)
        if let Some(ref ms) = pack.material_style {
            let entry = crate::character_style::resolve_style_entry(Some(ms))?;
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if let Ok(entry) = crate::character_style::resolve_style_entry(Some(&pack.id))
        {
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if pack.stage_preset.as_deref() == Some("studio_putih") {
            self.visual_style.background_color = [0.98, 0.97, 0.95, 1.0];
        }
        let face_changed = self.compute_style_bake_hash() != prev_style_hash;
        self.depsgraph.mark_style_dirty(face_changed);
        if face_changed {
            self.datablocks.clear_materials();
        }
        Ok(())
    }

    /// Builds the isolated 17-part articulated humanoid test/benchmark/demo fixture (`AT-01..AT-12`)
    /// via [`crate::demo_fixtures::build_canonical_humanoid_fixture`].
    ///
    /// NOTE: Test/benchmark/opt-in demo helper only — NEVER called as a production fallback.
    pub fn build_canonical_humanoid(object_id: &str) -> Result<Self, String> {
        crate::demo_fixtures::build_canonical_humanoid_fixture(object_id)
    }

    /// Same isolated Universal 17-part [`ConstructionIr`] test/benchmark/demo fixture with an
    /// optional data-driven [`StylePackSpec`].
    pub fn build_canonical_humanoid_with_style(
        object_id: &str,
        style_ref: Option<&str>,
        project_root: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        crate::demo_fixtures::build_canonical_humanoid_fixture_with_style(
            object_id,
            style_ref,
            project_root,
        )
    }

    /// Builds a full [`UnifiedScene`] from ANY domain-agnostic [`ConstructionIr`] (humanoid or arbitrary
    /// creature/prop), automatically generating a proportional `RigSystem`, binding every entity mesh,
    /// synthesizing a Material Core document when `material_doc_json` is omitted, enabling Jolt ground
    /// physics at the scene floor, and attaching XPBD cloth to any cloth/cloak/cape/skirt parts.
    pub fn from_construction_ir_with_auto_rig_and_materials(
        ir: &ConstructionIr,
        material_doc_json: Option<&str>,
    ) -> Result<Self, String> {
        let mut scene = Self::from_construction_ir(ir)?;
        let meshes = scene.collect_poly_meshes()?;

        // Compute overall scene bounds
        let mut min_z = f64::INFINITY;
        let mut max_z = f64::NEG_INFINITY;
        for ent in scene.entities.values() {
            min_z = min_z.min(ent.bounds.0[2]);
            max_z = max_z.max(ent.bounds.1[2]);
        }
        if !min_z.is_finite() {
            min_z = 0.0;
            max_z = 1.75;
        }
        let h = (max_z - min_z).max(0.4) as f32;
        let z0 = min_z as f32;

        // Detect whether components target standard humanoid rig groups
        const HUMANOID_BONES: &[&str] = &[
            "root", "pelvis", "spine", "chest", "neck", "head",
            "shoulder_l", "arm_l", "shoulder_r", "arm_r",
            "thigh_l", "shin_l", "foot_l", "thigh_r", "shin_r", "foot_r",
        ];
        let uses_humanoid_groups = scene.entities.values().any(|e| {
            e.rig_group
                .as_deref()
                .is_some_and(|g| HUMANOID_BONES.contains(&g))
        });

        let mut rig = RigSystem::new();
        if uses_humanoid_groups {
            let s = h / 1.76;
            let z = |v: f32| z0 + v * s;
            let add_b = |rig: &mut RigSystem, id: &str, parent: Option<&str>, hd: Vec3, tl: Vec3| {
                let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                    id,
                    parent.map(ToString::to_string),
                    hd,
                    tl,
                ));
            };
            add_b(&mut rig, "root", None, Vec3::new(0.0, 0.0, z(0.0)), Vec3::new(0.0, 0.0, z(0.86)));
            add_b(&mut rig, "pelvis", Some("root"), Vec3::new(0.0, 0.0, z(0.86)), Vec3::new(0.0, 0.0, z(0.98)));
            add_b(&mut rig, "spine", Some("pelvis"), Vec3::new(0.0, 0.0, z(0.98)), Vec3::new(0.0, 0.0, z(1.18)));
            add_b(&mut rig, "chest", Some("spine"), Vec3::new(0.0, 0.0, z(1.18)), Vec3::new(0.0, 0.0, z(1.41)));
            add_b(&mut rig, "neck", Some("chest"), Vec3::new(0.0, 0.0, z(1.41)), Vec3::new(0.0, 0.0, z(1.52)));
            add_b(&mut rig, "head", Some("neck"), Vec3::new(0.0, 0.0, z(1.52)), Vec3::new(0.0, 0.0, z(1.76)));
            add_b(&mut rig, "eye_l", Some("head"), Vec3::new(-0.036 * s, 0.098 * s, z(1.64)), Vec3::new(-0.036 * s, 0.138 * s, z(1.64)));
            add_b(&mut rig, "eye_r", Some("head"), Vec3::new(0.036 * s, 0.098 * s, z(1.64)), Vec3::new(0.036 * s, 0.138 * s, z(1.64)));
            add_b(&mut rig, "jaw", Some("head"), Vec3::new(0.0, 0.05 * s, z(1.56)), Vec3::new(0.0, 0.11 * s, z(1.55)));
            add_b(&mut rig, "shoulder_l", Some("chest"), Vec3::new(0.0, 0.0, z(1.38)), Vec3::new(-0.22 * s, 0.0, z(1.38)));
            add_b(&mut rig, "arm_l", Some("shoulder_l"), Vec3::new(-0.26 * s, 0.0, z(1.38)), Vec3::new(-0.26 * s, 0.0, z(0.84)));
            add_b(&mut rig, "shoulder_r", Some("chest"), Vec3::new(0.0, 0.0, z(1.38)), Vec3::new(0.22 * s, 0.0, z(1.38)));
            add_b(&mut rig, "arm_r", Some("shoulder_r"), Vec3::new(0.26 * s, 0.0, z(1.38)), Vec3::new(0.26 * s, 0.0, z(0.84)));
            add_b(&mut rig, "thigh_l", Some("pelvis"), Vec3::new(-0.11 * s, 0.0, z(0.86)), Vec3::new(-0.11 * s, 0.0, z(0.45)));
            add_b(&mut rig, "shin_l", Some("thigh_l"), Vec3::new(-0.11 * s, 0.0, z(0.45)), Vec3::new(-0.11 * s, 0.0, z(0.08)));
            add_b(&mut rig, "foot_l", Some("shin_l"), Vec3::new(-0.11 * s, 0.0, z(0.08)), Vec3::new(-0.11 * s, 0.12 * s, z(0.02)));
            add_b(&mut rig, "thigh_r", Some("pelvis"), Vec3::new(0.11 * s, 0.0, z(0.86)), Vec3::new(0.11 * s, 0.0, z(0.45)));
            add_b(&mut rig, "shin_r", Some("thigh_r"), Vec3::new(0.11 * s, 0.0, z(0.45)), Vec3::new(0.11 * s, 0.0, z(0.08)));
            add_b(&mut rig, "foot_r", Some("shin_r"), Vec3::new(0.11 * s, 0.0, z(0.08)), Vec3::new(0.11 * s, 0.12 * s, z(0.02)));

            for id in &scene.build_order {
                let Some(poly) = meshes.get(id) else { continue };
                let rg = scene
                    .entities
                    .get(id)
                    .and_then(|e| e.rig_group.as_deref())
                    .unwrap_or("chest");
                let bind_organic = |bones: &[String]| -> Result<rigging::SkinBinding, String> {
                    bind_forma_mesh_geodesic_voxel(id, poly, &rig.skeleton, Some(bones), 24, 2.0)
                        .or_else(|_| bind_forma_mesh_auto(id, poly, &rig.skeleton, Some(bones), 2.0))
                };
                let binding = match rg {
                    "chest" | "torso" => bind_organic(&["pelvis".into(), "spine".into(), "chest".into()])?,
                    "pelvis" => bind_organic(&["pelvis".into(), "thigh_l".into(), "thigh_r".into()])?,
                    "thigh_l" | "shin_l" => bind_organic(&["thigh_l".into(), "shin_l".into()])?,
                    "thigh_r" | "shin_r" => bind_organic(&["thigh_r".into(), "shin_r".into()])?,
                    "arm_l" | "shoulder_l" => bind_organic(&["shoulder_l".into(), "arm_l".into()])?,
                    "arm_r" | "shoulder_r" => bind_organic(&["shoulder_r".into(), "arm_r".into()])?,
                    other if rig.skeleton.bones.contains_key(other) => {
                        bind_forma_mesh_rigid(id, poly, &rig.skeleton, other)?
                    }
                    _ => bind_forma_mesh_rigid(id, poly, &rig.skeleton, "chest")?,
                };
                rig.bindings.insert(id.clone(), binding);
            }
        } else {
            // Domain-agnostic arbitrary skeletal hierarchy synthesized from entity bounds & parent links.
            let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                "root",
                None,
                Vec3::new(0.0, 0.0, z0),
                Vec3::new(0.0, 0.0, z0 + (h * 0.25).max(0.1)),
            ));
            for id in &scene.build_order {
                let Some(ent) = scene.entities.get(id) else { continue };
                let parent_bone = ent
                    .parent_id
                    .as_deref()
                    .filter(|pid| rig.skeleton.bones.contains_key(*pid))
                    .unwrap_or("root");
                let mn = ent.bounds.0;
                let mx = ent.bounds.1;
                let cx = ((mn[0] + mx[0]) * 0.5) as f32;
                let cy = ((mn[1] + mx[1]) * 0.5) as f32;
                let head = Vec3::new(cx, cy, mn[2] as f32);
                let mut tail = Vec3::new(cx, cy, mx[2] as f32);
                if (tail - head).length() < 0.04 {
                    tail = head + Vec3::new(0.0, 0.0, 0.12);
                }
                let _ = rig.skeleton.add_bone(rigging::RigBone::new(
                    id.clone(),
                    Some(parent_bone.to_string()),
                    head,
                    tail,
                ));
                if let Some(poly) = meshes.get(id) {
                    let b = bind_forma_mesh_rigid(id, poly, &rig.skeleton, id)?;
                    rig.bindings.insert(id.clone(), b);
                }
            }
        }
        scene.rig = Some(rig);
        scene.depsgraph.mark_rig_dirty();
        scene.depsgraph.mark_all_rig_clean();
        scene.datablocks.invalidate_frames();

        // Synthesize or apply Material Core PBR document
        if let Some(doc_str) = material_doc_json {
            scene.set_material_doc(doc_str)?;
        } else {
            let mut mat_entries = serde_json::Map::new();
            for (mname, spec) in &ir.materials {
                let preset = if spec.metallic > 0.55 {
                    "anisotropic_alloy"
                } else if mname.contains("skin") || mname.contains("face") {
                    "matte_subsurface"
                } else if mname.contains("hair") {
                    "anisotropic_fiber"
                } else if mname.contains("cloak") || mname.contains("cape") || mname.contains("cloth") {
                    "draped_weave"
                } else if mname.contains("shoe") || mname.contains("leather") || mname.contains("boot") {
                    "pebbled_hide"
                } else if mname.contains("wood") || mname.contains("timber") || mname.contains("bark") || mname.contains("oak") {
                    "ringed_grain"
                } else if mname.contains("eye")
                    || mname.contains("gem")
                    || mname.contains("crystal")
                    || mname.contains("stone")
                    || mname.contains("rock")
                    || mname.contains("obsidian")
                    || mname.contains("marble")
                    || mname.contains("granite")
                    || mname.contains("slate")
                    || mname.contains("concrete")
                {
                    "veined_mineral"
                } else {
                    "woven_plain"
                };
                mat_entries.insert(
                    format!("m_{mname}"),
                    serde_json::json!({
                        "preset": preset,
                        "params": {
                            "base_color": [spec.color[0] as f32, spec.color[1] as f32, spec.color[2] as f32]
                        }
                    }),
                );
            }
            if mat_entries.is_empty() {
                mat_entries.insert(
                    "m_default".into(),
                    serde_json::json!({
                        "preset": "woven_plain",
                        "params": { "base_color": [0.72, 0.74, 0.78] }
                    }),
                );
            }
            let mut bindings = Vec::new();
            for id in &scene.build_order {
                let mkey = scene
                    .entities
                    .get(id)
                    .and_then(|e| e.material_id.as_deref())
                    .map(|m| format!("m_{m}"))
                    .filter(|k| mat_entries.contains_key(k))
                    .unwrap_or_else(|| mat_entries.keys().next().cloned().unwrap_or_else(|| "m_default".into()));
                bindings.push(serde_json::json!({
                    "select": { "part": id },
                    "material": mkey
                }));
            }
            let auto_mat_doc = serde_json::json!({
                "version": 1,
                "materials": mat_entries,
                "bindings": bindings
            });
            scene.set_material_doc(&auto_mat_doc.to_string())?;
        }

        scene.enable_jolt_ground_physics(z0);

        // Auto-attach cloth entities for any cloth/cloak/cape/skirt roles
        let cloth_candidates: Vec<(String, String)> = scene
            .entities
            .values()
            .filter(|e| {
                let r = e.role.to_ascii_lowercase();
                let id_l = e.id.to_ascii_lowercase();
                r.contains("cloth")
                    || r.contains("cloak")
                    || r.contains("cape")
                    || r.contains("skirt")
                    || id_l.contains("cloak")
                    || id_l.contains("cape")
            })
            .map(|e| {
                let pbone = e
                    .rig_group
                    .clone()
                    .filter(|g| {
                        scene
                            .rig
                            .as_ref()
                            .is_some_and(|r| r.skeleton.bones.contains_key(g))
                    })
                    .unwrap_or_else(|| "chest".to_string());
                (e.id.clone(), pbone)
            })
            .collect();
        for (cid, pbone) in cloth_candidates {
            let _ = scene.attach_cloth_entity(&cid, &pbone, 0.20)?;
        }
        if scene.material_system.is_some() {
            let _ = scene.bake_materials()?;
        }

        Ok(scene)
    }

    /// Deterministic action-verb parser delegated directly to `motion-core`.
    pub fn parse_action_sequence_from_prompt(prompt: &str, actor: &str) -> CharacterActionSequence {
        motion::parse_action_sequence_from_prompt(prompt, actor)
    }

    /// Compiles a semantic [`CharacterActionSequence`] inside `motion-core` and binds the
    /// resulting `aetheria.universal-motion/v1` timeline to this scene's `SimulationWorld`.
    pub fn apply_character_action_sequence(
        &mut self,
        seq: &CharacterActionSequence,
    ) -> Result<usize, String> {
        let compiled = motion::compile_character_action_sequence(seq)?;
        self.motion_phase_tags = compiled.phase_tags;
        self.set_motion_doc(&compiled.motion_doc_json, compiled.duration_s)
    }

    /// Runs Hullyeah mesh conditioning on a single entity while preserving Forma ownership,
    /// UVs, normals, material slots, face tags, rig bindings, and recording provenance on [`SceneEntity`].
    pub fn condition_part_with_hullyeah(
        &mut self,
        entity_id: &str,
        op: ConditioningOp,
    ) -> Result<ConditioningProvenance, String> {
        let (forma_part, src_rev) = {
            let ent = self
                .entities
                .get(entity_id)
                .ok_or_else(|| format!("[CHECK] condition_part_with_hullyeah: unknown entity '{entity_id}'"))?;
            (ent.forma_part.clone(), ent.mesh_revision)
        };
        let poly = self.session.get_poly_part(&forma_part)?;
        let (conditioned, prov) =
            hullyeah_condition_forma_mesh(&poly, entity_id, src_rev, op, (src_rev as u32) + 100);
        let new_bounds = poly_bbox(&conditioned);
        // Re-bind skinning weights on this part if vertex topology changed and a rig binding exists.
        if let Some(ref mut rig) = self.rig {
            if let Some(existing) = rig.bindings.get(&forma_part).cloned() {
                if existing.vertex_weights.len() != conditioned.verts.len() {
                    let rebound = if existing.bone_names.len() == 1 {
                        bind_forma_mesh_rigid(
                            &forma_part,
                            &conditioned,
                            &rig.skeleton,
                            &existing.bone_names[0],
                        )?
                    } else {
                        bind_forma_mesh_auto(
                            &forma_part,
                            &conditioned,
                            &rig.skeleton,
                            Some(&existing.bone_names),
                            2.5,
                        )?
                    };
                    rig.bindings.insert(forma_part.clone(), rebound);
                }
            }
        }
        let new_hash = mesh_deterministic_hash(&conditioned);
        let conditioned_has_uvs = poly_has_uvs(&conditioned);
        self.session.set_poly_part(&forma_part, conditioned)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = prov.output_revision;
            ent.conditioning_provenance = Some(prov.clone());
            ent.bounds = new_bounds;
        }
        self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if conditioned_has_uvs {
            self.depsgraph
                .mark_part_uv_clean(entity_id, new_hash, false);
        }
        if self.rig.is_some() {
            self.depsgraph.mark_part_rig_clean(entity_id);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        if let Some(spec) = self.cloth_bindings.get(entity_id).cloned() {
            let _ = self.attach_cloth_entity(entity_id, &spec.parent_bone, 0.20)?;
        }
        Ok(prov)
    }

    /// Updates the Forma geometry of a single entity and invalidates ONLY that entity's
    /// downstream UV/Rig/Material/Pose dependency nodes and datablocks (leaving sibling parts clean).
    pub fn update_part_geometry(
        &mut self,
        entity_id: &str,
        new_poly: PolyMesh,
    ) -> Result<bool, String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] update_part_geometry: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        let new_hash = mesh_deterministic_hash(&new_poly);
        let new_bounds = poly_bbox(&new_poly);
        let has_uvs = poly_has_uvs(&new_poly);
        self.session.set_poly_part(&forma_part, new_poly)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = ent.mesh_revision.saturating_add(1);
            ent.bounds = new_bounds;
        }
        let changed = self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if has_uvs {
            self.depsgraph
                .mark_part_uv_clean(entity_id, new_hash, false);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        Ok(changed)
    }

    /// Evaluates an entity's rest `PolyMesh` with any active non-destructive [`geometry::modifiers::ModifierStack`].
    pub fn effective_poly_part(&self, entity_id: &str) -> Result<Arc<PolyMesh>, String> {
        let (forma_part, rev) = self
            .entities
            .get(entity_id)
            .map(|e| (e.forma_part.as_str(), e.mesh_revision as u32))
            .unwrap_or((entity_id, 1));
        let base = self.session.get_poly_part(forma_part)?;
        if let Some(stack) = self.modifier_stacks.get(entity_id) {
            if stack.modifiers.iter().any(|m| m.enabled) {
                let evaluated = stack.evaluate(&base, rev.saturating_mul(100).max(1))?;
                return Ok(Arc::new(evaluated));
            }
        }
        Ok(base)
    }

    /// Attaches or replaces a non-destructive procedural [`geometry::modifiers::ModifierStack`] on an entity,
    /// keeping the base Forma mesh intact while updating bounds, rig bindings (if vertex count changed),
    /// and incremental depsgraph/datablocks.
    pub fn set_entity_modifier_stack(
        &mut self,
        entity_id: &str,
        stack: geometry::modifiers::ModifierStack,
    ) -> Result<(), String> {
        if !self.entities.contains_key(entity_id) {
            return Err(format!(
                "[CHECK] set_entity_modifier_stack: unknown entity '{entity_id}'"
            ));
        }
        if stack.modifiers.is_empty() {
            self.modifier_stacks.remove(entity_id);
        } else {
            self.modifier_stacks.insert(entity_id.to_string(), stack);
        }
        let evaluated = self.effective_poly_part(entity_id)?;
        let new_hash = mesh_deterministic_hash(&evaluated);
        let new_bounds = poly_bbox(&evaluated);
        let has_uvs = poly_has_uvs(&evaluated);
        let forma_part = self.entities[entity_id].forma_part.clone();

        if let Some(ref mut rig) = self.rig {
            if let Some(existing) = rig.bindings.get(&forma_part).cloned() {
                if existing.vertex_weights.len() != evaluated.verts.len() {
                    let rebound = if existing.bone_names.len() == 1 {
                        bind_forma_mesh_rigid(
                            &forma_part,
                            &evaluated,
                            &rig.skeleton,
                            &existing.bone_names[0],
                        )?
                    } else {
                        bind_forma_mesh_auto(
                            &forma_part,
                            &evaluated,
                            &rig.skeleton,
                            Some(&existing.bone_names),
                            2.5,
                        )?
                    };
                    rig.bindings.insert(forma_part, rebound);
                }
            }
        }

        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = ent.mesh_revision.saturating_add(1);
            ent.bounds = new_bounds;
        }
        self.depsgraph.mark_part_geometry_dirty(entity_id, new_hash);
        if has_uvs {
            self.depsgraph.mark_part_uv_clean(entity_id, new_hash, false);
        }
        if self.rig.is_some() {
            self.depsgraph.mark_part_rig_clean(entity_id);
        }
        self.datablocks.invalidate_entity_materials(entity_id);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Generates and registers an anime 2D-in-3D tubular vector stroke FX part via `geometry::stroke_fx`.
    pub fn add_stroke_fx_part(
        &mut self,
        entity_id: &str,
        spec: &geometry::stroke_fx::AnimeStrokeSpec,
    ) -> Result<(), String> {
        let op_id = (self.entities.len() as u32 + 1).saturating_mul(32);
        let mesh = geometry::stroke_fx::stroke_to_polymesh(spec, op_id)?;
        self.insert_fx_poly_part(entity_id, "stroke_fx", mesh)
    }

    /// Generates and registers an anime sword-slash crescent arc FX part via `geometry::stroke_fx`.
    pub fn add_slash_arc_fx_part(
        &mut self,
        entity_id: &str,
        origin: [f64; 3],
        radius: f64,
        start_deg: f64,
        end_deg: f64,
        max_width: f64,
        segments: usize,
        color: [f32; 4],
    ) -> Result<(), String> {
        let op_id = (self.entities.len() as u32 + 1).saturating_mul(32);
        let mesh = geometry::stroke_fx::generate_slash_arc_mesh(
            origin, radius, start_deg, end_deg, max_width, segments, color, op_id,
        )?;
        self.insert_fx_poly_part(entity_id, "slash_arc_fx", mesh)
    }

    fn insert_fx_poly_part(
        &mut self,
        entity_id: &str,
        role: &str,
        mesh: PolyMesh,
    ) -> Result<(), String> {
        let hash = mesh_deterministic_hash(&mesh);
        let bounds = poly_bbox(&mesh);
        let has_uvs = poly_has_uvs(&mesh);
        self.session.set_poly_part(entity_id, mesh)?;
        self.entities.insert(
            entity_id.to_string(),
            SceneEntity {
                id: entity_id.to_string(),
                parent_id: None,
                role: role.to_string(),
                rig_group: None,
                material_id: None,
                forma_part: entity_id.to_string(),
                mesh_revision: 1,
                conditioning_provenance: None,
                bounds,
            },
        );
        if !self.build_order.iter().any(|x| x == entity_id) {
            self.build_order.push(entity_id.to_string());
        }
        self.depsgraph.register_entity(entity_id, hash, has_uvs);
        self.datablocks.invalidate_frames();
        Ok(())
    }

    /// Sets an audio RMS envelope `(time_s, rms)` track driving facial `ShapeKeyBank` lip-sync.
    pub fn set_lipsync_rms_track(&mut self, mut samples: Vec<(f32, f32)>, smile_bias: f32) {
        samples.retain(|(t, r)| t.is_finite() && r.is_finite());
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.lipsync_rms_track = samples;
        self.lipsync_smile_bias = smile_bias.clamp(0.0, 1.0);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Linearly samples the active lip-sync RMS envelope at `time_s`, if configured.
    pub fn sample_lipsync_rms(&self, time_s: f32) -> Option<f32> {
        if self.lipsync_rms_track.is_empty() {
            return None;
        }
        let t = time_s.max(0.0);
        if t <= self.lipsync_rms_track[0].0 {
            return Some(self.lipsync_rms_track[0].1.clamp(0.0, 1.0));
        }
        let last = *self.lipsync_rms_track.last()?;
        if t >= last.0 {
            return Some(last.1.clamp(0.0, 1.0));
        }
        let idx = self
            .lipsync_rms_track
            .partition_point(|&(kt, _)| kt <= t)
            .saturating_sub(1);
        let (t0, r0) = self.lipsync_rms_track[idx];
        let (t1, r1) = self.lipsync_rms_track[idx + 1];
        let dt = (t1 - t0).max(1e-6);
        let u = ((t - t0) / dt).clamp(0.0, 1.0);
        Some((r0 + (r1 - r0) * u).clamp(0.0, 1.0))
    }

    /// Sets sorted phoneme viseme track entries `(time_s, phoneme, intensity)` driving `ShapeKeyBank`.
    pub fn set_viseme_track(&mut self, mut track: Vec<(f32, String, f32)>) {
        track.retain(|(t, _, w)| t.is_finite() && w.is_finite());
        track.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.viseme_track = track;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Samples active `(phoneme, intensity)` at `time_s`, if a viseme track is configured.
    pub fn sample_viseme_at(&self, time_s: f32) -> Option<(&str, f32)> {
        if self.viseme_track.is_empty() {
            return None;
        }
        let t = time_s.max(0.0);
        let idx = self
            .viseme_track
            .partition_point(|(kt, _, _)| *kt <= t)
            .saturating_sub(1);
        let (_, ref ph, w) = self.viseme_track[idx];
        Some((ph.as_str(), w.clamp(0.0, 1.0)))
    }

    /// Attaches a procedural `motion::EmitterSpecV1` particle system rendered natively into `NprV3`.
    pub fn add_particle_emitter(
        &mut self,
        id: &str,
        origin_yup: [f32; 3],
        spec: motion::EmitterSpecV1,
        intensity: f32,
    ) {
        self.emitter_specs.retain(|(eid, _, _, _)| eid != id);
        self.emitter_specs
            .push((id.to_string(), origin_yup, spec, intensity.max(0.0)));
        self.datablocks.invalidate_frames();
    }

    /// Adds an animated material parameter keyframe (`metallic`, `roughness`, `emissive`, `base_r/g/b`).
    pub fn add_material_keyframe(&mut self, entity_id: &str, param: &str, time_s: f32, value: f32) {
        if !time_s.is_finite() || !value.is_finite() {
            return;
        }
        self.material_keyframes.push((
            entity_id.to_string(),
            param.trim().to_ascii_lowercase(),
            time_s.max(0.0),
            value,
        ));
        self.material_keyframes.sort_by(|a, b| a.2.total_cmp(&b.2));
        self.datablocks.invalidate_frames();
    }

    fn sample_material_param(&self, entity_id: &str, param: &str, time_s: f32) -> Option<f32> {
        let mut keys: Vec<(f32, f32)> = self
            .material_keyframes
            .iter()
            .filter(|(e, p, _, _)| e == entity_id && p == param)
            .map(|(_, _, t, v)| (*t, *v))
            .collect();
        if keys.is_empty() {
            return None;
        }
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        let t = time_s.max(0.0);
        if t <= keys[0].0 {
            return Some(keys[0].1);
        }
        if t >= keys[keys.len() - 1].0 {
            return Some(keys[keys.len() - 1].1);
        }
        let idx = keys
            .partition_point(|&(kt, _)| kt <= t)
            .saturating_sub(1)
            .min(keys.len().saturating_sub(2));
        let (t0, v0) = keys[idx];
        let (t1, v1) = keys[idx + 1];
        let u = ((t - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0);
        Some(v0 + (v1 - v0) * u)
    }

    /// Applies `NprV3Settings` (multi-light Point/Spot, IBL, PCSS, SSAO, Bloom, DoF, AgX) and selects `RenderProfile::NprV3`.
    pub fn set_lookdev_settings(&mut self, settings: NprV3Settings) {
        self.render_profile = Some(RenderProfile::NprV3);
        self.npr_v3_settings = Some(settings);
        self.datablocks.invalidate_frames();
    }

    /// Applies an interactive viewport brush (`sculpt`, `weight_paint`, or `texture_paint`)
    /// at a Studio Y-up 3D hit point directly on the authoritative Rust scene data.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_viewport_brush(
        &mut self,
        entity_id: &str,
        mode: &str,
        hit_point_yup: [f32; 3],
        radius: f32,
        strength: f32,
        color: Option<[f32; 3]>,
        sculpt_kind: Option<&str>,
        bone_name: Option<&str>,
    ) -> Result<(), String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] apply_viewport_brush: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        // Convert Studio Y-up [x, y, z] -> Forma Z-up [x, -z, y]
        let center_zup = geometry::core::math::Vec3::new(
            hit_point_yup[0] as f64,
            -(hit_point_yup[2] as f64),
            hit_point_yup[1] as f64,
        );
        let rad = (radius as f64).clamp(0.01, 2.0);
        let strn = (strength as f64).clamp(0.01, 1.0);

        match mode.trim().to_ascii_lowercase().as_str() {
            "sculpt" => {
                let poly = self.session.get_poly_part(&forma_part)?;
                let sm = match sculpt_kind
                    .unwrap_or("inflate")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "smooth" => geometry::core::deform::SculptMode::Smooth,
                    "flatten" => geometry::core::deform::SculptMode::Flatten,
                    "pinch" => geometry::core::deform::SculptMode::Pinch,
                    "crease" => geometry::core::deform::SculptMode::Crease,
                    _ => geometry::core::deform::SculptMode::Inflate,
                };
                let disp = if matches!(sm, geometry::core::deform::SculptMode::Smooth) {
                    (strn * 3.0).ceil()
                } else {
                    strn * 0.035
                };
                let sculpted = geometry::core::deform::deform_sculpt(
                    &poly,
                    sm,
                    center_zup,
                    rad,
                    disp,
                    geometry::core::math::Vec3::ZERO,
                    0,
                    (self.entities[entity_id].mesh_revision as u32).saturating_add(7),
                )?;
                let _ = self.update_part_geometry(entity_id, sculpted)?;
                Ok(())
            }
            "weight_paint" => {
                let poly = self.effective_poly_part(entity_id)?;
                let rig = self
                    .rig
                    .as_mut()
                    .ok_or_else(|| "[CHECK] weight_paint: scene has no RigSystem".to_string())?;
                let binding = rig.bindings.get_mut(&forma_part).ok_or_else(|| {
                    format!("[CHECK] weight_paint: entity '{entity_id}' has no skin binding")
                })?;
                if binding.bone_names.is_empty() {
                    return Err("[CHECK] weight_paint: binding has no bones".to_string());
                }
                let target_bone_idx = if let Some(bname) = bone_name {
                    if let Some(pos) = binding.bone_names.iter().position(|b| b == bname) {
                        pos
                    } else if rig.skeleton.bones.contains_key(bname) {
                        binding.bone_names.push(bname.to_string());
                        binding.bone_names.len() - 1
                    } else {
                        return Err(format!("[CHECK] weight_paint: bone '{bname}' not found in skeleton"));
                    }
                } else {
                    // Choose nearest bound bone centroid in Forma Z-up
                    let hp = glam::Vec3::new(
                        center_zup.x as f32,
                        center_zup.y as f32,
                        center_zup.z as f32,
                    );
                    binding
                        .bone_names
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let da = rig
                                .skeleton
                                .bones
                                .get(*a)
                                .map(|bn| ((bn.head + bn.tail) * 0.5).distance_squared(hp))
                                .unwrap_or(f32::MAX);
                            let db = rig
                                .skeleton
                                .bones
                                .get(*b)
                                .map(|bn| ((bn.head + bn.tail) * 0.5).distance_squared(hp))
                                .unwrap_or(f32::MAX);
                            da.total_cmp(&db)
                        })
                        .map(|(i, _)| i)
                        .unwrap_or(0)
                };
                for (vi, v) in poly.verts.iter().enumerate() {
                    let dist = (*v - center_zup).len();
                    if dist >= rad || vi >= binding.vertex_weights.len() {
                        continue;
                    }
                    let u = dist / rad;
                    let falloff = ((1.0 - u).powi(2) * (1.0 + 2.0 * u) * strn * 0.5) as f32;
                    let vw = &mut binding.vertex_weights[vi];
                    let mut existing_slot = None;
                    for slot in 0..4 {
                        if vw.bones[slot] == target_bone_idx && vw.weights[slot] > 0.0 {
                            existing_slot = Some(slot);
                            break;
                        }
                    }
                    let slot = existing_slot.unwrap_or_else(|| {
                        let mut min_i = 0usize;
                        for s in 1..4 {
                            if vw.weights[s] < vw.weights[min_i] {
                                min_i = s;
                            }
                        }
                        vw.bones[min_i] = target_bone_idx;
                        min_i
                    });
                    vw.weights[slot] = (vw.weights[slot] + falloff).clamp(0.0, 1.0);
                    let sum: f32 = vw.weights.iter().sum();
                    if sum > 1e-6 {
                        for w in &mut vw.weights {
                            *w /= sum;
                        }
                    }
                }
                self.depsgraph.mark_rig_dirty();
                self.depsgraph.mark_part_rig_clean(entity_id);
                self.datablocks.invalidate_frames();
                Ok(())
            }
            "texture_paint" => {
                let base_poly = self.session.get_poly_part(&forma_part)?;
                let base_missing_uvs = base_poly.faces.is_empty()
                    || base_poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if base_missing_uvs {
                    let mut unwrapped = (*base_poly).clone();
                    let _ = geometry::core::uv::unwrap_lscm(&mut unwrapped, 45.0, 0.015);
                    self.session.set_poly_part(&forma_part, unwrapped)?;
                }
                let mut poly = (*self.effective_poly_part(entity_id)?).clone();
                let eff_missing_uvs = poly.faces.is_empty()
                    || poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if eff_missing_uvs {
                    let _ = geometry::core::uv::unwrap_lscm(&mut poly, 45.0, 0.015);
                }
                if !self.baked_materials.contains_key(entity_id) && self.material_system.is_some() {
                    let _ = self.bake_materials();
                }
                let rgb = color.unwrap_or([0.92, 0.28, 0.24]);
                let brush_rgba = [
                    (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    255u8,
                ];
                let (mut maps, toon_ov) = self
                    .baked_materials
                    .get(entity_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        let base = poly
                            .materials
                            .first()
                            .map(|m| m.color)
                            .unwrap_or([0.8, 0.8, 0.8, 1.0]);
                        let w = 256u32;
                        let h = 256u32;
                        let mut albedo_px = Vec::with_capacity((w * h * 4) as usize);
                        let mut norm_px = Vec::with_capacity((w * h * 4) as usize);
                        let mut orm_px = Vec::with_capacity((w * h * 4) as usize);
                        for _ in 0..(w * h) {
                            albedo_px.extend_from_slice(&[
                                (base[0].clamp(0.0, 1.0) * 255.0) as u8,
                                (base[1].clamp(0.0, 1.0) * 255.0) as u8,
                                (base[2].clamp(0.0, 1.0) * 255.0) as u8,
                                255,
                            ]);
                            norm_px.extend_from_slice(&[128, 128, 255, 255]);
                            orm_px.extend_from_slice(&[255, 140, 12, 255]);
                        }
                        (
                            BakedMaterialMaps {
                                albedo: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: albedo_px,
                                },
                                normal: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: norm_px,
                                },
                                orm: material::TextureRgba {
                                    width: w,
                                    height: h,
                                    pixels: orm_px,
                                },
                                emissive: None,
                                height_map: None,
                                ao_map: None,
                                opacity_map: None,
                                thickness_map: None,
                                bent_normal: None,
                                position_map: None,
                                id_map: None,
                                width: w,
                                height: h,
                                target_texels_per_meter: 512.0,
                                corner_tangents: Vec::new(),
                            },
                            None,
                        )
                    });

                let w = maps.albedo.width as usize;
                let h = maps.albedo.height as usize;
                if w > 0 && h > 0 {
                    let texel_rad = ((rad * 180.0).round() as isize).clamp(2, 48);
                    let alpha = strn.clamp(0.05, 1.0) as f32;
                    for f in &poly.faces {
                        if f.verts.is_empty() || f.uvs.len() != f.verts.len() {
                            continue;
                        }
                        let mut centroid = geometry::core::math::Vec3::ZERO;
                        for &vi in &f.verts {
                            if let Some(vp) = poly.verts.get(vi) {
                                centroid = centroid + *vp;
                            }
                        }
                        centroid = centroid * (1.0 / f.verts.len() as f64);
                        let dist = (centroid - center_zup).len();
                        if dist > rad {
                            continue;
                        }
                        let falloff =
                            (((1.0 - dist / rad).powi(2)) as f32 * alpha).clamp(0.0, 1.0);
                        let mut uv_c = [0.0f64; 2];
                        for uv in &f.uvs {
                            uv_c[0] += uv[0] as f64;
                            uv_c[1] += uv[1] as f64;
                        }
                        uv_c[0] /= f.uvs.len() as f64;
                        uv_c[1] /= f.uvs.len() as f64;
                        let cx = (uv_c[0].rem_euclid(1.0) * w as f64) as isize;
                        let cy = ((1.0 - uv_c[1].rem_euclid(1.0)) * h as f64) as isize;
                        for dy in -texel_rad..=texel_rad {
                            let py = cy + dy;
                            if py < 0 || py >= h as isize {
                                continue;
                            }
                            for dx in -texel_rad..=texel_rad {
                                let px = cx + dx;
                                if px < 0 || px >= w as isize {
                                    continue;
                                }
                                let r2 = (dx * dx + dy * dy) as f32 / (texel_rad * texel_rad) as f32;
                                if r2 > 1.0 {
                                    continue;
                                }
                                let a = falloff * (1.0 - r2);
                                let idx = ((py as usize) * w + (px as usize)) * 4;
                                for c in 0..3 {
                                    let dst = maps.albedo.pixels[idx + c] as f32;
                                    let src = brush_rgba[c] as f32;
                                    maps.albedo.pixels[idx + c] =
                                        (dst + (src - dst) * a).round().clamp(0.0, 255.0) as u8;
                                }
                            }
                        }
                    }
                }
                self.depsgraph.mark_material_dirty();
                self.set_part_baked_material(entity_id, maps, toon_ov);
                Ok(())
            }
            other => Err(format!(
                "[CHECK] Unknown viewport brush mode '{other}'. Use sculpt | weight_paint | texture_paint."
            )),
        }
    }

    /// Updates editable per-bone keyframes and invalidates ONLY Pose/Frame evaluation
    /// (never touching Geometry, UV, Rig bindings, or baked Materials).
    pub fn set_bone_keyframes(&mut self, keyframes: Vec<BoneKeyframe>) {
        self.bone_keyframes = keyframes;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Stores a freshly baked per-entity material into both `baked_materials` and the shared
    /// `DatablockStore`, marking ONLY that entity's material node clean.
    pub fn set_part_baked_material(
        &mut self,
        entity_id: &str,
        maps: BakedMaterialMaps,
        toon_override: Option<ToonOverride>,
    ) {
        if self.entities.contains_key(entity_id) {
            if let Ok(poly) = self.effective_poly_part(entity_id) {
                let geom_hash = mesh_deterministic_hash(&poly);
                let key = MaterialDatablockKey {
                    entity_id: entity_id.to_string(),
                    geom_hash,
                    mat_rev: self.depsgraph.revisions().mat_rev,
                    style_hash: self.compute_style_bake_hash(),
                };
                self.datablocks.insert_material(
                    key,
                    Arc::new(BakedMaterialDatablock {
                        maps: maps.clone(),
                        toon_override,
                    }),
                );
                self.depsgraph.mark_part_material_clean(entity_id, geom_hash);
            }
        }
        self.baked_materials
            .insert(entity_id.to_string(), (maps, toon_override));
    }

    fn compute_style_bake_hash(&self) -> u64 {
        let mut h = DeterministicHasher::new();
        if let Some(ref fl) = self.face_look {
            h.write_u64(1);
            let encoded = serde_json::to_string(fl).unwrap_or_default();
            h.write_str(&encoded);
        } else {
            h.write_u64(0);
        }
        h.finish()
    }

    fn compute_frame_state_hash(&self) -> u64 {
        let mut h = DeterministicHasher::new();
        let rev = self.depsgraph.revisions();
        h.write_u64(rev.geom_rev);
        h.write_u64(rev.rig_rev);
        h.write_u64(rev.pose_rev);
        h.write_u64(self.entities.len() as u64);
        for ent in self.entities.values() {
            h.write_u64(ent.mesh_revision);
        }
        h.write_u64(self.bone_keyframes.len() as u64);
        for kf in &self.bone_keyframes {
            h.write_str(&kf.bone);
            h.write_f32(kf.time_s);
            for r in kf.rotation_deg {
                h.write_f32(r);
            }
            if let Some(p) = kf.position_offset {
                h.write_u64(1);
                for v in p {
                    h.write_f32(v);
                }
            } else {
                h.write_u64(0);
            }
            if let Some(ref e) = kf.ease {
                h.write_str(e);
            }
        }
        if let Some(ref ch) = self.jolt_character {
            h.write_u64(1);
            h.write_f32(ch.position.x);
            h.write_f32(ch.position.y);
            h.write_f32(ch.position.z);
            h.write_f32(ch.foot_y());
            h.write_u64(match ch.ground_state {
                GroundState::OnGround => 1,
                GroundState::OnSteepGround => 2,
                GroundState::InAir => 3,
            });
        } else {
            h.write_u64(0);
        }
        if let (Some(ref rag), Some(ref jw)) = (&self.jolt_ragdoll, &self.jolt_world) {
            h.write_u64(1);
            for (bname, &bid) in &rag.bone_bodies {
                h.write_str(bname);
                if let Some(body) = jw.bodies.get(&bid) {
                    h.write_f32(body.position.x);
                    h.write_f32(body.position.y);
                    h.write_f32(body.position.z);
                    h.write_f32(body.rotation.x);
                    h.write_f32(body.rotation.y);
                    h.write_f32(body.rotation.z);
                    h.write_f32(body.rotation.w);
                }
            }
        } else {
            h.write_u64(0);
        }
        h.write_f32(self.last_cloth_time_s);
        h.write_u64(self.active_cloths.len() as u64);
        for (cid, sb) in &self.active_cloths {
            h.write_str(cid);
            h.write_u64(sb.positions.len() as u64);
            if let Some(first) = sb.positions.first() {
                h.write_f32(first[0]);
                h.write_f32(first[1]);
                h.write_f32(first[2]);
            }
            if let Some(last) = sb.positions.last() {
                h.write_f32(last[0]);
                h.write_f32(last[1]);
                h.write_f32(last[2]);
            }
        }
        h.write_u64(self.modifier_stacks.len() as u64);
        for (eid, stack) in &self.modifier_stacks {
            h.write_str(eid);
            h.write_u64(stack.modifiers.len() as u64);
            for m in &stack.modifiers {
                h.write_str(&m.id);
                h.write_u64(u64::from(m.enabled));
                if let Ok(kind_json) = serde_json::to_string(&m.kind) {
                    h.write_str(&kind_json);
                }
            }
        }
        if let Some(ref rig) = self.rig {
            h.write_u64(rig.shape_keys.len() as u64);
            for (part, bank) in &rig.shape_keys {
                h.write_str(part);
                h.write_u64(bank.targets.len() as u64);
                for (tname, tgt) in &bank.targets {
                    h.write_str(tname);
                    h.write_f32(tgt.weight);
                }
                h.write_u64(bank.pose_drivers.len() as u64);
            }
        } else {
            h.write_u64(0);
        }
        h.write_u64(self.lipsync_rms_track.len() as u64);
        h.write_f32(self.lipsync_smile_bias);
        for &(lt, lr) in &self.lipsync_rms_track {
            h.write_f32(lt);
            h.write_f32(lr);
        }
        h.finish()
    }

    /// Enables the pure-Rust JoltPhysics world with a static ground plane at `ground_y`
    /// and a capsule `JoltCharacterVirtual` sized to the current scene height.
    pub fn enable_jolt_ground_physics(&mut self, ground_y: f32) {
        let mut world = JoltPhysicsSystem::new();
        world.add_body(BodyCreationSettings::static_plane(
            "ground_plane",
            Vec3::Y,
            ground_y,
        ));
        let mut max_z = 1.7f32;
        for ent in self.entities.values() {
            max_z = max_z.max(ent.bounds.1[2] as f32);
        }
        let half_h = (max_z * 0.35).clamp(0.25, 0.75);
        let rad = (max_z * 0.14).clamp(0.15, 0.35);
        let start_y = ground_y + half_h + rad + 0.15;
        let ch = JoltCharacterVirtual::new(
            self.object_id.clone(),
            Vec3::new(0.0, start_y, 0.0),
            half_h,
            rad,
        );
        self.jolt_world = Some(world);
        self.jolt_character = Some(ch);
        self.jolt_ground_y = Some(ground_y);
        self.jolt_origin_xz = [0.0, 0.0];
        if let Some(ref mut sim) = self.motion {
            sim.enable_jolt_physics(ground_y);
        }
    }

    /// Steps the attached JoltPhysics world & virtual character controller forward by `steps` fixed steps (`dt`).
    /// Returns `(ground_state, foot_y, contact_count)`.
    pub fn step_jolt_physics(
        &mut self,
        steps: usize,
        dt: f32,
        desired_horizontal_vel: Vec3,
    ) -> Result<(GroundState, f32, usize), String> {
        let world = self
            .jolt_world
            .as_mut()
            .ok_or_else(|| "[CHECK] step_jolt_physics: call enable_jolt_ground_physics first".to_string())?;
        for _ in 0..steps.max(1) {
            world.step_fixed(dt);
            if let Some(ref mut ch) = self.jolt_character {
                ch.update(dt, desired_horizontal_vel, world);
            }
        }
        let contacts = world.contact_count();
        let (gs, fy) = self
            .jolt_character
            .as_ref()
            .map(|c| (c.ground_state, c.foot_y()))
            .unwrap_or((GroundState::InAir, 0.0));
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok((gs, fy, contacts))
    }

    /// Activates an articulated pure-Rust `JoltRagdoll` bound to the active `RigSystem` skeleton
    /// inside `jolt_world` (`MVC §2.4`). Returns the number of dynamic ragdoll bone bodies created.
    pub fn enable_jolt_ragdoll(&mut self) -> Result<usize, String> {
        let ground_y = self.jolt_ground_y.unwrap_or(0.0);
        // Reset cleanly onto a fresh Jolt world with ground plane so repeated toggles are deterministic.
        self.enable_jolt_ground_physics(ground_y);
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] enable_jolt_ragdoll: no RigSystem attached".to_string())?;
        let poses = rig.evaluate()?;
        let world = self
            .jolt_world
            .as_mut()
            .ok_or_else(|| "[CHECK] enable_jolt_ragdoll: jolt_world unavailable".to_string())?;

        let to_yup = |v: Vec3| -> Vec3 {
            Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                v.x as f64, v.y as f64, v.z as f64,
            )))
        };

        // Include primary articulated body chain (skip micro eye/jaw bones for stable capsule solver)
        let mut bone_specs: Vec<(String, Option<String>, Vec3, Vec3, f32)> = Vec::new();
        for (name, bone) in &rig.skeleton.bones {
            if matches!(name.as_str(), "eye_l" | "eye_r" | "jaw") {
                continue;
            }
            let (head_z, tail_z) = poses
                .get(name)
                .map(|p| (p.world_head, p.world_tail))
                .unwrap_or((bone.head, bone.tail));
            let mass = match name.as_str() {
                "pelvis" | "chest" => 12.0,
                "spine" => 10.0,
                "head" => 4.5,
                "thigh_l" | "thigh_r" => 7.0,
                "shin_l" | "shin_r" => 4.5,
                _ => 2.5,
            };
            bone_specs.push((
                name.clone(),
                bone.parent.clone(),
                to_yup(head_z),
                to_yup(tail_z),
                mass,
            ));
        }
        let ragdoll = JoltRagdoll::create_from_bones(world, &bone_specs);
        let mut rest_rots = BTreeMap::new();
        for (bname, &bid) in &ragdoll.bone_bodies {
            if let Some(body) = world.bodies.get_mut(&bid) {
                rest_rots.insert(bname.clone(), body.rotation);
                // Small lateral/forward tip impulse on upper body so ragdoll naturally collapses instead of balancing vertically.
                if matches!(bname.as_str(), "chest" | "head" | "spine") {
                    body.linear_velocity = Vec3::new(0.45, 0.0, 0.65);
                    body.angular_velocity = Vec3::new(0.8, 0.25, -0.5);
                }
            }
        }
        let count = ragdoll.bone_bodies.len();
        self.jolt_ragdoll_rest_rots = rest_rots;
        self.jolt_ragdoll = Some(ragdoll);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(count)
    }

    /// Disables the active `JoltRagdoll` and restores normal animated character controller control.
    pub fn disable_jolt_ragdoll(&mut self) {
        let ground_y = self.jolt_ground_y.unwrap_or(0.0);
        self.jolt_ragdoll = None;
        self.jolt_ragdoll_rest_rots.clear();
        self.enable_jolt_ground_physics(ground_y);
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
    }

    /// Evaluates smooth interpolated additive per-bone keyframe overrides (`MVC §2.7`) at `time_s`.
    pub fn sample_bone_keyframe_overrides(
        &self,
        time_s: f32,
    ) -> BTreeMap<String, (Vec3, glam::Quat)> {
        let mut out = BTreeMap::new();
        if self.bone_keyframes.is_empty() {
            return out;
        }
        let mut grouped: BTreeMap<&str, Vec<&BoneKeyframe>> = BTreeMap::new();
        for kf in &self.bone_keyframes {
            grouped.entry(kf.bone.as_str()).or_default().push(kf);
        }
        for (bone, mut keys) in grouped {
            keys.sort_by(|a, b| {
                a.time_s
                    .partial_cmp(&b.time_s)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let eval_kf = |k: &BoneKeyframe| -> (Vec3, Vec3) {
                (
                    k.position_offset.map(Vec3::from_array).unwrap_or(Vec3::ZERO),
                    Vec3::from_array(k.rotation_deg),
                )
            };
            let (pos_off, rot_deg) = if keys.len() == 1 || time_s <= keys[0].time_s {
                eval_kf(keys[0])
            } else if time_s >= keys[keys.len() - 1].time_s {
                eval_kf(keys[keys.len() - 1])
            } else {
                let mut pair = (keys[0], keys[1]);
                for w in keys.windows(2) {
                    if time_s >= w[0].time_s && time_s <= w[1].time_s {
                        pair = (w[0], w[1]);
                        break;
                    }
                }
                let span = (pair.1.time_s - pair.0.time_s).max(1e-5);
                let u = ((time_s - pair.0.time_s) / span).clamp(0.0, 1.0);
                let ease_name = pair.1.ease.as_deref().unwrap_or("in_out_sine");
                let alpha = motion::eval_ease(Some(ease_name), None, u);
                let (p0, r0) = eval_kf(pair.0);
                let (p1, r1) = eval_kf(pair.1);
                (p0.lerp(p1, alpha), r0.lerp(r1, alpha))
            };
            let q = glam::Quat::from_euler(
                glam::EulerRot::XYZ,
                rot_deg.x.to_radians(),
                rot_deg.y.to_radians(),
                rot_deg.z.to_radians(),
            );
            out.insert(bone.to_string(), (pos_off, q));
        }
        out
    }

    /// Attaches a Forma clothing entity (`cloak`, `shirt`, `skirt`, etc.) to `motion-core::XpbdSoftBody`
    /// and emits a portable [`ClothBindingSpec`] for Studio's `tinyNeDO` WebGPU adapter.
    /// Vertices within the top `pin_top_fraction` of Z-height are pinned to `parent_bone`.
    pub fn attach_cloth_entity(
        &mut self,
        entity_id: &str,
        parent_bone: &str,
        pin_top_fraction: f32,
    ) -> Result<ClothBindingSpec, String> {
        let forma_part = self
            .entities
            .get(entity_id)
            .ok_or_else(|| format!("[CHECK] attach_cloth_entity: unknown entity '{entity_id}'"))?
            .forma_part
            .clone();
        let poly = self.session.get_poly_part(&forma_part)?;
        let (mn, mx) = poly_bbox(&poly);
        let z_span = (mx[2] - mn[2]).max(1e-4);
        let z_thresh = mx[2] - z_span * (pin_top_fraction.clamp(0.05, 0.5) as f64);
        let mut pinned: Vec<usize> = poly
            .verts
            .iter()
            .enumerate()
            .filter_map(|(i, v)| if v.z >= z_thresh { Some(i) } else { None })
            .collect();
        if pinned.is_empty() && !poly.verts.is_empty() {
            pinned.push(0);
        }
        // Forma meshes are Z-up -> gravity in Forma mesh space acts along -Z.
        let cfg = XpbdSoftBodyConfig {
            gravity: [0.0, 0.0, -9.81],
            substeps: 4,
            ground_y: -1e4,
            ..XpbdSoftBodyConfig::default()
        };
        let sb = XpbdSoftBody::from_forma_mesh(&poly, &pinned, cfg);
        let rest_positions_yup: Vec<[f32; 3]> = poly.verts.iter().map(|&v| z_up_to_y_up(v)).collect();
        let mut indices: Vec<u32> = Vec::with_capacity(poly.faces.len() * 6);
        for fi in 0..poly.faces.len() {
            for [a, b, c] in poly.triangulate_face(fi) {
                indices.push(a as u32);
                indices.push(b as u32);
                indices.push(c as u32);
            }
        }
        let spec = ClothBindingSpec {
            entity_id: entity_id.to_string(),
            parent_bone: parent_bone.to_string(),
            pinned_vertices: pinned,
            gravity: [0.0, -9.81, 0.0],
            damping: 0.985,
            stiffness: 0.85,
            rest_positions_yup,
            indices,
        };
        self.cloth_bindings.insert(entity_id.to_string(), spec.clone());
        self.active_cloths.insert(entity_id.to_string(), sb);
        self.last_cloth_time_s = -1.0;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(spec)
    }

    /// Derives Forma Z-up sphere colliders along active character bones (delegated to `rig-core`).
    pub fn compute_body_sphere_colliders(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<XpbdSphereCollider> {
        rigging::compute_body_sphere_colliders_zup(poses)
            .into_iter()
            .map(|c| XpbdSphereCollider {
                center: c.center,
                radius: c.radius,
            })
            .collect()
    }

    /// Derives Studio Y-up collision capsules along evaluated bones (delegated to `rig-core`).
    pub fn compute_body_capsules_yup(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<BodyCapsuleSummary> {
        rigging::compute_body_capsules_yup(poses)
            .into_iter()
            .map(|c| BodyCapsuleSummary {
                a: c.a,
                b: c.b,
                radius: c.radius,
            })
            .collect()
    }

    /// Steps all attached XPBD cloth entities for `steps` fixed steps (`dt`), tracking their pinned
    /// parent-bone displacement at `time_s`, colliding against live body bone spheres, and resetting
    /// deterministically when scrubbing backward in time.
    pub fn step_cloth(&mut self, time_s: f32, steps: usize, dt: f32) -> Result<f32, String> {
        if self.active_cloths.is_empty() {
            return Ok(0.0);
        }
        let reset_needed = time_s <= 1e-4
            || self.last_cloth_time_s < 0.0
            || time_s + 1e-4 < self.last_cloth_time_s
            || (time_s - self.last_cloth_time_s) > 0.25;
        let frame = self.evaluate_at(time_s)?;
        let rest_poses = self
            .rig
            .as_ref()
            .map(|r| r.evaluate())
            .transpose()?
            .unwrap_or_default();
        let colliders = Self::compute_body_sphere_colliders(&frame.poses);

        let mut max_disp = 0.0f32;
        let ids: Vec<String> = self.active_cloths.keys().cloned().collect();
        for id in ids {
            let Some(spec) = self.cloth_bindings.get(&id).cloned() else {
                continue;
            };
            let delta = match (frame.poses.get(&spec.parent_bone), rest_poses.get(&spec.parent_bone)) {
                (Some(cur), Some(rest)) => cur.world_head - rest.world_head,
                _ => Vec3::ZERO,
            };
            let Some(forma_part) = self.entities.get(&id).map(|e| e.forma_part.clone()) else {
                continue;
            };
            let poly = self.session.get_poly_part(&forma_part)?;
            let Some(sb) = self.active_cloths.get_mut(&id) else {
                continue;
            };
            if reset_needed {
                for (i, v) in poly.verts.iter().enumerate() {
                    if i < sb.positions.len() {
                        let p = [
                            v.x as f32 + delta.x,
                            v.y as f32 + delta.y,
                            v.z as f32 + delta.z,
                        ];
                        sb.positions[i] = p;
                        sb.prev_positions[i] = p;
                    }
                    if i < sb.velocities.len() {
                        sb.velocities[i] = [0.0, 0.0, 0.0];
                    }
                }
            }
            // Sync pinned vertices with parent bone displacement in Forma Z-up space.
            for &pi in &spec.pinned_vertices {
                if pi < poly.verts.len() && pi < sb.positions.len() {
                    let base = poly.verts[pi];
                    let target = [
                        base.x as f32 + delta.x,
                        base.y as f32 + delta.y,
                        base.z as f32 + delta.z,
                    ];
                    sb.positions[pi] = target;
                    sb.prev_positions[pi] = target;
                    if pi < sb.velocities.len() {
                        sb.velocities[pi] = [0.0, 0.0, 0.0];
                    }
                }
            }
            for _ in 0..steps.max(1) {
                sb.step(dt, &colliders);
            }
            for (i, &p) in sb.positions.iter().enumerate() {
                if i < poly.verts.len() {
                    let b = poly.verts[i];
                    let d = ((p[0] - b.x as f32).powi(2)
                        + (p[1] - b.y as f32).powi(2)
                        + (p[2] - b.z as f32).powi(2))
                    .sqrt();
                    if d > max_disp {
                        max_disp = d;
                    }
                }
            }
        }
        self.last_cloth_time_s = time_s;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(max_disp)
    }

    /// Runs `bonedry-lint` rig track hygiene & skin weight validation on the active `RigSystem`.
    pub fn lint_rig_hygiene(&self) -> Result<RigHygieneReport, String> {
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] lint_rig_hygiene: no RigSystem attached".to_string())?;
        Ok(rig.lint_hygiene())
    }

    /// Evaluates per-part LBS skinning quality metrics via `rigging::bonedry_bind::skin_quality`
    /// (`fragility`, stretch/normal variance, ARAP membrane energy) across all bound parts.
    pub fn evaluate_skin_quality(&self) -> Result<BTreeMap<String, SkinQualityReport>, String> {
        let rig = self
            .rig
            .as_ref()
            .ok_or_else(|| "[CHECK] evaluate_skin_quality: no RigSystem attached".to_string())?;
        let cfg = SkinPoseConfig {
            n_poses: 8,
            max_angle: 0.45,
            seed: 42,
        };
        let mut reports = BTreeMap::new();
        for (part_id, binding) in &rig.bindings {
            if binding.bone_names.len() < 2 {
                continue;
            }
            if let Ok(poly) = self.session.get_poly_part(part_id) {
                if let Ok(rep) =
                    evaluate_forma_skin_quality(part_id, &poly, &rig.skeleton, binding, &cfg)
                {
                    reports.insert(part_id.clone(), rep);
                }
            }
        }
        Ok(reports)
    }

    /// Runs Hullyeah topological repair conditioning on primary structural entities (generalized by
    /// `role`/`id` for arbitrary characters, creatures, vehicles, or props — or all entities when
    /// `condition_all == true`) instead of hardcoding entity ID `"torso"`.
    pub fn condition_primary_parts_with_hullyeah(
        &mut self,
        condition_all: bool,
    ) -> Result<Vec<ConditioningProvenance>, String> {
        let target_ids: Vec<String> = if condition_all {
            self.build_order.clone()
        } else {
            let mut matched: Vec<String> = self
                .build_order
                .iter()
                .filter(|id| {
                    let id_low = id.to_ascii_lowercase();
                    let role_low = self
                        .entities
                        .get(*id)
                        .map(|e| e.role.to_ascii_lowercase())
                        .unwrap_or_default();
                    let is_primary = |s: &str| {
                        s.contains("torso")
                            || s.contains("chest")
                            || s.contains("body")
                            || s.contains("head")
                            || s.contains("pelvis")
                            || s.contains("chassis")
                            || s.contains("hull")
                    };
                    is_primary(&id_low) || is_primary(&role_low)
                })
                .cloned()
                .collect();
            if matched.is_empty() {
                // Fallback for arbitrary props/creatures: condition the largest-volume part
                if let Some(largest) = self.build_order.iter().max_by(|a, b| {
                    let vol = |id: &str| {
                        self.entities
                            .get(id)
                            .map(|e| {
                                let d = [
                                    (e.bounds.1[0] - e.bounds.0[0]).abs(),
                                    (e.bounds.1[1] - e.bounds.0[1]).abs(),
                                    (e.bounds.1[2] - e.bounds.0[2]).abs(),
                                ];
                                d[0] * d[1] * d[2]
                            })
                            .unwrap_or(0.0)
                    };
                    vol(a).total_cmp(&vol(b))
                }) {
                    matched.push(largest.clone());
                }
            }
            matched
        };

        let mut provs = Vec::with_capacity(target_ids.len());
        for id in target_ids {
            let prov = self.condition_part_with_hullyeah(
                &id,
                ConditioningOp::Repair {
                    weld_eps: 1e-4,
                    max_hole_edges: 16,
                },
            )?;
            provs.push(prov);
        }
        Ok(provs)
    }

    /// Collects clones of all effective Forma `PolyMesh` parts (including non-destructive modifiers).
    pub fn collect_poly_meshes(&self) -> Result<BTreeMap<String, PolyMesh>, String> {
        let mut meshes = BTreeMap::new();
        for id in &self.build_order {
            let poly = self.effective_poly_part(id)?;
            meshes.insert(id.clone(), (*poly).clone());
        }
        Ok(meshes)
    }

    /// Unwraps and packs missing face-corner UVs via Hullyeah (`conditioning::uv::unwrap_and_pack_uvs`
    /// near-linear MaxRects/Skyline packer), falling back to `geometry::core::uv::unwrap_lscm` on tiny/degenerate meshes.
    /// Consults [`SceneDepsgraph`] so clean entities are skipped incrementally.
    /// Returns the number of parts unwrapped.
    pub fn unwrap_missing_uvs(&mut self) -> Result<usize, String> {
        let mut unwrapped = 0usize;
        let ids = self.build_order.clone();
        for id in ids {
            let poly = self.session.get_poly_part(&id)?;
            let geom_hash = mesh_deterministic_hash(&poly);
            if !self.depsgraph.needs_uv_unwrap(&id, geom_hash) {
                self.depsgraph.record_uv_hit();
                continue;
            }
            if poly_has_uvs(&poly) {
                self.depsgraph.mark_part_uv_clean(&id, geom_hash, false);
                self.depsgraph.record_uv_hit();
                continue;
            }
            let mut cloned = (*poly).clone();
            if hullyeah_unwrap_and_pack_forma_mesh(&mut cloned, 45.0, 0.015).is_err() {
                geometry::core::uv::unwrap_lscm(&mut cloned, 45.0, 0.015)
                    .map_err(|e| format!("unified_scene uv unwrap failed on '{id}': {e}"))?;
            }
            let post_hash = mesh_deterministic_hash(&cloned);
            self.session.set_poly_part(&id, cloned)?;
            self.depsgraph.mark_part_uv_clean(&id, post_hash, true);
            self.depsgraph.record_uv_miss();
            self.datablocks.invalidate_entity_materials(&id);
            self.datablocks.invalidate_frames();
            unwrapped += 1;
        }
        Ok(unwrapped)
    }

    /// Evaluates a Rig-Lang script against all current Forma meshes in this scene.
    pub fn set_rig_script(&mut self, rig_script: &str) -> Result<RigObservation, String> {
        let meshes = self.collect_poly_meshes()?;
        let mut rig = RigSystem::new();
        let obs = eval_rig_script_with_meshes(&mut rig, rig_script, &meshes)?;
        self.rig = Some(rig);
        self.depsgraph.mark_rig_dirty();
        self.depsgraph.mark_all_rig_clean();
        self.datablocks.invalidate_frames();
        Ok(obs)
    }

    /// Compiles and bakes a `UniversalMotionDoc` JSON timeline into `motion::SimulationWorld`.
    pub fn set_motion_doc(
        &mut self,
        motion_json: &str,
        bake_duration_s: f32,
    ) -> Result<usize, String> {
        let mut world = eval_motion_json(motion_json)?;
        let dur = bake_duration_s.max(0.1);
        let frames = world.bake(dur);
        self.motion = Some(world);
        self.motion_duration_s = dur;
        self.depsgraph.mark_pose_dirty();
        self.datablocks.invalidate_frames();
        Ok(frames)
    }

    /// Evaluates a Material-Lang JSON document into `material::lang::MaterialSystem`
    /// and invalidates ONLY Material Core baked datablocks (leaving Geometry, UV, Rig, and Pose clean).
    pub fn set_material_doc(&mut self, material_json: &str) -> Result<(), String> {
        let mut sys = MaterialSystem::new();
        let registry = PresetRegistry::builtin();
        eval_material_doc(&mut sys, &registry, material_json)?;
        self.material_system = Some(sys);
        self.baked_materials.clear();
        self.datablocks.clear_materials();
        self.depsgraph.mark_material_dirty();
        Ok(())
    }

    /// Unwraps missing UVs incrementally and bakes Material Core textures ONLY for dirty/uncached
    /// entities via [`SceneDepsgraph`] + [`DatablockStore`], applying active `self.face_look`
    /// overrides from `StylePack::face_style` when present.
    pub fn bake_materials(&mut self) -> Result<usize, String> {
        if self.material_system.is_none() {
            return Ok(0);
        }
        self.unwrap_missing_uvs()?;
        let registry = PresetRegistry::builtin();
        let mat_rev = self.depsgraph.revisions().mat_rev;
        let style_hash = self.compute_style_bake_hash();
        let ids = self.build_order.clone();

        for id in &ids {
            let Some(ent) = self.entities.get(id).cloned() else {
                continue;
            };
            let poly = self.effective_poly_part(&ent.id)?;
            let geom_hash = mesh_deterministic_hash(&poly);
            let key = MaterialDatablockKey {
                entity_id: ent.id.clone(),
                geom_hash,
                mat_rev,
                style_hash,
            };

            if !self.depsgraph.needs_material_bake(&ent.id, geom_hash) {
                if let Some(cached) = self.datablocks.get_material(&key) {
                    self.depsgraph.record_material_hit();
                    if !self.baked_materials.contains_key(&ent.id) {
                        self.baked_materials.insert(
                            ent.id.clone(),
                            (cached.maps.clone(), cached.toon_override),
                        );
                    }
                    continue;
                }
            }

            let Some(ref mat_sys) = self.material_system else {
                break;
            };
            let face_look = self.face_look.as_ref();
            let base_rgba = poly
                .faces
                .first()
                .and_then(|f| poly.materials.get(f.mat_id as usize))
                .map(|m| m.color)
                .unwrap_or([0.8, 0.8, 0.8, 1.0]);
            self.depsgraph.record_material_miss();
            if let Some((maps, toon_override)) = bake_part_with_material_system_ext(
                &ent.id,
                ent.rig_group.as_deref(),
                &poly,
                base_rgba,
                mat_sys,
                &registry,
                face_look,
            )? {
                self.datablocks.insert_material(
                    key,
                    Arc::new(BakedMaterialDatablock {
                        maps: maps.clone(),
                        toon_override,
                    }),
                );
                self.baked_materials
                    .insert(ent.id.clone(), (maps, toon_override));
            } else {
                self.baked_materials.remove(&ent.id);
            }
            self.depsgraph.mark_part_material_clean(&ent.id, geom_hash);
        }

        self.baked_materials
            .retain(|k, _| self.entities.contains_key(k));
        Ok(self.baked_materials.len())
    }

    /// Evaluates Motion at `time_s`, applies bone transforms to a transient copy of `RigSystem`,
    /// runs single-pass `rig.evaluate()`, and builds DQS-deformed `MeshData` for every bound part,
    /// returning a shared `Arc<EvaluatedSceneFrame>` cached in [`DatablockStore`].
    pub fn evaluate_at_shared(&self, time_s: f32) -> Result<Arc<EvaluatedSceneFrame>, String> {
        let clamped_t = time_s.max(0.0);
        let frame_key = EvaluatedFrameKey {
            pose_rev: self.depsgraph.revisions().pose_rev,
            time_us: (clamped_t * 1_000_000.0).round() as i64,
            state_hash: self.compute_frame_state_hash(),
        };
        if let Some(cached) = self.datablocks.get_frame(&frame_key) {
            self.depsgraph.record_pose_hit();
            return Ok(cached);
        }
        self.depsgraph.record_pose_miss();
        let frame = self.evaluate_at_uncached(time_s)?;
        let shared = Arc::new(frame);
        self.datablocks.insert_frame(frame_key, Arc::clone(&shared));
        Ok(shared)
    }

    /// Evaluates Motion at `time_s`, returning an owned [`EvaluatedSceneFrame`] backed by the
    /// incremental [`DatablockStore`] cache.
    pub fn evaluate_at(&self, time_s: f32) -> Result<EvaluatedSceneFrame, String> {
        self.evaluate_at_shared(time_s).map(|arc| (*arc).clone())
    }

    fn evaluate_at_uncached(&self, time_s: f32) -> Result<EvaluatedSceneFrame, String> {
        let mut motion_applied_bones = Vec::new();
        let mut working_rig = self.rig.clone();

        if let (Some(ref world), Some(ref mut rig)) = (&self.motion, &mut working_rig) {
            if let Some(snap) = world.sample_interpolated(time_s.max(0.0)) {
                let pose_map = SimulationWorld::snapshot_to_pose_map(&snap);
                motion_applied_bones = rig.apply_bone_poses(&pose_map);
            }
        }

        // Apply editable per-bone keyframe overrides (`MVC §2.7`) smoothly on top of SimulationWorld.
        if let Some(ref mut rig) = working_rig {
            let kf_overrides = self.sample_bone_keyframe_overrides(time_s.max(0.0));
            for (bname, (pos_off, rot_q)) in kf_overrides {
                if let Some(b) = rig.skeleton.bones.get_mut(&bname) {
                    b.local_pos += pos_off;
                    b.local_rot = (b.local_rot * rot_q).normalize();
                    if !motion_applied_bones.iter().any(|x| x == &bname) {
                        motion_applied_bones.push(bname);
                    }
                }
            }
        }

        // Consume authoritative JoltPhysics outputs (ragdoll + ground/character controller)
        // directly into the transient working rig so evaluated poses & rendered meshes reflect physics.
        if let Some(ref mut rig) = working_rig {
            let ragdoll_active = if let (Some(ref ragdoll), Some(ref jw)) =
                (&self.jolt_ragdoll, &self.jolt_world)
            {
                let rag_poses = ragdoll.to_pose_map(jw);
                // Convert Y-up Jolt deltas -> Forma Z-up (`+X -> +X`, `+Y -> +Z`, `+Z -> -Y`)
                let c_y2z = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
                let c_inv = c_y2z.inverse();
                let root_delta_yup = rag_poses
                    .get("pelvis")
                    .or_else(|| rag_poses.get("root"))
                    .map(|(dp, _)| *dp)
                    .unwrap_or(Vec3::ZERO);
                let root_delta_zup = Vec3::new(root_delta_yup.x, -root_delta_yup.z, root_delta_yup.y);
                let root_name = if rig.skeleton.bones.contains_key("root") {
                    Some("root".to_string())
                } else {
                    rig.skeleton
                        .bones
                        .iter()
                        .find(|(_, b)| b.parent.is_none())
                        .map(|(k, _)| k.clone())
                };
                if let Some(rname) = root_name {
                    if let Some(rb) = rig.skeleton.bones.get_mut(&rname) {
                        rb.local_pos += root_delta_zup;
                    }
                }
                for (bone_name, (_pos_yup, rot_yup)) in rag_poses {
                    if let Some(b) = rig.skeleton.bones.get_mut(&bone_name) {
                        let rest_q = self
                            .jolt_ragdoll_rest_rots
                            .get(&bone_name)
                            .copied()
                            .unwrap_or(glam::Quat::IDENTITY);
                        let delta_yup = (rot_yup * rest_q.inverse()).normalize();
                        let delta_zup = (c_y2z * delta_yup * c_inv).normalize();
                        b.local_rot = delta_zup;
                    }
                }
                true
            } else {
                false
            };
            if !ragdoll_active {
                if let Some(ref ch) = self.jolt_character {
                let prelim_poses = rig.evaluate()?;
                // Lowest foot/bone point in Forma Z-up space
                let mut lowest_z = f32::INFINITY;
                for (bname, wp) in &prelim_poses {
                    if bname.starts_with("foot") || bname.starts_with("shin") {
                        lowest_z = lowest_z.min(wp.world_head.z).min(wp.world_tail.z);
                    }
                }
                if !lowest_z.is_finite() {
                    for wp in prelim_poses.values() {
                        lowest_z = lowest_z.min(wp.world_head.z).min(wp.world_tail.z);
                    }
                }
                let root_name = if rig.skeleton.bones.contains_key("root") {
                    Some("root".to_string())
                } else {
                    rig.skeleton
                        .bones
                        .iter()
                        .find(|(_, b)| b.parent.is_none())
                        .map(|(k, _)| k.clone())
                };
                if let Some(rname) = root_name {
                    if let Some(root_bone) = rig.skeleton.bones.get_mut(&rname) {
                        // Authoritative Jolt ground plane height & horizontal displacement -> Forma Z-up.
                        // Always enforce anti-penetration / elevated floor lift (`dz > 0`); only pull
                        // downward (`dz < 0`) when the Jolt floor itself is lowered below rest and landed,
                        // so normal swing/jump foot lift above y=0 is never snapped down.
                        let target_foot_z = ch.foot_y();
                        let jolt_dx = ch.position.x - self.jolt_origin_xz[0];
                        let jolt_dy = -(ch.position.z - self.jolt_origin_xz[1]);
                        if lowest_z.is_finite() {
                            let dz = target_foot_z - lowest_z;
                            if let Some(gy) = self.jolt_ground_y {
                                if dz > 1e-4 {
                                    root_bone.local_pos.z += dz;
                                } else if dz < -1e-4
                                    && gy < -1e-3
                                    && ch.ground_state == GroundState::OnGround
                                {
                                    root_bone.local_pos.z += dz;
                                }
                            }
                        }
                        if jolt_dx.abs() > 1e-4 || jolt_dy.abs() > 1e-4 {
                            root_bone.local_pos.x += jolt_dx;
                            root_bone.local_pos.y += jolt_dy;
                        }
                    }
                }
            }
            }
        }

        if let Some(ref mut rig) = working_rig {
            let bone_rots: BTreeMap<String, glam::Quat> = rig
                .skeleton
                .bones
                .iter()
                .map(|(k, b)| (k.clone(), b.local_rot))
                .collect();
            let rms_opt = self.sample_lipsync_rms(time_s.max(0.0));
            let viseme_opt = self
                .sample_viseme_at(time_s.max(0.0))
                .map(|(p, w)| (p.to_string(), w));
            for bank in rig.shape_keys.values_mut() {
                bank.evaluate_pose_drivers(&bone_rots);
                if let Some((ref ph, w)) = viseme_opt {
                    bank.apply_viseme_weights(ph, w, 0.0, 0.0);
                } else if let Some(rms) = rms_opt {
                    bank.apply_lipsync_rms(rms, self.lipsync_smile_bias);
                }
            }
        }

        let poses = if let Some(ref rig) = working_rig {
            rig.evaluate()?
        } else {
            BTreeMap::new()
        };

        let mut parts = BTreeMap::new();
        for id in &self.build_order {
            let Some(ent) = self.entities.get(id) else {
                continue;
            };
            let poly = self.effective_poly_part(&ent.id)?;
            let active_bank = working_rig
                .as_ref()
                .and_then(|r| r.shape_keys.get(&ent.forma_part))
                .filter(|b| b.targets.values().any(|t| t.weight.clamp(0.0, 1.0) > 1e-6));
            let morphed_poly_opt: Option<PolyMesh> = active_bank.map(|bank| {
                let mut cloned = (*poly).clone();
                let mut pos_buf: Vec<[f32; 3]> = cloned
                    .verts
                    .iter()
                    .map(|v| [v.x as f32, v.y as f32, v.z as f32])
                    .collect();
                bank.apply_in_place(&mut pos_buf);
                for (v, np) in cloned.verts.iter_mut().zip(pos_buf.into_iter()) {
                    v.x = np[0] as f64;
                    v.y = np[1] as f64;
                    v.z = np[2] as f64;
                }
                cloned
            });
            let eval_poly: &PolyMesh = morphed_poly_opt.as_ref().unwrap_or(poly.as_ref());

            let (mut base_color, mut metallic, mut roughness, mut emissive) = eval_poly
                .faces
                .first()
                .and_then(|f| eval_poly.materials.get(f.mat_id as usize))
                .or_else(|| eval_poly.materials.first())
                .map(|m| (m.color, m.metallic, m.roughness, m.emissive))
                .unwrap_or(([0.78, 0.78, 0.80, 1.0], 0.05, 0.55, [0.0; 3]));
            if !self.material_keyframes.is_empty() {
                if let Some(m) = self.sample_material_param(&ent.id, "metallic", time_s) {
                    metallic = m.clamp(0.0, 1.0);
                }
                if let Some(r) = self.sample_material_param(&ent.id, "roughness", time_s) {
                    roughness = r.clamp(0.04, 1.0);
                }
                if let Some(em) = self.sample_material_param(&ent.id, "emissive", time_s) {
                    let s = em.max(0.0);
                    emissive = [
                        base_color[0] * s,
                        base_color[1] * s,
                        base_color[2] * s,
                    ];
                }
                if let Some(r) = self.sample_material_param(&ent.id, "base_r", time_s) {
                    base_color[0] = r.clamp(0.0, 1.0);
                }
                if let Some(g) = self.sample_material_param(&ent.id, "base_g", time_s) {
                    base_color[1] = g.clamp(0.0, 1.0);
                }
                if let Some(b) = self.sample_material_param(&ent.id, "base_b", time_s) {
                    base_color[2] = b.clamp(0.0, 1.0);
                }
            }

            let mesh_data = if let Some(sb) = self.active_cloths.get(&ent.id) {
                let simulated = sb.to_forma_mesh(eval_poly);
                poly_mesh_to_mesh_data(&simulated)
            } else if let Some(ref rig) = working_rig {
                if rig.bindings.contains_key(&ent.forma_part) {
                    build_skinned_mesh_data_with_poses(eval_poly, rig, &poses, &ent.forma_part, true)?
                } else if morphed_poly_opt.is_some() {
                    poly_mesh_to_mesh_data(eval_poly)
                } else {
                    let geom_hash = mesh_deterministic_hash(eval_poly);
                    let (cached_mesh, hit) = self.datablocks.get_or_build_rest_mesh(
                        &ent.id,
                        geom_hash,
                        || poly_mesh_to_mesh_data(eval_poly),
                    );
                    if hit {
                        self.depsgraph.record_mesh_view_hit();
                    } else {
                        self.depsgraph.record_mesh_view_miss();
                    }
                    (*cached_mesh).clone()
                }
            } else if morphed_poly_opt.is_some() {
                poly_mesh_to_mesh_data(eval_poly)
            } else {
                let geom_hash = mesh_deterministic_hash(eval_poly);
                let (cached_mesh, hit) = self.datablocks.get_or_build_rest_mesh(
                    &ent.id,
                    geom_hash,
                    || poly_mesh_to_mesh_data(eval_poly),
                );
                if hit {
                    self.depsgraph.record_mesh_view_hit();
                } else {
                    self.depsgraph.record_mesh_view_miss();
                }
                (*cached_mesh).clone()
            };

            parts.insert(
                ent.id.clone(),
                EvaluatedPartGeometry {
                    entity_id: ent.id.clone(),
                    mesh_data,
                    base_color,
                    metallic,
                    roughness,
                    emissive,
                },
            );
        }

        Ok(EvaluatedSceneFrame {
            time_s,
            poses,
            motion_applied_bones,
            parts,
        })
    }

    /// Exports the scene as glTF 2.0 `.glb` bytes, embedding baked Material Core PBR textures
    /// (`albedo`, `orm`, `normal`, `emissive`) AND sampled keyframe animation tracks from `SimulationWorld`.
    pub fn export_glb_bytes(&self) -> Result<Vec<u8>, String> {
        if let Some(ref rig) = self.rig {
            if !rig.bindings.is_empty() {
                let meshes = self.collect_poly_meshes()?;
                let baked_only: BTreeMap<String, BakedMaterialMaps> = self
                    .baked_materials
                    .iter()
                    .map(|(k, (maps, _))| (k.clone(), maps.clone()))
                    .collect();
                let baked_ref = (!baked_only.is_empty()).then_some(&baked_only);

                // Sample SimulationWorld animation tracks at ~15Hz (max 90 keyframes) in glTF Y-up space.
                let clip_opt = self.motion.as_ref().and_then(|world| {
                    let dur = self.motion_duration_s.max(0.1);
                    let n_keys = ((dur * 15.0).ceil() as usize).clamp(3, 90);
                    let mut times = Vec::with_capacity(n_keys);
                    for i in 0..n_keys {
                        times.push(dur * (i as f32) / ((n_keys - 1) as f32));
                    }
                    let c_z2y = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                    let c_inv = c_z2y.inverse();
                    let head_yup = |id: &str| -> Vec3 {
                        let h = rig.skeleton.bones[id].head;
                        Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                            h.x as f64, h.y as f64, h.z as f64,
                        )))
                    };

                    let mut bone_rotations: BTreeMap<String, Vec<[f32; 4]>> = BTreeMap::new();
                    let mut bone_translations: BTreeMap<String, Vec<[f32; 3]>> = BTreeMap::new();
                    let bone_names: Vec<String> = rig.skeleton.bones.keys().cloned().collect();

                    for &t in &times {
                        let mut pose_map = world
                            .sample_interpolated(t)
                            .map(|snap| SimulationWorld::snapshot_to_pose_map(&snap))
                            .unwrap_or_default();
                        let kf_ov = self.sample_bone_keyframe_overrides(t);
                        for (bn, (dp, dq)) in kf_ov {
                            let entry = pose_map
                                .entry(bn)
                                .or_insert((Vec3::ZERO, glam::Quat::IDENTITY));
                            entry.0 += dp;
                            entry.1 = (entry.1 * dq).normalize();
                        }
                        for bname in &bone_names {
                            let Some((pos_z, rot_z)) = pose_map.get(bname) else {
                                continue;
                            };
                            let q_yup = (c_z2y * rot_z.normalize() * c_inv).normalize();
                            bone_rotations
                                .entry(bname.clone())
                                .or_default()
                                .push([q_yup.x, q_yup.y, q_yup.z, q_yup.w]);

                            let bone = &rig.skeleton.bones[bname];
                            let rest_local = if let Some(ref pid) = bone.parent {
                                head_yup(bname) - head_yup(pid)
                            } else {
                                head_yup(bname)
                            };
                            let d_yup = Vec3::from_array(z_up_to_y_up(geometry::core::math::Vec3::new(
                                pos_z.x as f64,
                                pos_z.y as f64,
                                pos_z.z as f64,
                            )));
                            let final_t = rest_local + d_yup;
                            bone_translations
                                .entry(bname.clone())
                                .or_default()
                                .push(final_t.to_array());
                        }
                    }

                    bone_rotations.retain(|_, v| v.len() == times.len());
                    bone_translations.retain(|_, v| v.len() == times.len());
                    if bone_rotations.is_empty() && bone_translations.is_empty() {
                        None
                    } else {
                        Some(RigGlbAnimationClip {
                            name: format!("{}_action", self.object_id),
                            times,
                            bone_rotations,
                            bone_translations,
                        })
                    }
                });

                return export_arbitrary_rig_glb_with_materials_and_animation(
                    &meshes,
                    rig,
                    baked_ref,
                    clip_opt.as_ref(),
                );
            }
        }
        self.session.export_scene_glb_bytes()
    }

    /// Exports the evaluated deformed scene at `time_s` as glTF 2.0 `.glb` bytes with embedded
    /// Material Core PBR textures for offline backends (`JolteonCpu`) and posed exports.
    pub fn export_evaluated_frame_glb_bytes(&self, time_s: f32) -> Result<Vec<u8>, String> {
        let frame = self.evaluate_at(time_s)?;
        let mut glb_parts: Vec<EvaluatedGlbPart<'_>> = Vec::with_capacity(self.build_order.len());
        for id in &self.build_order {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let baked_maps = self.baked_materials.get(id).map(|(m, _)| m);
            glb_parts.push(EvaluatedGlbPart {
                name: id.clone(),
                mesh: &part.mesh_data,
                base_color: part.base_color,
                metallic: part.metallic,
                roughness: part.roughness,
                emissive: part.emissive,
                baked_maps,
            });
        }
        export_evaluated_parts_glb_bytes(&glb_parts)
    }

    /// Renders the scene at `time_s` using the selected [`RenderBackend`] (`AetheriaWgpu` or `JolteonCpu`),
    /// applying [`UnifiedScene::compositor`] if configured.
    pub fn render_frame_with_backend(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        let (frame, mut rgba, summary) = self.render_frame_with_backend_raw(
            backend,
            renderer,
            width,
            height,
            camera,
            time_s,
            clear_color,
            light_dir,
        )?;
        if let Some(ref comp) = self.compositor {
            comp.apply_rgba8(width, height, &mut rgba)?;
        }
        Ok((frame, rgba, summary))
    }

    /// Raw pre-compositor frame render used by `video_export` so multi-shot cross-dissolves
    /// are composited once on the final mixed RGBA frame.
    pub fn render_frame_with_backend_raw(
        &self,
        backend: RenderBackend,
        renderer: Option<&mut RigRenderer>,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>, Option<String>), String> {
        match backend {
            RenderBackend::AetheriaWgpu => {
                let r = renderer.ok_or_else(|| {
                    "[CHECK] render_frame_with_backend: AetheriaWgpu requires RigRenderer".to_string()
                })?;
                let (frame, rgba) =
                    self.render_frame_rgba(r, width, height, camera, time_s, clear_color, light_dir)?;
                Ok((frame, rgba, None))
            }
            RenderBackend::JolteonCpu { path_traced, spp } => {
                let frame = self.evaluate_at(time_s)?;
                let direct_parts: Vec<DirectJolteonPart<'_>> = self
                    .build_order
                    .iter()
                    .filter_map(|id| {
                        let part = frame.parts.get(id)?;
                        let baked_maps = self.baked_materials.get(id).map(|(maps, _)| maps);
                        Some(DirectJolteonPart {
                            name: id.as_str(),
                            mesh: &part.mesh_data,
                            base_color: part.base_color,
                            metallic: part.metallic,
                            roughness: part.roughness,
                            emissive: part.emissive,
                            baked_maps,
                        })
                    })
                    .collect();
                let transparent_bg = clear_color[3] < 0.5;
                let out = render_parts_direct_offline_cpu(
                    &direct_parts,
                    width,
                    height,
                    path_traced,
                    spp,
                    Some(camera),
                    transparent_bg,
                )?;
                if out.audit.nan_count > 0 {
                    return Err(format!(
                        "[CHECK] JolteonCpu render produced {} NaN pixels",
                        out.audit.nan_count
                    ));
                }
                Ok((frame, out.rgba8, Some(out.summary)))
            }
        }
    }

    /// Evaluates at `time_s`, uploads deformed `MeshData` + baked Material Core textures to `RigRenderer`,
    /// and renders an RGBA8 frame (`width * height * 4`).
    pub fn render_frame_rgba(
        &self,
        renderer: &mut RigRenderer,
        width: u32,
        height: u32,
        camera: &Camera3D,
        time_s: f32,
        clear_color: [f32; 4],
        light_dir: Vec3,
    ) -> Result<(EvaluatedSceneFrame, Vec<u8>), String> {
        let frame = self.evaluate_at(time_s)?;
        let mut items = Vec::with_capacity(self.build_order.len());

        let head_fwd_yup = frame
            .poses
            .get("head")
            .map(|p| {
                let fz = (p.world_rot * Vec3::NEG_Y).normalize_or_zero();
                let fy = Vec3::new(fz.x, fz.z, -fz.y).normalize_or_zero();
                if fy.length_squared() > 0.5 {
                    [fy.x, fy.y, fy.z, 1.0]
                } else {
                    [0.0, 0.0, 1.0, 1.0]
                }
            })
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);

        for (idx, id) in self.build_order.iter().enumerate() {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let base_key = 900_000u64 + (idx as u64) * 16;
            renderer.upload_mesh(base_key, &part.mesh_data);

            let (
                texture_key,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                item_color,
                toon_ov_opt,
            ) = if let Some((maps, toon_ov)) = self.baked_materials.get(id) {
                let a_key = base_key + 1;
                let n_key = base_key + 2;
                let o_key = base_key + 3;
                renderer.upload_rgba_texture_with_space(
                    a_key,
                    maps.albedo.width,
                    maps.albedo.height,
                    &maps.albedo.pixels,
                    TextureColorSpace::Srgb,
                );
                renderer.upload_rgba_texture_with_space(
                    n_key,
                    maps.normal.width,
                    maps.normal.height,
                    &maps.normal.pixels,
                    TextureColorSpace::Normal,
                );
                renderer.upload_rgba_texture_with_space(
                    o_key,
                    maps.orm.width,
                    maps.orm.height,
                    &maps.orm.pixels,
                    TextureColorSpace::Linear,
                );
                let e_key = if let Some(ref em) = maps.emissive {
                    let ek = base_key + 4;
                    renderer.upload_rgba_texture_with_space(
                        ek,
                        em.width,
                        em.height,
                        &em.pixels,
                        TextureColorSpace::Srgb,
                    );
                    Some(ek)
                } else {
                    None
                };
                (
                    Some(a_key),
                    Some(n_key),
                    Some(o_key),
                    e_key,
                    [1.0, 1.0, 1.0, 1.0],
                    *toon_ov,
                )
            } else {
                let srgb = [
                    part.base_color[0].clamp(0.0, 1.0),
                    part.base_color[1].clamp(0.0, 1.0),
                    part.base_color[2].clamp(0.0, 1.0),
                    part.base_color[3].clamp(0.0, 1.0),
                ];
                (None, None, None, None, srgb, None)
            };

            let st = &self.visual_style;
            let (surface_mode, mtoon_params, rim_strength, normal_scale, double_sided) =
                if let Some(tov) = toon_ov_opt {
                    let sm = match tov.surface_mode {
                        Some(material::SurfaceShaderMode::FaceSdf) => 1u8,
                        Some(material::SurfaceShaderMode::AnisotropicStrand) => 2u8,
                        _ => 0u8,
                    };
                    let n_sc = if sm == 1 {
                        (st.normal_scale * 0.5).min(0.06)
                    } else {
                        st.normal_scale
                    };
                    (
                        sm,
                        [
                            tov.shade_shift.unwrap_or(st.shade_shift),
                            tov.shade_toony.unwrap_or(st.shade_toony),
                            0.0,
                            1.0,
                        ],
                        tov.rim_strength.unwrap_or(st.rim_strength),
                        n_sc,
                        id == "cloak",
                    )
                } else {
                    (
                        0u8,
                        [st.shade_shift, st.shade_toony, 0.0, 1.0],
                        st.rim_strength,
                        st.normal_scale,
                        id == "cloak",
                    )
                };

            let st_tint = st.shadow_tint;
            items.push(DrawItem {
                mesh_key: base_key,
                model: Mat4::IDENTITY,
                base_color: item_color,
                shadow_color: [
                    item_color[0] * st_tint[0],
                    item_color[1] * st_tint[1],
                    item_color[2] * st_tint[2],
                    1.0,
                ],
                outline_color: st.outline_color,
                outline_width: if surface_mode == 1 {
                    st.outline_width * 0.78
                } else {
                    st.outline_width
                },
                rim_strength,
                texture_key,
                kind: DrawKind::MToon,
                mtoon_params,
                object_id: (idx + 1) as u32,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                normal_scale,
                ao_strength: 0.85,
                surface_mode,
                double_sided,
                pbr_factors: [part.roughness, part.metallic, 0.0, 1.0],
                emissive_factor: part.emissive,
                head_forward: head_fwd_yup,
                ..DrawItem::default()
            });
        }

        if !self.emitter_specs.is_empty() {
            const PARTICLE_MESH_KEY: u64 = 999_900;
            let sphere_poly = geometry::core::primitives::make_sphere(1.0, 8, 6, 1);
            let p_mesh = poly_mesh_to_mesh_data(&sphere_poly);
            renderer.upload_mesh(PARTICLE_MESH_KEY, &p_mesh);
            let dur = self.motion_duration_s.max(2.0);
            for (_, origin, spec, intensity) in &self.emitter_specs {
                if let Ok(instances) = motion::extract_particle_render_instances(
                    spec,
                    Vec3::from_array(*origin),
                    time_s.max(0.0),
                    dur,
                    *intensity,
                    None,
                ) {
                    for inst in instances {
                        let c = inst.color;
                        items.push(DrawItem {
                            mesh_key: PARTICLE_MESH_KEY,
                            model: Mat4::from_cols_array_2d(&inst.transform),
                            base_color: c,
                            shadow_color: c,
                            outline_width: 0.0,
                            rim_strength: 0.0,
                            kind: DrawKind::ToonNoOutline,
                            emissive_factor: [c[0] * 0.35, c[1] * 0.35, c[2] * 0.35],
                            ..DrawItem::default()
                        });
                    }
                }
            }
        }

        if let Some(rp) = self.render_profile {
            renderer.set_render_profile(rp);
        }
        if self.npr_v3_settings.is_some() {
            renderer.set_npr_v3_settings(self.npr_v3_settings.clone());
        }
        let rgba = renderer.render_frame_rgba(
            width,
            height,
            clear_color,
            light_dir,
            camera,
            &items,
        )?;
        Ok((frame, rgba))
    }

    /// Renders this animated 3D `UnifiedScene` across `0..duration_s` at `fps` directly into an
    /// H.264 MP4 file via `aetheria-render` (`wgpu`) or `jolteon-cpu`, muxing optional generic
    /// audio/SFX tracks natively through FFmpeg (zero HTML/JS or browser CDP).
    pub fn render_video_mp4(
        &mut self,
        renderer: Option<&mut RigRenderer>,
        req: &crate::video_export::UnifiedVideoRenderRequest,
    ) -> Result<crate::video_export::UnifiedVideoRenderResult, String> {
        crate::video_export::render_unified_scene_to_mp4(self, renderer, req)
    }
}
