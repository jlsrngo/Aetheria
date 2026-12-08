//! Unified Scene Representation & Cross-Kernel Orchestration (`UnifiedScene`).
//!
//! Data contract connecting all specialized kernels without creating any duplicate kernel:
//!   Construction IR (`universal_construction`)
//!     -> Forma (`forma_lang::session::FormaSession` / `forma_core::PolyMesh`)
//!     -> Rig (`rig_core::RigSystem` / `rig_lang`)
//!     -> Motion (`motion_core::SimulationWorld` / `motion_lang`)
//!     -> Material Core (`material_lang::MaterialSystem` / `material_core::BakedMaterialMaps`)
//!     -> Render (`aetheria_render::renderer::RigRenderer` / `rig_core_bridge`).

use crate::studio::forma_texture_painter::bake_part_with_material_system_ext;
use crate::studio::universal_construction::{
    plan_and_build_session, ComponentNode, ConditioningStage, ConstructionBuildResult,
    ConstructionIr, GeometryIntent, LoftSectionSpec, MaterialSpec, ModifierOp, PrimitiveKind,
    SpatialRelation,
};
use aetheria_render::camera::Camera3D;
use aetheria_render::jolteon_bridge::render_glb_bytes_offline_cpu_with_camera_and_bg;
use aetheria_render::mesh::MeshData;
use aetheria_render::parametric::forma_bridge::{poly_mesh_to_mesh_data, z_up_to_y_up};
use aetheria_render::parametric::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, ConditioningOp, ConditioningProvenance,
};
use aetheria_render::renderer::{
    DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace,
};
use aetheria_render::schema::NprV3Settings;
use aetheria_render::world_catalog::{resolve_style_pack, StylePackSpec};
use aetheria_render::FaceLook;
use aetheria_render::rig_core_bridge::{
    build_skinned_mesh_data_with_poses, export_arbitrary_rig_glb_with_materials_and_animation,
    export_evaluated_parts_glb_bytes, EvaluatedGlbPart, RigGlbAnimationClip,
};
use forma_core::PolyMesh;
use forma_lang::session::FormaSession;
use glam::{Mat4, Vec3};
use material_core::{BakedMaterialMaps, PresetRegistry, ToonOverride};
use material_lang::{eval_material_doc, MaterialSystem};
use motion_core::{
    BodyCreationSettings, GroundState, JoltCharacterVirtual, JoltPhysicsSystem, JoltRagdoll,
    PhysicsAdapter, SimulationWorld, XpbdSoftBody, XpbdSoftBodyConfig, XpbdSphereCollider,
};
use motion_lang::eval_motion_json;
use rig_core::{
    bind_forma_mesh_auto, bind_forma_mesh_rigid, BoneWorldPose, RigHygieneReport, RigSystem,
};
use rig_lang::{eval_rig_script_with_meshes, RigObservation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

/// High-level semantic character action verbs compiled into Motion Core timelines (MVC §2.3 & §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterActionKind {
    Idle,
    Walk,
    Run,
    Turn,
    LookAt,
    LookAround,
    RaiseHand,
    Bend,
    Squat,
    Stop,
}

/// One timed action segment in a [`CharacterActionSequence`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterActionStep {
    pub action: CharacterActionKind,
    pub start: f32,
    pub end: f32,
    #[serde(default)]
    pub direction: Option<[f32; 3]>,
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default, alias = "target_direction")]
    pub target_direction: Option<[f32; 3]>,
}

