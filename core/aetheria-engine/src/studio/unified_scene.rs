//! Unified Scene Representation & Cross-Kernel Orchestration (`UnifiedScene`).
//!
//! Data contract connecting all specialized kernels without creating any duplicate kernel:
//!   Construction IR (`universal_construction`)
//!     -> Forma (`forma_lang::session::FormaSession` / `forma_core::PolyMesh`)
//!     -> Rig (`rig_core::RigSystem` / `rig_lang`)
//!     -> Motion (`motion_core::SimulationWorld` / `motion_lang`)
//!     -> Material Core (`material_lang::MaterialSystem` / `material_core::BakedMaterialMaps`)
//!     -> Render (`aetheria_render::renderer::RigRenderer` / `rig_core_bridge`).

use crate::studio::forma_texture_painter::bake_part_with_material_system;
use crate::studio::universal_construction::{
    plan_and_build_session, ConstructionBuildResult, ConstructionIr,
};
use aetheria_render::camera::Camera3D;
use aetheria_render::jolteon_bridge::render_glb_bytes_offline_cpu;
use aetheria_render::mesh::MeshData;
use aetheria_render::parametric::forma_bridge::poly_mesh_to_mesh_data;
use aetheria_render::parametric::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, ConditioningOp, ConditioningProvenance,
};
use aetheria_render::renderer::{DrawItem, DrawKind, RigRenderer, TextureColorSpace};
use aetheria_render::rig_core_bridge::{
    build_skinned_mesh_data_with_poses, export_arbitrary_rig_glb_bytes,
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
use rig_core::{BoneWorldPose, RigHygieneReport, RigSystem};
use rig_lang::{eval_rig_script_with_meshes, RigObservation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Selectable final render backend for [`UnifiedScene`]:
/// `AetheriaWgpu` (primary real-time GPU renderer) or `JolteonCpu` (optional offline CPU OpenPBR & visual oracle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "backend", rename_all = "snake_case")]
pub enum RenderBackend {
    AetheriaWgpu,
    JolteonCpu { path_traced: bool, spp: u32 },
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
    /// Portable cloth binding specs exported to Studio / `TinyNedoClothAdapter`.
    pub cloth_bindings: BTreeMap<String, ClothBindingSpec>,
    /// Native pure-Rust XPBD soft-body instances synchronized with `UnifiedScene` entities.
    pub active_cloths: BTreeMap<String, XpbdSoftBody>,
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
            let entity = SceneEntity {
                id: id.clone(),
                parent_id: comp.and_then(|c| c.parent.clone()),
                role: comp.map(|c| c.role.clone()).unwrap_or_default(),
                rig_group: comp.and_then(|c| c.rig_group.clone()),
                material_id: comp.and_then(|c| c.material.clone()),
                forma_part: id.clone(),
                mesh_revision: 1,
                conditioning_provenance: None,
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
            cloth_bindings: BTreeMap::new(),
            active_cloths: BTreeMap::new(),
        })
    }

    /// Runs Hullyeah mesh conditioning on a single entity while preserving Forma ownership,
    /// UVs, normals, material slots, face tags, and recording provenance on [`SceneEntity`].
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
        self.session.set_poly_part(&forma_part, conditioned)?;
        if let Some(ent) = self.entities.get_mut(entity_id) {
            ent.mesh_revision = prov.output_revision;
            ent.conditioning_provenance = Some(prov.clone());
            ent.bounds = new_bounds;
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
        let spec = ClothBindingSpec {
            entity_id: entity_id.to_string(),
            parent_bone: parent_bone.to_string(),
            pinned_vertices: pinned,
            gravity: [0.0, -9.81, 0.0],
            damping: 0.985,
            stiffness: 0.85,
        };
        self.cloth_bindings.insert(entity_id.to_string(), spec.clone());
        self.active_cloths.insert(entity_id.to_string(), sb);
        Ok(spec)
    }

    /// Steps all attached XPBD cloth entities for `steps` fixed steps (`dt`), tracking their pinned
    /// parent-bone displacement at `time_s` and returning the max cloth vertex displacement (meters).
    pub fn step_cloth(&mut self, time_s: f32, steps: usize, dt: f32) -> Result<f32, String> {
        if self.active_cloths.is_empty() {
            return Ok(0.0);
        }
        let frame = self.evaluate_at(time_s)?;
        let rest_poses = self
            .rig
            .as_ref()
            .map(|r| r.evaluate())
            .transpose()?
            .unwrap_or_default();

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
                }
            }
            let colliders: Vec<XpbdSphereCollider> = Vec::new();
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

    /// Evaluates a Material-Lang JSON document into `material_lang::MaterialSystem`.
    pub fn set_material_doc(&mut self, material_json: &str) -> Result<(), String> {
        let mut sys = MaterialSystem::new();
        let registry = PresetRegistry::builtin();
        eval_material_doc(&mut sys, &registry, material_json)?;
        self.material_system = Some(sys);
        Ok(())
    }

    /// Unwraps missing UVs via Forma and bakes Material Core textures for matching entities.
    pub fn bake_materials(&mut self) -> Result<usize, String> {
        if self.material_system.is_none() {
            return Ok(0);
        }
        self.unwrap_missing_uvs()?;
        let Some(ref mat_sys) = self.material_system else {
            return Ok(0);
        };
        let registry = PresetRegistry::builtin();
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
            if let Some(maps) = bake_part_with_material_system(
                &ent.id,
                ent.rig_group.as_deref(),
                &poly,
                base_rgba,
                mat_sys,
                &registry,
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

    /// Exports the scene as glTF 2.0 `.glb` bytes (`export_arbitrary_rig_glb_bytes` when rigged, else Forma scene GLB).
    pub fn export_glb_bytes(&self) -> Result<Vec<u8>, String> {
        if let Some(ref rig) = self.rig {
            if !rig.bindings.is_empty() {
                let meshes = self.collect_poly_meshes()?;
                return export_arbitrary_rig_glb_bytes(&meshes, rig);
            }
        }
        self.session.export_scene_glb_bytes()
    }

    /// Exports the evaluated deformed scene at `time_s` as glTF 2.0 `.glb` bytes for offline backends (e.g. Jolteon).
    pub fn export_evaluated_frame_glb_bytes(&self, time_s: f32) -> Result<Vec<u8>, String> {
        let frame = self.evaluate_at(time_s)?;
        let mut posed = FormaSession::new();
        for (idx, id) in self.build_order.iter().enumerate() {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let mut poly = PolyMesh::new();
            poly.materials.push(forma_core::mesh::Material {
                name: id.clone(),
                color: part.base_color,
                metallic: part.metallic,
                roughness: part.roughness,
                emissive: part.emissive,
                ..Default::default()
            });
            let mat_idx = (poly.materials.len() - 1) as u16;
            for v in &part.mesh_data.vertices {
                // Convert Y-up MeshData back to Forma Z-up `(x, -z, y)` so `export_glb` outputs exact Y-up glTF.
                poly.add_vert(forma_core::math::Vec3::new(
                    v.pos[0] as f64,
                    -(v.pos[2] as f64),
                    v.pos[1] as f64,
                ));
            }
            for tri in part.mesh_data.indices.chunks_exact(3) {
                let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if a < poly.verts.len() && b < poly.verts.len() && c < poly.verts.len() {
                    let mut f = forma_core::mesh::Face::new(
                        [a, b, c].as_slice(),
                        (idx + 1) as u64,
                        1,
                    );
                    f.mat_id = mat_idx;
                    f.uvs = vec![
                        part.mesh_data.vertices[a].uv,
                        part.mesh_data.vertices[b].uv,
                        part.mesh_data.vertices[c].uv,
                    ];
                    poly.faces.push(f);
                }
            }
            posed.set_poly_part(id, poly)?;
        }
        posed.export_scene_glb_bytes()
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
                let out = render_glb_bytes_offline_cpu(&glb, width, height, path_traced, spp)?;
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

        for (idx, id) in self.build_order.iter().enumerate() {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let base_key = 900_000u64 + (idx as u64) * 16;
            renderer.upload_mesh(base_key, &part.mesh_data);

            let (texture_key, normal_texture_key, orm_texture_key, emissive_texture_key, item_color) =
                if let Some((maps, _toon)) = self.baked_materials.get(id) {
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
                    (Some(a_key), Some(n_key), Some(o_key), e_key, [1.0, 1.0, 1.0, 1.0])
                } else {
                    let srgb = [
                        part.base_color[0].clamp(0.0, 1.0),
                        part.base_color[1].clamp(0.0, 1.0),
                        part.base_color[2].clamp(0.0, 1.0),
                        part.base_color[3].clamp(0.0, 1.0),
                    ];
                    (None, None, None, None, srgb)
                };

            items.push(DrawItem {
                mesh_key: base_key,
                model: Mat4::IDENTITY,
                base_color: item_color,
                shadow_color: [
                    item_color[0] * 0.65,
                    item_color[1] * 0.65,
                    item_color[2] * 0.72,
                    1.0,
                ],
                outline_color: [0.10, 0.08, 0.12, 1.0],
                outline_width: 0.002,
                rim_strength: 0.35,
                texture_key,
                kind: DrawKind::MToon,
                mtoon_params: [0.0, 0.85, 0.0, 1.0],
                object_id: (idx + 1) as u32,
                normal_texture_key,
                orm_texture_key,
                emissive_texture_key,
                normal_scale: 1.0,
                ao_strength: 1.0,
                pbr_factors: [part.roughness, part.metallic, 0.0, 1.0],
                emissive_factor: part.emissive,
                ..DrawItem::default()
            });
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