/// Declarative AI/Studio character motion sequence compiled into authoritative `SimulationWorld`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterActionSequence {
    pub actor: String,
    pub duration: f32,
    pub sequence: Vec<CharacterActionStep>,
}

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

        Ok(Self {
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
        })
    }

    /// Builds a [`UnifiedScene`] directly from a Forma-Pipe script (used by the thin
    /// `compositional_kernel` adapter so all 3D evaluation passes through one authoritative runtime).
    pub fn from_forma_script(
        object_id: &str,
        forma_script: Option<&str>,
    ) -> Result<Self, String> {
        let mut session = FormaSession::new();
        if let Some(script) = forma_script.map(str::trim).filter(|s| !s.is_empty()) {
            let _obs = session.eval_script(forma_lang::Dialect::Pipe, script, false)?;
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
        })
    }

    /// Typed adapter consuming `motion_orchestrator::OrchestratedMotionOutput` into this
    /// authoritative [`UnifiedScene`] so orchestrated 3D motion never runs a second pose authority.
    pub fn apply_orchestrated_motion(
        &mut self,
        orchestrated: &crate::studio::motion_orchestrator::OrchestratedMotionOutput,
        bake_duration_s: Option<f32>,
    ) -> Result<usize, String> {
        let raw = serde_json::to_string(&orchestrated.doc)
            .map_err(|e| format!("orchestrated motion serialize error: {e}"))?;
        let dur = bake_duration_s
            .unwrap_or(orchestrated.doc.duration)
            .max(0.2);
        self.set_motion_doc(&raw, dur)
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
        if let Some(ref fs) = pack.face_style {
            self.face_look = Some(fs.to_face_look());
        }
        // Optional material-style lookup in `character_style.json` (explicit reference must exist)
        if let Some(ref ms) = pack.material_style {
            let entry = crate::studio::character_style::resolve_style_entry(Some(ms))?;
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if let Ok(entry) = crate::studio::character_style::resolve_style_entry(Some(&pack.id))
        {
            self.visual_style.background_color = entry.bg;
            if let Some(cloth) = entry.materials.get("cloth") {
                self.visual_style.shade_toony = cloth.toony;
                self.visual_style.shade_shift = cloth.shift;
            }
        } else if pack.stage_preset.as_deref() == Some("studio_putih") {
            self.visual_style.background_color = [0.98, 0.97, 0.95, 1.0];
        }
        Ok(())
    }

    /// Builds a standard 17-part articulated humanoid test/demo fixture (`AT-01..AT-12`)
    /// directly via the single Universal [`ConstructionIr`] -> [`Self::from_universal_scene`] pipeline.
    pub fn build_canonical_humanoid(object_id: &str) -> Result<Self, String> {
        Self::build_canonical_humanoid_with_style(object_id, None, None)
    }

    /// Same Universal 17-part [`ConstructionIr`] fixture with an optional data-driven [`StylePackSpec`].
    pub fn build_canonical_humanoid_with_style(
        object_id: &str,
        style_ref: Option<&str>,
        project_root: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        let resolved_pack = if let Some(sr) = style_ref.map(str::trim).filter(|s| !s.is_empty()) {
            Some(resolve_style_pack(sr, project_root)?)
        } else {
            None
        };
        let total_h = 1.72f64;
        let head_ratio = resolved_pack
            .as_ref()
            .and_then(|p| p.proportions_override.as_ref())
            .and_then(|po| po.head_to_body)
            .map(|r| (r as f64).clamp(3.0, 9.0))
            .unwrap_or(6.8);
        let head_h = (total_h / head_ratio).clamp(0.16, 0.42);
        let body_h = (total_h - head_h).max(0.95);
        let z_hip = body_h * 0.54;
        let z_ankle = 0.08;
        let z_knee = z_ankle + (z_hip - z_ankle) * 0.50;
        let z_waist = z_hip + (body_h - z_hip) * 0.34;
        let z_chest = z_hip + (body_h - z_hip) * 0.66;
        let z_shoulder = z_hip + (body_h - z_hip) * 0.88;
        let z_head_bot = body_h + 0.01;
        let z_head_top = total_h;
        let head_rx = head_h * 0.43;
        let head_ry = head_h * 0.45;

        let ell = |z: f64, rx: f64, ry: f64, cx: f64, cy: f64| LoftSectionSpec::Ellipse {
            z,
            rx,
            ry,
            cx,
            cy,
        };
        let mk_mat = |color: [f64; 3], metallic: f64, roughness: f64, ds: bool| MaterialSpec {
            color,
            metallic,
            roughness,
            alpha: 1.0,
            double_sided: ds,
        };
        let mut materials = BTreeMap::new();
        materials.insert("skin".into(), mk_mat([0.92, 0.74, 0.62], 0.0, 0.68, false));
        materials.insert("eyes".into(), mk_mat([0.14, 0.38, 0.72], 0.05, 0.16, false));
        materials.insert("hair".into(), mk_mat([0.18, 0.14, 0.18], 0.05, 0.46, false));
        materials.insert("shirt".into(), mk_mat([0.24, 0.36, 0.52], 0.02, 0.76, false));
        materials.insert("pants".into(), mk_mat([0.16, 0.22, 0.36], 0.02, 0.78, false));
        materials.insert("shoes".into(), mk_mat([0.30, 0.20, 0.15], 0.04, 0.55, false));
        materials.insert("cloak".into(), mk_mat([0.52, 0.16, 0.20], 0.02, 0.80, true));

        let smooth_organic = || {
            vec![
                ModifierOp::SmoothNormals {
                    angle_deg: 56.0,
                    weighted: true,
                },
                ModifierOp::Condition {
                    stage: ConditioningStage::Fair {
                        lambda: 0.0005,
                        crease_angle_deg: 45.0,
                        preserve_boundary: true,
                    },
                },
            ]
        };
        let mk_comp = |id: &str,
                       role: &str,
                       parent: Option<&str>,
                       geometry: GeometryIntent,
                       modifiers: Vec<ModifierOp>,
                       position: [f64; 3],
                       mat: &str,
                       rig_group: &str| ComponentNode {
            id: id.into(),
            role: role.into(),
            parent: parent.map(ToString::to_string),
            geometry,
            modifiers,
            placement: SpatialRelation::Absolute { position },
            material: Some(mat.into()),
            rig_group: Some(rig_group.into()),
        };

        let leg_loft = |x: f64| GeometryIntent::Loft {
            sections: vec![
                ell(z_ankle, 0.042, 0.044, x, 0.0),
                ell(z_ankle + (z_knee - z_ankle) * 0.5, 0.052, 0.054, x, 0.0),
                ell(z_knee, 0.054, 0.056, x, 0.0),
                ell(z_knee + (z_hip - z_knee) * 0.5, 0.068, 0.070, x, 0.0),
                ell(z_hip + 0.02, 0.074, 0.074, x, 0.0),
            ],
            segments: Some(12),
            thickness: None,
            smooth: Some(true),
        };
        let arm_loft = |x: f64| {
            let z_wrist = z_waist - 0.06;
            let z_elbow = 0.5 * (z_shoulder + z_wrist);
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_wrist, 0.032, 0.032, x, 0.0),
                    ell(z_wrist + (z_elbow - z_wrist) * 0.5, 0.038, 0.038, x, 0.0),
                    ell(z_elbow, 0.042, 0.042, x, 0.0),
                    ell(z_elbow + (z_shoulder - z_elbow) * 0.5, 0.046, 0.046, x, 0.0),
                    ell(z_shoulder, 0.052, 0.050, x, 0.0),
                ],
                segments: Some(12),
                thickness: None,
                smooth: Some(true),
            }
        };

        let eye_z = z_head_bot + head_h * 0.46;
        let eye_x = head_rx * 0.35;
        let eye_y = -head_ry * 0.91;
        let eye_d = (head_rx * 0.16).clamp(0.016, 0.032);
        let z_wrist = z_waist - 0.06;

        let cloak_rows: Vec<Vec<[f64; 3]>> = (0..5)
            .map(|r| {
                let v = r as f64 / 4.0;
                let z = z_shoulder - v * (z_shoulder - z_knee) * 0.85;
                (0..5)
                    .map(|c| {
                        let u = (c as f64 / 4.0) * 2.0 - 1.0;
                        [u * (0.18 + v * 0.08), 0.15 + v * 0.08, z]
                    })
                    .collect()
            })
            .collect();

        let ir = ConstructionIr {
            object_id: object_id.to_string(),
            description: "Universal 17-part articulated humanoid fixture".into(),
            unit: "m".into(),
            overall_bounds: None,
            reference_hints: None,
            materials,
            components: vec![
                mk_comp(
                    "foot_l",
                    "foot",
                    None,
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(0.0, 0.048, 0.095, -0.10, -0.025),
                            ell(0.03, 0.048, 0.095, -0.10, -0.025),
                            ell(z_ankle + 0.01, 0.045, 0.050, -0.10, 0.0),
                        ],
                        segments: Some(12),
                        thickness: None,
                        smooth: Some(true),
                    },
                    vec![],
                    [0.0; 3],
                    "shoes",
                    "foot_l",
                ),
                mk_comp(
                    "foot_r",
                    "foot",
                    None,
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(0.0, 0.048, 0.095, 0.10, -0.025),
                            ell(0.03, 0.048, 0.095, 0.10, -0.025),
                            ell(z_ankle + 0.01, 0.045, 0.050, 0.10, 0.0),
                        ],
                        segments: Some(12),
                        thickness: None,
                        smooth: Some(true),
                    },
                    vec![],
                    [0.0; 3],
                    "shoes",
                    "foot_r",
                ),
                mk_comp("leg_l", "leg", Some("foot_l"), leg_loft(-0.10), vec![], [0.0; 3], "pants", "thigh_l"),
                mk_comp("leg_r", "leg", Some("foot_r"), leg_loft(0.10), vec![], [0.0; 3], "pants", "thigh_r"),
                mk_comp(
                    "pants",
                    "clothing",
                    Some("leg_l"),
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(z_hip - 0.05, 0.155, 0.115, 0.0, 0.0),
                            ell(z_hip + 0.03, 0.160, 0.118, 0.0, 0.0),
                            ell(z_waist, 0.135, 0.100, 0.0, 0.0),
                        ],
                        segments: Some(14),
                        thickness: None,
                        smooth: Some(true),
                    },
                    vec![],
                    [0.0; 3],
                    "pants",
                    "pelvis",
                ),
                mk_comp(
                    "torso",
                    "torso",
                    Some("pants"),
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(z_hip, 0.145, 0.105, 0.0, 0.0),
                            ell(z_waist, 0.125, 0.095, 0.0, 0.0),
                            ell(z_chest, 0.165, 0.115, 0.0, 0.0),
                            ell(z_shoulder, 0.175, 0.105, 0.0, 0.0),
                            ell(body_h, 0.065, 0.065, 0.0, 0.0),
                        ],
                        segments: Some(14),
                        thickness: None,
                        smooth: Some(true),
                    },
                    smooth_organic(),
                    [0.0; 3],
                    "skin",
                    "spine",
                ),
                mk_comp(
                    "shirt",
                    "clothing",
                    Some("torso"),
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(z_waist - 0.02, 0.140, 0.108, 0.0, 0.0),
                            ell(z_chest, 0.178, 0.126, 0.0, 0.0),
                            ell(z_shoulder, 0.184, 0.116, 0.0, 0.0),
                            ell(body_h - 0.02, 0.076, 0.074, 0.0, 0.0),
                        ],
                        segments: Some(14),
                        thickness: None,
                        smooth: Some(true),
                    },
                    smooth_organic(),
                    [0.0; 3],
                    "shirt",
                    "chest",
                ),
                mk_comp("arm_l", "arm", Some("torso"), arm_loft(-0.235), vec![], [0.0; 3], "skin", "arm_l"),
                mk_comp("arm_r", "arm", Some("torso"), arm_loft(0.235), vec![], [0.0; 3], "skin", "arm_r"),
                mk_comp(
                    "hand_l",
                    "hand",
                    Some("arm_l"),
                    GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [0.042, 0.036, 0.065],
                        segments: Some(10),
                    },
                    vec![],
                    [-0.235, 0.0, z_wrist - 0.03],
                    "skin",
                    "arm_l",
                ),
                mk_comp(
                    "hand_r",
                    "hand",
                    Some("arm_r"),
                    GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [0.042, 0.036, 0.065],
                        segments: Some(10),
                    },
                    vec![],
                    [0.235, 0.0, z_wrist - 0.03],
                    "skin",
                    "arm_r",
                ),
                mk_comp(
                    "neck",
                    "neck",
                    Some("torso"),
                    GeometryIntent::TaperedCapsule {
                        r_bottom: head_rx * 0.34,
                        r_top: head_rx * 0.32,
                        length: (z_head_bot + head_h * 0.12 - (z_shoulder - 0.01)).max(0.06),
                        segments: Some(12),
                        hemi_rings: Some(3),
                    },
                    vec![],
                    [0.0, 0.0, z_shoulder - 0.01],
                    "skin",
                    "neck",
                ),
                mk_comp(
                    "head",
                    "head",
                    Some("neck"),
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(z_head_bot, head_rx * 0.32, head_ry * 0.32, 0.0, -head_ry * 0.08),
                            ell(z_head_bot + head_h * 0.22, head_rx * 0.84, head_ry * 0.86, 0.0, -head_ry * 0.04),
                            ell(z_head_bot + head_h * 0.50, head_rx * 0.98, head_ry * 0.98, 0.0, 0.0),
                            ell(z_head_bot + head_h * 0.80, head_rx * 0.84, head_ry * 0.86, 0.0, 0.0),
                            ell(z_head_top, head_rx * 0.24, head_ry * 0.24, 0.0, 0.0),
                        ],
                        segments: Some(16),
                        thickness: None,
                        smooth: Some(true),
                    },
                    smooth_organic(),
                    [0.0; 3],
                    "skin",
                    "head",
                ),
                mk_comp(
                    "eye_l",
                    "eye",
                    Some("head"),
                    GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [eye_d, eye_d * 0.9, eye_d],
                        segments: Some(10),
                    },
                    vec![],
                    [-eye_x, eye_y, eye_z],
                    "eyes",
                    "head",
                ),
                mk_comp(
                    "eye_r",
                    "eye",
                    Some("head"),
                    GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [eye_d, eye_d * 0.9, eye_d],
                        segments: Some(10),
                    },
                    vec![],
                    [eye_x, eye_y, eye_z],
                    "eyes",
                    "head",
                ),
                mk_comp(
                    "hair",
                    "hair",
                    Some("head"),
                    GeometryIntent::Loft {
                        sections: vec![
                            ell(z_head_bot + head_h * 0.30, head_rx * 1.06, head_ry * 0.72, 0.0, head_ry * 0.42),
                            ell(z_head_bot + head_h * 0.65, head_rx * 1.08, head_ry * 0.96, 0.0, head_ry * 0.18),
                            ell(z_head_top + head_h * 0.06, head_rx * 0.58, head_ry * 0.60, 0.0, head_ry * 0.05),
                            ell(z_head_top + head_h * 0.10, head_rx * 0.20, head_ry * 0.20, 0.0, head_ry * 0.03),
                        ],
                        segments: Some(14),
                        thickness: None,
                        smooth: Some(true),
                    },
                    smooth_organic(),
                    [0.0; 3],
                    "hair",
                    "head",
                ),
                mk_comp(
                    "cloak",
                    "cloth",
                    Some("torso"),
                    GeometryIntent::OpenSheet {
                        grid_rows: cloak_rows,
                        wrap_u: Some(false),
                        thickness: Some(0.012),
                    },
                    vec![],
                    [0.0; 3],
                    "cloak",
                    "chest",
                ),
            ],
            constraints: vec![],
        };

        let rig_script = format!(
            r#"
            bone("root", head=(0, 0, 0), tail=(0, 0, {z_hip:.4}))
            bone("pelvis", parent="root", head=(0, 0, {z_hip:.4}), tail=(0, 0, {z_waist:.4}))
            bone("spine", parent="pelvis", head=(0, 0, {z_waist:.4}), tail=(0, 0, {z_chest:.4}))
            bone("chest", parent="spine", head=(0, 0, {z_chest:.4}), tail=(0, 0, {z_shoulder:.4}))
            bone("neck", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(0, 0, {z_head_bot:.4}))
            bone("head", parent="neck", head=(0, 0, {z_head_bot:.4}), tail=(0, 0, {z_head_top:.4}))
            bone("eye_l", parent="head", head=({eye_l_x:.4}, {eye_y:.4}, {eye_z:.4}), tail=({eye_l_x:.4}, {eye_tail_y:.4}, {eye_z:.4}))
            bone("eye_r", parent="head", head=({eye_x:.4}, {eye_y:.4}, {eye_z:.4}), tail=({eye_x:.4}, {eye_tail_y:.4}, {eye_z:.4}))
            bone("jaw", parent="head", head=(0, {jaw_head_y:.4}, {jaw_head_z:.4}), tail=(0, {jaw_tail_y:.4}, {jaw_tail_z:.4}))
            bone("shoulder_l", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(-0.21, 0, {z_shoulder:.4}))
            bone("arm_l", parent="shoulder_l", head=(-0.235, 0, {z_shoulder:.4}), tail=(-0.235, 0, {z_wrist:.4}))
            bone("shoulder_r", parent="chest", head=(0, 0, {z_shoulder:.4}), tail=(0.21, 0, {z_shoulder:.4}))
            bone("arm_r", parent="shoulder_r", head=(0.235, 0, {z_shoulder:.4}), tail=(0.235, 0, {z_wrist:.4}))
            bone("thigh_l", parent="pelvis", head=(-0.10, 0, {z_hip:.4}), tail=(-0.10, 0, {z_knee:.4}))
            bone("shin_l", parent="thigh_l", head=(-0.10, 0, {z_knee:.4}), tail=(-0.10, 0, {z_ankle:.4}))
            bone("foot_l", parent="shin_l", head=(-0.10, 0, {z_ankle:.4}), tail=(-0.10, -0.10, 0.02))
            bone("thigh_r", parent="pelvis", head=(0.10, 0, {z_hip:.4}), tail=(0.10, 0, {z_knee:.4}))
            bone("shin_r", parent="thigh_r", head=(0.10, 0, {z_knee:.4}), tail=(0.10, 0, {z_ankle:.4}))
            bone("foot_r", parent="shin_r", head=(0.10, 0, {z_ankle:.4}), tail=(0.10, -0.10, 0.02))
            bind_gvb("torso", bones=["pelvis", "spine", "chest"], res=14)
            bind_auto("shirt", bones=["pelvis", "spine", "chest"])
            bind_auto("pants", bones=["pelvis", "thigh_l", "thigh_r"])
            bind_auto("leg_l", bones=["thigh_l", "shin_l"])
            bind_auto("leg_r", bones=["thigh_r", "shin_r"])
            bind_rigid("foot_l", "foot_l")
            bind_rigid("foot_r", "foot_r")
            bind_auto("arm_l", bones=["shoulder_l", "arm_l"])
            bind_auto("arm_r", bones=["shoulder_r", "arm_r"])
            bind_rigid("hand_l", "arm_l")
            bind_rigid("hand_r", "arm_r")
            bind_rigid("neck", "neck")
            bind_rigid("head", "head")
            bind_rigid("eye_l", "eye_l")
            bind_rigid("eye_r", "eye_r")
            bind_rigid("hair", "head")
            bind_auto("cloak", bones=["chest", "spine"])
            "#,
            eye_l_x = -eye_x,
            eye_tail_y = eye_y - 0.04,
            jaw_head_y = -head_ry * 0.35,
            jaw_head_z = z_head_bot + head_h * 0.22,
            jaw_tail_y = -head_ry * 0.85,
            jaw_tail_z = z_head_bot + head_h * 0.18,
        );

        let mat_doc = r#"{
            "version": 1,
            "materials": {
                "m_face": { "preset": "anchored_visage_stylized", "params": { "base_color": [0.92, 0.74, 0.62] } },
                "m_skin": { "preset": "matte_subsurface", "params": { "base_color": [0.92, 0.74, 0.62] } },
                "m_eyes": { "preset": "veined_mineral", "params": { "base_color": [0.14, 0.38, 0.72] } },
                "m_hair": { "preset": "anisotropic_fiber", "params": { "base_color": [0.18, 0.14, 0.18] } },
                "m_shirt": { "preset": "woven_bordered", "params": { "base_color": [0.24, 0.36, 0.52] } },
                "m_pants": { "preset": "woven_plain", "params": { "base_color": [0.16, 0.22, 0.36] } },
                "m_shoes": { "preset": "pebbled_hide", "params": { "base_color": [0.30, 0.20, 0.15] } },
                "m_cloak": { "preset": "draped_weave", "params": { "base_color": [0.52, 0.16, 0.20] } }
            },
            "bindings": [
                { "select": { "part": "head" }, "material": "m_face" },
                { "select": { "part": "eye_l" }, "material": "m_eyes" },
                { "select": { "part": "eye_r" }, "material": "m_eyes" },
                { "select": { "part": "neck" }, "material": "m_skin" },
                { "select": { "part": "torso" }, "material": "m_skin" },
                { "select": { "part": "arm_l" }, "material": "m_skin" },
                { "select": { "part": "arm_r" }, "material": "m_skin" },
                { "select": { "part": "hand_l" }, "material": "m_skin" },
                { "select": { "part": "hand_r" }, "material": "m_skin" },
                { "select": { "part": "hair" }, "material": "m_hair" },
                { "select": { "part": "shirt" }, "material": "m_shirt" },
                { "select": { "part": "pants" }, "material": "m_pants" },
                { "select": { "part": "leg_l" }, "material": "m_pants" },
                { "select": { "part": "leg_r" }, "material": "m_pants" },
                { "select": { "part": "foot_l" }, "material": "m_shoes" },
                { "select": { "part": "foot_r" }, "material": "m_shoes" },
                { "select": { "part": "cloak" }, "material": "m_cloak" }
            ]
        }"#;

        Self::from_universal_scene(
            &ir,
            Some(&rig_script),
            Some(mat_doc),
            resolved_pack.as_ref(),
            &[("cloak".to_string(), "chest".to_string())],
            true,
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
                let _ = rig.skeleton.add_bone(rig_core::RigBone::new(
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
                let binding = match rg {
                    "chest" | "torso" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["pelvis".into(), "spine".into(), "chest".into()]),
                        2.0,
                    )?,
                    "pelvis" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["pelvis".into(), "thigh_l".into(), "thigh_r".into()]),
                        2.0,
                    )?,
                    "thigh_l" | "shin_l" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["thigh_l".into(), "shin_l".into()]),
                        2.0,
                    )?,
                    "thigh_r" | "shin_r" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["thigh_r".into(), "shin_r".into()]),
                        2.0,
                    )?,
                    "arm_l" | "shoulder_l" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["shoulder_l".into(), "arm_l".into()]),
                        2.0,
                    )?,
                    "arm_r" | "shoulder_r" => bind_forma_mesh_auto(
                        id,
                        poly,
                        &rig.skeleton,
                        Some(&["shoulder_r".into(), "arm_r".into()]),
                        2.0,
                    )?,
                    other if rig.skeleton.bones.contains_key(other) => {
                        bind_forma_mesh_rigid(id, poly, &rig.skeleton, other)?
                    }
                    _ => bind_forma_mesh_rigid(id, poly, &rig.skeleton, "chest")?,
                };
                rig.bindings.insert(id.clone(), binding);
            }
        } else {
            // Domain-agnostic arbitrary skeletal hierarchy synthesized from entity bounds & parent links.
            let _ = rig.skeleton.add_bone(rig_core::RigBone::new(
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
                let _ = rig.skeleton.add_bone(rig_core::RigBone::new(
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

    /// Deterministic action-verb parser turning a natural-language motion prompt into a
    /// [`CharacterActionSequence`] applicable to any rigged [`UnifiedScene`].
    pub fn parse_action_sequence_from_prompt(prompt: &str, actor: &str) -> CharacterActionSequence {
        let lower = prompt.to_ascii_lowercase();
        let obj_id = if actor.trim().is_empty() {
            "actor".to_string()
        } else {
            actor.trim().to_string()
        };

        fn push_step(
            steps: &mut Vec<CharacterActionStep>,
            t: &mut f32,
            action: CharacterActionKind,
            dur: f32,
            speed: Option<f32>,
            dir: Option<[f32; 3]>,
            tgt: Option<[f32; 3]>,
        ) {
            steps.push(CharacterActionStep {
                action,
                start: *t,
                end: *t + dur,
                direction: dir,
                speed,
                target_direction: tgt,
            });
            *t += dur;
        }
        let mut steps: Vec<CharacterActionStep> = Vec::new();
        let mut t = 0.0f32;

        if lower.contains("run") || lower.contains("sprint") || lower.contains("lari") {
            push_step(&mut steps, &mut t, CharacterActionKind::Run, 1.6, Some(2.0), Some([0.0, -1.0, 0.0]), None);
        } else if lower.contains("walk") || lower.contains("jalan") {
            push_step(&mut steps, &mut t, CharacterActionKind::Walk, 1.8, Some(1.05), Some([0.0, -1.0, 0.0]), None);
        }
        if lower.contains("turn") || lower.contains("putar") {
            push_step(&mut steps, &mut t, CharacterActionKind::Turn, 0.8, None, None, None);
        }
        if lower.contains("squat") || lower.contains("jongkok") {
            push_step(&mut steps, &mut t, CharacterActionKind::Squat, 1.1, None, None, None);
        }
        if lower.contains("bend") || lower.contains("bow") || lower.contains("membungkuk") {
            push_step(&mut steps, &mut t, CharacterActionKind::Bend, 1.0, None, None, None);
        }
        if lower.contains("stop") || lower.contains("berhenti") {
            push_step(&mut steps, &mut t, CharacterActionKind::Stop, 0.5, None, None, None);
        }
        if lower.contains("look around") || lower.contains("menoleh") {
            push_step(&mut steps, &mut t, CharacterActionKind::LookAround, 1.2, None, None, None);
        } else if lower.contains("look") || lower.contains("lihat") {
            push_step(&mut steps, &mut t, CharacterActionKind::LookAt, 0.9, None, None, Some([1.0, 0.1, 0.3]));
        }
        if lower.contains("wave") || lower.contains("waving") || lower.contains("rais") || lower.contains("angkat tangan") || lower.contains("melambai") {
            push_step(&mut steps, &mut t, CharacterActionKind::RaiseHand, 0.9, None, None, None);
        }
        if steps.is_empty() {
            push_step(&mut steps, &mut t, CharacterActionKind::Idle, 0.6, None, None, None);
            push_step(&mut steps, &mut t, CharacterActionKind::Walk, 1.6, Some(1.1), Some([0.0, -1.0, 0.0]), None);
            push_step(&mut steps, &mut t, CharacterActionKind::Stop, 0.5, None, None, None);
            push_step(&mut steps, &mut t, CharacterActionKind::LookAt, 0.7, None, None, Some([1.0, 0.0, 0.25]));
            push_step(&mut steps, &mut t, CharacterActionKind::RaiseHand, 0.6, None, None, None);
        }

        CharacterActionSequence {
            actor: obj_id,
            duration: t.max(1.0),
            sequence: steps,
        }
    }

    /// Compiles a semantic [`CharacterActionSequence`] (`idle`, `walk`, `run`, `turn`, `look_at`,
    /// `look_around`, `raise_hand`, `bend`, `squat`, `stop`) into a canonical `aetheria.universal-motion/v1`
    /// `SimulationWorld` timeline with root motion, contralateral limb swing, smooth blending, and easing.
    pub fn apply_character_action_sequence(
        &mut self,
        seq: &CharacterActionSequence,
    ) -> Result<usize, String> {
        let duration = seq.duration.max(0.2);
        let fps = 30u32;

        let mut timeline: Vec<serde_json::Value> = Vec::new();
        let mut root_pos = Vec3::ZERO;
        let mut op_seq = 0usize;
        let mut phase_tags: Vec<String> = Vec::new();
        let mut record_tag = |tag: &str| {
            if !phase_tags.iter().any(|t| t == tag) {
                phase_tags.push(tag.to_string());
            }
        };

        fn emit_op(
            timeline: &mut Vec<serde_json::Value>,
            op_seq: &mut usize,
            duration: f32,
            prefix: &str,
            target: &str,
            t0: f32,
            t1: f32,
            action_name: &str,
            vec: [f32; 3],
            ease: &str,
        ) {
            let s = t0.clamp(0.0, duration);
            let e = t1.clamp(s + 0.02, duration.max(s + 0.02));
            *op_seq += 1;
            timeline.push(serde_json::json!({
                "id": format!("{}_{}_{}", prefix, target, *op_seq),
                "targetId": target,
                "domain": "object",
                "t": [s, e],
                "ease": ease,
                "action": {
                    "name": action_name,
                    "params": { "vec": vec }
                }
            }));
        }
        macro_rules! push_named_op {
            ($prefix:expr, $target:expr, $t0:expr, $t1:expr, $act:expr, $vec:expr, $ease:expr $(,)?) => {
                emit_op(&mut timeline, &mut op_seq, duration, $prefix, $target, $t0, $t1, $act, $vec, $ease)
            };
        }
        macro_rules! push_op {
            ($target:expr, $t0:expr, $t1:expr, $act:expr, $vec:expr, $ease:expr $(,)?) => {
                emit_op(&mut timeline, &mut op_seq, duration, "act", $target, $t0, $t1, $act, $vec, $ease)
            };
        }

        for act in &seq.sequence {
            let t0 = act.start.clamp(0.0, duration);
            let t1 = act.end.clamp(t0 + 0.05, duration.max(t0 + 0.05));
            let seg_len = (t1 - t0).max(0.05);
            let mid = t0 + seg_len * 0.5;

            match act.action {
                CharacterActionKind::Idle => {
                    push_op!("chest", t0, mid, "rotate", [2.5, 0.0, 0.0], "in_out_sine");
                    push_op!("chest", mid, t1, "rotate", [-2.5, 0.0, 0.0], "in_out_sine");
                    push_op!("neck", t0, mid, "rotate", [-1.5, 0.0, 0.0], "in_out_sine");
                    push_op!("neck", mid, t1, "rotate", [1.5, 0.0, 0.0], "in_out_sine");
                    push_op!("shoulder_l", t0, mid, "rotate", [0.0, 2.0, 0.0], "in_out_sine");
                    push_op!("shoulder_l", mid, t1, "rotate", [0.0, -2.0, 0.0], "in_out_sine");
                    push_op!("shoulder_r", t0, mid, "rotate", [0.0, -2.0, 0.0], "in_out_sine");
                    push_op!("shoulder_r", mid, t1, "rotate", [0.0, 2.0, 0.0], "in_out_sine");
                    // Natural periodic eye blink
                    record_tag("facial_articulation");
                    let blink_t0 = t0 + seg_len * 0.42;
                    let blink_mid = blink_t0 + (seg_len * 0.08).min(0.08);
                    let blink_t1 = blink_mid + (seg_len * 0.08).min(0.08);
                    push_op!("eye_l", blink_t0, blink_mid, "rotate", [18.0, 0.0, 0.0], "in_out_sine");
                    push_op!("eye_l", blink_mid, blink_t1, "rotate", [-18.0, 0.0, 0.0], "in_out_sine");
                    push_op!("eye_r", blink_t0, blink_mid, "rotate", [18.0, 0.0, 0.0], "in_out_sine");
                    push_op!("eye_r", blink_mid, blink_t1, "rotate", [-18.0, 0.0, 0.0], "in_out_sine");
                }
                CharacterActionKind::Walk | CharacterActionKind::Run => {
                    let is_run = matches!(act.action, CharacterActionKind::Run);
                    let spd = act
                        .speed
                        .unwrap_or(if is_run { 2.4 } else { 1.1 })
                        .clamp(0.2, 5.0);
                    let dir = act
                        .direction
                        .map(Vec3::from_array)
                        .unwrap_or(Vec3::Y)
                        .normalize_or_zero();
                    // Anticipation phase: preparatory forward weight lean & subtle knee preload before launch
                    let ant_dur = (seg_len * 0.12).clamp(0.06, 0.18);
                    let ant_end = (t0 + ant_dur).min(t1 - 0.04);
                    if ant_end > t0 + 0.03 {
                        record_tag("anticipation");
                        let lean_deg = if is_run { 10.0 } else { 5.5 };
                        push_named_op!(
                            "anticipation",
                            "chest",
                            t0,
                            ant_end,
                            "rotate",
                            [lean_deg, 0.0, 0.0],
                            "in_out_cubic",
                        );
                        push_named_op!(
                            "follow_through",
                            "chest",
                            (t1 - ant_dur).max(ant_end),
                            t1,
                            "rotate",
                            [-lean_deg, 0.0, 0.0],
                            "out_cubic",
                        );
                        record_tag("follow_through");
                    }
                    let next_pos = root_pos + dir * spd * seg_len;
                    push_op!(
                        "root",
                        t0,
                        t1,
                        "move",
                        [next_pos.x, next_pos.y, next_pos.z],
                        "in_out_cubic",
                    );
                    root_pos = next_pos;

                    let amp = if is_run { 44.0 } else { 28.0 };
                    let knee_amp = if is_run { 62.0 } else { 36.0 };
                    let ankle_amp = if is_run { 22.0 } else { 14.0 };
                    let pelvis_yaw = if is_run { 10.0 } else { 6.0 };
                    let cycles = ((seg_len * spd * 1.4).round() as usize).clamp(1, 8);
                    let step_dt = seg_len / (cycles as f32 * 2.0);
                    for c in 0..cycles {
                        let c0 = t0 + (c as f32 * 2.0) * step_dt;
                        let c1 = c0 + step_dt;
                        let c2 = c1 + step_dt;
                        let sign = if c % 2 == 0 { 1.0 } else { -1.0 };
                        // Pelvis counter-twist + subtle hip bob
                        push_op!("pelvis", c0, c1, "rotate", [0.0, 0.0, pelvis_yaw * sign], "in_out_sine");
                        push_op!("pelvis", c1, c2, "rotate", [0.0, 0.0, -pelvis_yaw * sign], "in_out_sine");
                        push_op!("spine", c0, c1, "rotate", [0.0, 0.0, -pelvis_yaw * 0.7 * sign], "in_out_sine");
                        push_op!("spine", c1, c2, "rotate", [0.0, 0.0, pelvis_yaw * 0.7 * sign], "in_out_sine");
                        // Contralateral thigh + real knee flexion (shin) + ankle heel/toe articulation (foot)
                        push_op!("thigh_l", c0, c1, "rotate", [amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("thigh_l", c1, c2, "rotate", [-amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("shin_l", c0, c1, "rotate", [-knee_amp * sign.max(0.0) - 8.0, 0.0, 0.0], "in_out_sine");
                        push_op!("shin_l", c1, c2, "rotate", [knee_amp * sign.max(0.0) + 8.0, 0.0, 0.0], "in_out_sine");
                        push_op!("foot_l", c0, c1, "rotate", [ankle_amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("foot_l", c1, c2, "rotate", [-ankle_amp * sign, 0.0, 0.0], "in_out_sine");

                        push_op!("thigh_r", c0, c1, "rotate", [-amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("thigh_r", c1, c2, "rotate", [amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("shin_r", c0, c1, "rotate", [-knee_amp * (-sign).max(0.0) - 8.0, 0.0, 0.0], "in_out_sine");
                        push_op!("shin_r", c1, c2, "rotate", [knee_amp * (-sign).max(0.0) + 8.0, 0.0, 0.0], "in_out_sine");
                        push_op!("foot_r", c0, c1, "rotate", [-ankle_amp * sign, 0.0, 0.0], "in_out_sine");
                        push_op!("foot_r", c1, c2, "rotate", [ankle_amp * sign, 0.0, 0.0], "in_out_sine");

                        // Contralateral shoulder & arm swing
                        push_op!("shoulder_l", c0, c1, "rotate", [0.0, 0.0, -5.0 * sign], "in_out_sine");
                        push_op!("shoulder_l", c1, c2, "rotate", [0.0, 0.0, 5.0 * sign], "in_out_sine");
                        push_op!("shoulder_r", c0, c1, "rotate", [0.0, 0.0, 5.0 * sign], "in_out_sine");
                        push_op!("shoulder_r", c1, c2, "rotate", [0.0, 0.0, -5.0 * sign], "in_out_sine");
                        push_op!(
                            "arm_l",
                            c0,
                            c1,
                            "rotate",
                            [-amp * 0.65 * sign, 0.0, 0.0],
                            "in_out_sine",
                        );
                        push_op!(
                            "arm_l",
                            c1,
                            c2,
                            "rotate",
                            [amp * 0.65 * sign, 0.0, 0.0],
                            "in_out_sine",
                        );
                        push_op!(
                            "arm_r",
                            c0,
                            c1,
                            "rotate",
                            [amp * 0.65 * sign, 0.0, 0.0],
                            "in_out_sine",
                        );
                        push_op!(
                            "arm_r",
                            c1,
                            c2,
                            "rotate",
                            [-amp * 0.65 * sign, 0.0, 0.0],
                            "in_out_sine",
                        );
                    }
                    if is_run {
                        push_op!("chest", t0, t0 + seg_len * 0.25, "rotate", [12.0, 0.0, 0.0], "smoothstep");
                        push_op!("chest", t1 - seg_len * 0.25, t1, "rotate", [-12.0, 0.0, 0.0], "smoothstep");
                    }
                }
                CharacterActionKind::Stop => {
                    // Explicit deceleration settle + inertial upper-body follow-through
                    record_tag("follow_through");
                    let settle_peak = t0 + seg_len * 0.38;
                    push_named_op!(
                        "follow_through",
                        "chest",
                        t0,
                        settle_peak,
                        "rotate",
                        [7.5, 0.0, 0.0],
                        "out_cubic",
                    );
                    push_named_op!(
                        "follow_through",
                        "chest",
                        settle_peak,
                        t1,
                        "rotate",
                        [-7.5, 0.0, 0.0],
                        "in_out_sine",
                    );
                    push_op!(
                        "root",
                        t0,
                        t1,
                        "move",
                        [root_pos.x, root_pos.y, root_pos.z],
                        "out_cubic",
                    );
                    push_op!("pelvis", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                    push_op!("shin_l", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                    push_op!("shin_r", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                    push_op!("foot_l", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                    push_op!("foot_r", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                }
                CharacterActionKind::Turn => {
                    push_op!("neck", t0, mid, "rotate", [0.0, 0.0, 20.0], "in_out_sine");
                    push_op!("neck", mid, t1, "rotate", [0.0, 0.0, -20.0], "in_out_sine");
                    push_op!("pelvis", t0, t1, "rotate", [0.0, 0.0, 12.0], "in_out_cubic");
                    push_op!("root", t0, t1, "rotate", [0.0, 0.0, 90.0], "in_out_cubic");
                }
                CharacterActionKind::LookAt => {
                    let tgt = act
                        .target_direction
                        .map(Vec3::from_array)
                        .unwrap_or(Vec3::X);
                    let yaw = tgt
                        .x
                        .atan2(tgt.z.abs().max(0.25))
                        .to_degrees()
                        .clamp(-65.0, 65.0);
                    let pitch = (-tgt.y).atan2(tgt.x.hypot(tgt.z).max(0.25))
                        .to_degrees()
                        .clamp(-25.0, 25.0);
                    // Eye saccade leads neck & head turn for lifelike facial gaze
                    let eye_lead_end = t0 + seg_len * 0.45;
                    push_op!("eye_l", t0, eye_lead_end, "rotate", [pitch * 0.45, 0.0, yaw * 0.35], "out_cubic");
                    push_op!("eye_r", t0, eye_lead_end, "rotate", [pitch * 0.45, 0.0, yaw * 0.35], "out_cubic");
                    push_op!("neck", t0, t1, "rotate", [pitch * 0.35, 0.0, yaw * 0.35], "in_out_cubic");
                    push_op!("head", t0, t1, "rotate", [pitch * 0.65, 0.0, yaw * 0.65], "in_out_cubic");
                }
                CharacterActionKind::LookAround => {
                    let q1 = t0 + seg_len * 0.30;
                    let q2 = t0 + seg_len * 0.70;
                    push_op!("eye_l", t0, q1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                    push_op!("eye_l", q1, q2, "rotate", [0.0, 0.0, 36.0], "in_out_sine");
                    push_op!("eye_l", q2, t1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                    push_op!("eye_r", t0, q1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                    push_op!("eye_r", q1, q2, "rotate", [0.0, 0.0, 36.0], "in_out_sine");
                    push_op!("eye_r", q2, t1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                    push_op!("neck", t0, q1, "rotate", [0.0, 0.0, -14.0], "in_out_sine");
                    push_op!("neck", q1, q2, "rotate", [0.0, 0.0, 28.0], "in_out_sine");
                    push_op!("neck", q2, t1, "rotate", [0.0, 0.0, -14.0], "in_out_sine");
                    push_op!("head", t0, q1, "rotate", [0.0, 0.0, -32.0], "in_out_sine");
                    push_op!("head", q1, q2, "rotate", [0.0, 0.0, 64.0], "in_out_sine");
                    push_op!("head", q2, t1, "rotate", [0.0, 0.0, -32.0], "in_out_sine");
                }
                CharacterActionKind::RaiseHand => {
                    // Explicit anticipation wind-up -> main upward swing -> subtle follow-through settle
                    record_tag("anticipation");
                    record_tag("follow_through");
                    record_tag("facial_articulation");
                    let ant_end = t0 + seg_len * 0.16;
                    let peak_t = t0 + seg_len * 0.80;
                    push_named_op!("anticipation", "shoulder_r", t0, ant_end, "rotate", [0.0, 4.0, 0.0], "in_out_sine");
                    push_named_op!("anticipation", "arm_r", t0, ant_end, "rotate", [14.0, 0.0, 4.0], "in_out_sine");
                    push_op!("shoulder_r", ant_end, peak_t, "rotate", [0.0, -22.0, 0.0], "in_out_cubic");
                    push_op!("arm_r", ant_end, peak_t, "rotate", [-142.0, 0.0, -28.0], "in_out_cubic");
                    push_named_op!("follow_through", "shoulder_r", peak_t, t1, "rotate", [0.0, 2.0, 0.0], "out_cubic");
                    push_named_op!("follow_through", "arm_r", peak_t, t1, "rotate", [8.0, 0.0, 2.0], "out_cubic");
                    push_op!("jaw", t0, mid, "rotate", [12.0, 0.0, 0.0], "in_out_sine");
                    push_op!("jaw", mid, t1, "rotate", [-12.0, 0.0, 0.0], "in_out_sine");
                }
                CharacterActionKind::Bend => {
                    push_op!("spine", t0, mid, "rotate", [16.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("spine", mid, t1, "rotate", [-16.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("chest", t0, mid, "rotate", [24.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("chest", mid, t1, "rotate", [-24.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_l", t0, mid, "rotate", [-12.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_l", mid, t1, "rotate", [12.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_r", t0, mid, "rotate", [-12.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_r", mid, t1, "rotate", [12.0, 0.0, 0.0], "in_out_cubic");
                }
                CharacterActionKind::Squat => {
                    push_op!(
                        "root",
                        t0,
                        mid,
                        "move",
                        [root_pos.x, root_pos.y, root_pos.z - 0.24],
                        "in_out_cubic",
                    );
                    push_op!(
                        "root",
                        mid,
                        t1,
                        "move",
                        [root_pos.x, root_pos.y, root_pos.z],
                        "in_out_cubic",
                    );
                    push_op!("thigh_l", t0, mid, "rotate", [48.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("thigh_l", mid, t1, "rotate", [-48.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("thigh_r", t0, mid, "rotate", [48.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("thigh_r", mid, t1, "rotate", [-48.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_l", t0, mid, "rotate", [-76.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_l", mid, t1, "rotate", [76.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_r", t0, mid, "rotate", [-76.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("shin_r", mid, t1, "rotate", [76.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("foot_l", t0, mid, "rotate", [28.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("foot_l", mid, t1, "rotate", [-28.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("foot_r", t0, mid, "rotate", [28.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("foot_r", mid, t1, "rotate", [-28.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("chest", t0, mid, "rotate", [16.0, 0.0, 0.0], "in_out_cubic");
                    push_op!("chest", mid, t1, "rotate", [-16.0, 0.0, 0.0], "in_out_cubic");
                }
            }
        }

        let doc = serde_json::json!({
            "schema": "aetheria.universal-motion/v1",
            "schemaVersion": 1,
            "fps": fps,
            "duration": duration,
            "objects": [
                { "id": "root", "domain": "object", "kind": "prop" },
                { "id": "pelvis", "domain": "object", "kind": "prop" },
                { "id": "spine", "domain": "object", "kind": "prop" },
                { "id": "chest", "domain": "object", "kind": "prop" },
                { "id": "neck", "domain": "object", "kind": "prop" },
                { "id": "head", "domain": "object", "kind": "prop" },
                { "id": "eye_l", "domain": "object", "kind": "prop" },
                { "id": "eye_r", "domain": "object", "kind": "prop" },
                { "id": "jaw", "domain": "object", "kind": "prop" },
                { "id": "shoulder_l", "domain": "object", "kind": "prop" },
                { "id": "shoulder_r", "domain": "object", "kind": "prop" },
                { "id": "arm_l", "domain": "object", "kind": "prop" },
                { "id": "arm_r", "domain": "object", "kind": "prop" },
                { "id": "thigh_l", "domain": "object", "kind": "prop" },
                { "id": "thigh_r", "domain": "object", "kind": "prop" },
                { "id": "shin_l", "domain": "object", "kind": "prop" },
                { "id": "shin_r", "domain": "object", "kind": "prop" },
                { "id": "foot_l", "domain": "object", "kind": "prop" },
                { "id": "foot_r", "domain": "object", "kind": "prop" }
            ],
            "timeline": timeline
        });
        let json_str = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
        self.motion_phase_tags = phase_tags;
        self.set_motion_doc(&json_str, duration)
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
        self.session.set_poly_part(&forma_part, conditioned)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = prov.output_revision;
            ent.conditioning_provenance = Some(prov.clone());
            ent.bounds = new_bounds;
        }
        if let Some(spec) = self.cloth_bindings.get(entity_id).cloned() {
            let _ = self.attach_cloth_entity(entity_id, &spec.parent_bone, 0.20)?;
        }
        Ok(prov)
    }

    /// Runs Hullyeah mesh conditioning across all scene entities in deterministic build order.
    pub fn condition_all_parts(
        &mut self,
        op: ConditioningOp,
    ) -> Result<Vec<ConditioningProvenance>, String> {
        let ids = self.build_order.clone();
        let mut reports = Vec::with_capacity(ids.len());
        for id in ids {
            reports.push(self.condition_part_with_hullyeah(&id, op)?);
        }
        Ok(reports)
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
            Vec3::from_array(z_up_to_y_up(forma_core::math::Vec3::new(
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
        Ok(count)
    }

    /// Disables the active `JoltRagdoll` and restores normal animated character controller control.
    pub fn disable_jolt_ragdoll(&mut self) {
        let ground_y = self.jolt_ground_y.unwrap_or(0.0);
        self.jolt_ragdoll = None;
        self.jolt_ragdoll_rest_rots.clear();
        self.enable_jolt_ground_physics(ground_y);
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
                let alpha = match pair.1.ease.as_deref() {
                    Some("linear") => u,
                    _ => u * u * (3.0 - 2.0 * u), // smoothstep
                };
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
        Ok(spec)
    }

    /// Derives Forma Z-up sphere colliders along active character bones so XPBD cloth cannot penetrate the body.
    pub fn compute_body_sphere_colliders(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<XpbdSphereCollider> {
        const BONE_RADII: &[(&str, f32)] = &[
            ("pelvis", 0.115),
            ("chest", 0.125),
            ("head", 0.12),
            ("thigh_l", 0.085),
            ("thigh_r", 0.085),
            ("arm_l", 0.065),
            ("arm_r", 0.065),
        ];
        let mut out = Vec::with_capacity(BONE_RADII.len() * 2);
        for &(bone, radius) in BONE_RADII {
            if let Some(p) = poses.get(bone) {
                let mid = p.world_head.lerp(p.world_tail, 0.5);
                out.push(XpbdSphereCollider {
                    center: mid.to_array(),
                    radius,
                });
                if bone == "chest" || bone == "pelvis" {
                    let upper = p.world_head.lerp(p.world_tail, 0.8);
                    out.push(XpbdSphereCollider {
                        center: upper.to_array(),
                        radius: radius * 0.92,
                    });
                }
            }
        }
        out
    }

    /// Derives Studio Y-up collision capsules along evaluated bones for `TinyNedoClothAdapter`.
    pub fn compute_body_capsules_yup(
        poses: &BTreeMap<String, BoneWorldPose>,
    ) -> Vec<BodyCapsuleSummary> {
        const BONE_RADII: &[(&str, f32)] = &[
            ("pelvis", 0.115),
            ("chest", 0.125),
            ("head", 0.12),
            ("thigh_l", 0.085),
            ("thigh_r", 0.085),
            ("arm_l", 0.065),
            ("arm_r", 0.065),
        ];
        let to_yup = |v: Vec3| z_up_to_y_up(forma_core::math::Vec3::new(v.x as f64, v.y as f64, v.z as f64));
        let mut out = Vec::with_capacity(BONE_RADII.len());
        for &(bone, radius) in BONE_RADII {
            if let Some(p) = poses.get(bone) {
                out.push(BodyCapsuleSummary {
                    a: to_yup(p.world_head),
                    b: to_yup(p.world_tail),
                    radius,
                });
            }
        }
        out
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

    /// Collects clones of all Forma `PolyMesh` parts currently stored in the session.
    pub fn collect_poly_meshes(&self) -> Result<BTreeMap<String, PolyMesh>, String> {
        let mut meshes = BTreeMap::new();
        for id in &self.build_order {
            let poly = self.session.get_poly_part(id)?;
            meshes.insert(id.clone(), (*poly).clone());
        }
        Ok(meshes)
    }

    /// Runs `forma_core::uv::unwrap_lscm` on any entity mesh missing face-corner UVs.
    /// Returns the number of parts unwrapped.
    pub fn unwrap_missing_uvs(&mut self) -> Result<usize, String> {
        let mut unwrapped = 0usize;
        for id in &self.build_order {
            let poly = self.session.get_poly_part(id)?;
            let has_uvs = !poly.faces.is_empty()
                && poly
                    .faces
                    .iter()
                    .all(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());
            if !has_uvs {
                let mut cloned = (*poly).clone();
                forma_core::uv::unwrap_lscm(&mut cloned, 45.0, 0.015)
                    .map_err(|e| format!("unified_scene unwrap_lscm failed on '{id}': {e}"))?;
                self.session.set_poly_part(id, cloned)?;
                unwrapped += 1;
            }
        }
        Ok(unwrapped)
    }

    /// Evaluates a Rig-Lang script against all current Forma meshes in this scene.
    pub fn set_rig_script(&mut self, rig_script: &str) -> Result<RigObservation, String> {
        let meshes = self.collect_poly_meshes()?;
        let mut rig = RigSystem::new();
        let obs = eval_rig_script_with_meshes(&mut rig, rig_script, &meshes)?;
        self.rig = Some(rig);
        Ok(obs)
    }

    /// Compiles and bakes a `UniversalMotionDoc` JSON timeline into `motion_core::SimulationWorld`.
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
        Ok(frames)
    }

    /// Evaluates a Material-Lang JSON document into `material_lang::MaterialSystem`
    /// and clears any stale baked maps from an earlier material definition.
    pub fn set_material_doc(&mut self, material_json: &str) -> Result<(), String> {
        let mut sys = MaterialSystem::new();
        let registry = PresetRegistry::builtin();
        eval_material_doc(&mut sys, &registry, material_json)?;
        self.material_system = Some(sys);
        self.baked_materials.clear();
        Ok(())
    }

    /// Evaluates a Material-Lang JSON document and immediately bakes all bound entity textures.
    pub fn set_material_doc_and_bake(&mut self, material_json: &str) -> Result<usize, String> {
        self.set_material_doc(material_json)?;
        self.bake_materials()
    }

    /// Unwraps missing UVs via Forma and bakes Material Core textures for matching entities,
    /// applying active `self.face_look` overrides from `StylePack::face_style` when present.
    pub fn bake_materials(&mut self) -> Result<usize, String> {
        if self.material_system.is_none() {
            return Ok(0);
        }
        self.unwrap_missing_uvs()?;
        let Some(ref mat_sys) = self.material_system else {
            return Ok(0);
        };
        let registry = PresetRegistry::builtin();
        let face_look = self.face_look.as_ref();
        let mut baked = BTreeMap::new();
        for id in &self.build_order {
            let Some(ent) = self.entities.get(id) else {
                continue;
            };
            let poly = self.session.get_poly_part(&ent.forma_part)?;
            let base_rgba = poly
                .faces
                .first()
                .and_then(|f| poly.materials.get(f.mat_id as usize))
                .map(|m| m.color)
                .unwrap_or([0.8, 0.8, 0.8, 1.0]);
            if let Some(maps) = bake_part_with_material_system_ext(
                &ent.id,
                ent.rig_group.as_deref(),
                &poly,
                base_rgba,
                mat_sys,
                &registry,
                face_look,
            )? {
                baked.insert(ent.id.clone(), maps);
            }
        }
        let count = baked.len();
        self.baked_materials = baked;
        Ok(count)
    }

    /// Evaluates Motion at `time_s`, applies bone transforms to a transient copy of `RigSystem`,
    /// runs single-pass `rig.evaluate()`, and builds DQS-deformed `MeshData` for every bound part.
    pub fn evaluate_at(&self, time_s: f32) -> Result<EvaluatedSceneFrame, String> {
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
            let poly = self.session.get_poly_part(&ent.forma_part)?;
            let (base_color, metallic, roughness, emissive) = poly
                .faces
                .first()
                .and_then(|f| poly.materials.get(f.mat_id as usize))
                .or_else(|| poly.materials.first())
                .map(|m| (m.color, m.metallic, m.roughness, m.emissive))
                .unwrap_or(([0.78, 0.78, 0.80, 1.0], 0.05, 0.55, [0.0; 3]));

            let mesh_data = if let Some(sb) = self.active_cloths.get(&ent.id) {
                let simulated = sb.to_forma_mesh(&poly);
                poly_mesh_to_mesh_data(&simulated)
            } else if let Some(ref rig) = working_rig {
                if rig.bindings.contains_key(&ent.forma_part) {
                    build_skinned_mesh_data_with_poses(rig_mesh_ref(&poly), rig, &poses, &ent.forma_part, true)?
                } else {
                    poly_mesh_to_mesh_data(&poly)
                }
            } else {
                poly_mesh_to_mesh_data(&poly)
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
                        Vec3::from_array(z_up_to_y_up(forma_core::math::Vec3::new(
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
                            let d_yup = Vec3::from_array(z_up_to_y_up(forma_core::math::Vec3::new(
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

    /// Renders the scene at `time_s` using the selected [`RenderBackend`] (`AetheriaWgpu` or `JolteonCpu`).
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
                let glb = self.export_evaluated_frame_glb_bytes(time_s)?;
                let transparent_bg = clear_color[3] < 0.5;
                let out = render_glb_bytes_offline_cpu_with_camera_and_bg(
                    &glb,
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
                        Some(material_core::SurfaceShaderMode::FaceSdf) => 1u8,
                        Some(material_core::SurfaceShaderMode::AnisotropicStrand) => 2u8,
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
}

fn rig_mesh_ref(poly: &std::sync::Arc<PolyMesh>) -> &PolyMesh {
    poly.as_ref()
}
