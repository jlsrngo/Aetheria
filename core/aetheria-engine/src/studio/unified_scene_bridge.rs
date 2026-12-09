//! HTTP/IPC Studio Bridge for [`UnifiedScene`] (`AT-11` & `AT-12`).
//!
//! Exposes stateful Construction -> Forma -> Hullyeah -> BoneDry/RigCore -> Motion/Jolt/XPBD
//! -> Material Core -> `wgpu`/`Jolteon` Render & `.glb` Export endpoints under `/api/studio/unified/*`
//! with strict `contains_path` / `resolve_isolated_path` workspace isolation.

use crate::paths::{contains_path, gen_id, resolve_workspace_root};
use crate::engine::demo_fixtures::{
    build_canonical_humanoid_fixture_with_style, default_mvc_action_sequence,
};
use crate::engine::unified_scene::{
    BodyCapsuleSummary, BoneKeyframe, CharacterActionSequence, ClothBindingSpec, RenderBackend,
    UnifiedScene,
};
use crate::engine::universal_construction::grammar::validate_and_order_ir;
use crate::engine::universal_construction::ConstructionIr;
use crate::tool::path_guard::resolve_isolated_path;
use aetheria_render::camera::Camera3D;
use crate::engine::bridges::glb_reader::LoadedGltfModel;
use crate::engine::bridges::jolteon_bridge::pick_meshes_with_jolteon_bvh;
use crate::engine::bridges::hullyeah_bridge::ConditioningProvenance;
use aetheria_render::renderer::{RenderProfile, RigRenderer};
use axum::{http::StatusCode, response::IntoResponse, Json};
use base64::Engine as _;
use glam::Vec3;
use rig_core::RigHygieneReport;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_ACTIVE_UNIFIED_SCENES: usize = 16;

fn scene_registry() -> &'static Mutex<BTreeMap<String, UnifiedScene>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, UnifiedScene>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub(crate) fn register_unified_scene(scene_id: String, scene: UnifiedScene) {
    if let Ok(mut reg) = scene_registry().lock() {
        if reg.len() >= MAX_ACTIVE_UNIFIED_SCENES && !reg.contains_key(&scene_id) {
            if let Some(oldest_key) = reg.keys().next().cloned() {
                reg.remove(&oldest_key);
            }
        }
        reg.insert(scene_id, scene);
    }
}

pub(crate) fn with_unified_scene_mut<F, R>(scene_id: &str, f: F) -> Result<R, String>
where
    F: FnOnce(&mut UnifiedScene) -> Result<R, String>,
{
    let mut reg = scene_registry()
        .lock()
        .map_err(|_| "UnifiedScene registry lock poisoned".to_string())?;
    let scene = reg
        .get_mut(scene_id)
        .ok_or_else(|| format!("[CHECK] UnifiedScene '{}' not found in registry", scene_id))?;
    f(scene)
}

fn cached_rig_renderer() -> &'static Mutex<Option<RigRenderer>> {
    static RENDERER: OnceLock<Mutex<Option<RigRenderer>>> = OnceLock::new();
    RENDERER.get_or_init(|| Mutex::new(None))
}

fn default_true() -> bool {
    true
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
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedAudioTrackInput {
    pub path: String,
    #[serde(default)]
    pub start_s: f32,
    #[serde(default = "default_track_volume")]
    pub volume: f32,
}

fn default_track_volume() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedRenderVideoRequest {
    pub scene_id: String,
    pub output_path: String,
    pub workspace_dir: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub duration_s: Option<f32>,
    pub backend: Option<String>,
    #[serde(default)]
    pub path_traced: bool,
    pub spp: Option<u32>,
    #[serde(default)]
    pub camera_orbit_deg: f32,
    pub camera_end_orbit_deg: Option<f32>,
    pub camera_pitch_deg: Option<f32>,
    pub camera_distance: Option<f32>,
    pub camera_pan: Option<[f32; 2]>,
    #[serde(default)]
    pub audio_tracks: Vec<UnifiedAudioTrackInput>,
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

fn compute_frame_target_yup(
    frame: &crate::engine::unified_scene::EvaluatedSceneFrame,
) -> Vec3 {
    let mut min_v = Vec3::splat(f32::INFINITY);
    let mut max_v = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for part in frame.parts.values() {
        for v in &part.mesh_data.vertices {
            let p = Vec3::from_array(v.pos);
            if p.is_finite() {
                min_v = min_v.min(p);
                max_v = max_v.max(p);
                any = true;
            }
        }
    }
    if any {
        let center = (min_v + max_v) * 0.5;
        Vec3::new(
            center.x.clamp(-50.0, 50.0),
            center.y.clamp(0.2, 5.0),
            center.z.clamp(-50.0, 50.0),
        )
    } else {
        Vec3::new(0.0, 0.92, 0.0)
    }
}

fn build_studio_camera(
    orbit_deg: f32,
    pitch_deg: Option<f32>,
    distance: Option<f32>,
    pan: Option<[f32; 2]>,
    base_target: Vec3,
) -> Camera3D {
    let yaw = orbit_deg.to_radians();
    let pitch = pitch_deg.unwrap_or(7.0).clamp(-70.0, 75.0).to_radians();
    let dist = distance.unwrap_or(3.1).clamp(1.0, 12.0);
    let [pan_x, pan_y] = pan.unwrap_or([0.0, 0.0]);
    let target = Vec3::new(
        base_target.x + pan_x.clamp(-3.0, 3.0),
        (base_target.y + pan_y).clamp(-1.0, 4.5),
        base_target.z,
    );
    let cos_p = pitch.cos();
    let pos = target + Vec3::new(yaw.sin() * cos_p * dist, pitch.sin() * dist, yaw.cos() * cos_p * dist);
    Camera3D {
        eye: pos,
        target,
        up: Vec3::Y,
        fov_deg: 40.0,
        near: 0.05,
        far: 100.0,
        roll_deg: 0.0,
        ortho_height: None,
    }
}

fn summarize_entities(scene: &UnifiedScene) -> Vec<UnifiedEntitySummary> {
    scene
        .build_order
        .iter()
        .filter_map(|id| scene.entities.get(id))
        .map(|e| {
            let (base_color, metallic, roughness) = scene
                .session
                .get_poly_part(&e.forma_part)
                .ok()
                .and_then(|poly| {
                    poly.faces
                        .first()
                        .and_then(|f| poly.materials.get(f.mat_id as usize))
                        .or_else(|| poly.materials.first())
                        .map(|m| (m.color, m.metallic, m.roughness))
                })
                .unwrap_or(([0.78, 0.78, 0.80, 1.0], 0.05, 0.55));
            UnifiedEntitySummary {
                id: e.id.clone(),
                part_type: e.role.clone(),
                parent: e.parent_id.clone(),
                rig_group: e.rig_group.clone(),
                mesh_revision: e.mesh_revision,
                conditioning_provenance: e.conditioning_provenance.clone(),
                bounds_min: e.bounds.0,
                bounds_max: e.bounds.1,
                has_baked_material: scene.baked_materials.contains_key(&e.id),
                base_color,
                metallic,
                roughness,
            }
        })
        .collect()
}

/// `POST /api/studio/unified/build` — Constructs a stateful [`UnifiedScene`] with full
/// Forma + Hullyeah + BoneDry/RigCore + Motion + Material Core + Jolt + XPBD cloth wiring.
pub async fn handle_unified_build(Json(req): Json<UnifiedBuildRequest>) -> impl IntoResponse {
    let scene_id = req
        .scene_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| gen_id("uscene"));
    let object_id = req
        .object_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("hero_character")
        .to_string();

    let result = tokio::task::spawn_blocking(move || -> Result<(UnifiedScene, UnifiedBuildResponse), String> {
        let is_demo_fixture = req.construction_ir.is_none() && req.use_demo_fixture;
        let (mut scene, planned_seq) = if let Some(ref ir) = req.construction_ir {
            // Validate ConstructionIr upfront before invoking the Universal planner/Sculta pipeline
            let _ = validate_and_order_ir(ir)?;
            let mut s = if let Some(ref rs) = req.rig_script.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                UnifiedScene::from_universal_scene(
                    ir,
                    Some(rs),
                    req.material_doc.as_deref(),
                    None,
                    &[],
                    req.bake_materials,
                )?
            } else {
                UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
                    ir,
                    req.material_doc.as_deref(),
                )?
            };
            if let Some(ref sp) = req.style_pack.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
                let _ = s.apply_style_pack(sp, None)?;
            }
            let seq = req
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
            (s, seq)
        } else if req.use_demo_fixture {
            let s = build_canonical_humanoid_fixture_with_style(
                &object_id,
                req.style_pack.as_deref(),
                None,
            )?;
            let seq = req
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
            (s, seq)
        } else {
            return Err(
                "[CHECK] missing required `constructionIr`: production `/api/studio/unified/build` requires a valid `ConstructionIr` (silent hardcoded canonical humanoid fallback is disabled; pass `useDemoFixture: true` only for explicit demo/benchmark fixtures)."
                    .to_string(),
            );
        };
        if let Some(ref mat_doc) = req.material_doc {
            if is_demo_fixture {
                scene.set_material_doc(mat_doc)?;
            }
        }
        if req.condition_torso {
            let _ = scene.condition_primary_parts_with_hullyeah(false)?;
        }
        let (seq, motion_frame_count) = match req.sequence.or(planned_seq) {
            Some(active_seq) if !active_seq.sequence.is_empty() => {
                let frames = scene.apply_character_action_sequence(&active_seq)?;
                (active_seq, frames)
            }
            Some(empty_seq) => (empty_seq, 0),
            None if is_demo_fixture => {
                let demo_seq = default_mvc_action_sequence(&scene.object_id);
                let frames = scene.apply_character_action_sequence(&demo_seq)?;
                (demo_seq, frames)
            }
            None => (
                CharacterActionSequence {
                    actor: scene.object_id.clone(),
                    duration: 0.0,
                    sequence: Vec::new(),
                },
                0,
            ),
        };
        let baked_material_count = if req.bake_materials {
            if scene.baked_materials.is_empty() {
                scene.bake_materials()?
            } else {
                scene.baked_materials.len()
            }
        } else {
            scene.baked_materials.clear();
            0
        };
        let rig_hygiene = scene.lint_rig_hygiene()?;
        let ragdoll_body_count = if req.ragdoll_enabled == Some(true) {
            scene.enable_jolt_ragdoll()?
        } else {
            0
        };
        let entities = summarize_entities(&scene);
        let cloth_bindings: Vec<ClothBindingSpec> = scene.cloth_bindings.values().cloned().collect();
        let resp = UnifiedBuildResponse {
            scene_id: scene_id.clone(),
            object_id: scene.object_id.clone(),
            duration_sec: scene.motion_duration_s,
            sequence: seq,
            entities,
            rig_hygiene,
            cloth_bindings,
            baked_material_count,
            motion_frame_count,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
            ragdoll_body_count,
            bone_keyframes: scene.bone_keyframes.clone(),
            motion_phase_tags: scene.motion_phase_tags.clone(),
        };
        Ok((scene, resp))
    })
    .await;

    match result {
        Ok(Ok((scene, resp))) => {
            if let Ok(mut reg) = scene_registry().lock() {
                if reg.len() >= MAX_ACTIVE_UNIFIED_SCENES && !reg.contains_key(&resp.scene_id) {
                    if let Some(oldest_key) = reg.keys().next().cloned() {
                        reg.remove(&oldest_key);
                    }
                }
                reg.insert(resp.scene_id.clone(), scene);
            }
            (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response()
        }
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response(),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified build worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/evaluate` — Evaluates poses, Jolt ground contact, and XPBD cloth at `timeS`.
pub async fn handle_unified_evaluate(Json(req): Json<UnifiedEvaluateRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedEvaluateResponse, String> {
        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let (ground_state, foot_y) = if req.step_physics {
            let vel = req
                .horizontal_vel
                .map(Vec3::from_array)
                .unwrap_or(Vec3::ZERO);
            let (gs, fy, _contacts) = scene.step_jolt_physics(15, 1.0 / 60.0, vel)?;
            (format!("{gs:?}"), fy)
        } else if let Some(ref ch) = scene.jolt_character {
            (format!("{:?}", ch.ground_state), ch.foot_y())
        } else {
            ("Disabled".to_string(), 0.0)
        };

        let cloth_max_displacement = if req.step_cloth {
            scene.step_cloth(req.time_s, 10, 1.0 / 60.0)?
        } else {
            0.0
        };

        let frame = scene.evaluate_at(req.time_s)?;
        let bone_poses = frame
            .poses
            .iter()
            .map(|(k, p)| {
                (
                    k.clone(),
                    BonePoseSummary {
                        head: p.world_head.to_array(),
                        tail: p.world_tail.to_array(),
                    },
                )
            })
            .collect();

        let body_capsules = UnifiedScene::compute_body_capsules_yup(&frame.poses);
        Ok(UnifiedEvaluateResponse {
            scene_id: req.scene_id,
            time_s: frame.time_s,
            motion_applied_bones: frame.motion_applied_bones,
            bone_poses,
            part_count: frame.parts.len(),
            ground_state,
            foot_y,
            cloth_max_displacement,
            cloth_bindings: scene.cloth_bindings.values().cloned().collect(),
            body_capsules,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => {
            (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response()
        }
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified evaluate worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/render` — Renders an RGBA PNG preview via `wgpu` (`AetheriaWgpu`)
/// or optional offline CPU `JolteonCpu` backend.
pub async fn handle_unified_render(Json(req): Json<UnifiedRenderRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedRenderResponse, String> {
        let t0 = Instant::now();
        let width = req.width.unwrap_or(320).clamp(64, 1280);
        let height = req.height.unwrap_or(384).clamp(64, 1280);
        let use_jolteon = req
            .backend
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("jolteon") || b.eq_ignore_ascii_case("jolteon_cpu"));

        let light_dir = Vec3::new(0.42, 0.74, 0.54).normalize();

        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let clear = if req.transparent_background {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            scene.visual_style.background_color
        };

        let frame_for_cam = scene.evaluate_at(req.time_s)?;
        let auto_target = compute_frame_target_yup(&frame_for_cam);
        let camera = build_studio_camera(
            req.camera_orbit_deg,
            req.camera_pitch_deg,
            req.camera_distance,
            req.camera_pan,
            auto_target,
        );

        let (rgba, summary, backend_label) = if use_jolteon {
            let spp = req.spp.unwrap_or(1).clamp(1, 32);
            let (_frame, rgba, sum) = scene.render_frame_with_backend(
                RenderBackend::JolteonCpu {
                    path_traced: req.path_traced,
                    spp,
                },
                None,
                width,
                height,
                &camera,
                req.time_s,
                clear,
                light_dir,
            )?;
            (rgba, sum, "jolteon_cpu".to_string())
        } else {
            let mut renderer_guard = cached_rig_renderer()
                .lock()
                .map_err(|_| "Unified wgpu renderer lock poisoned".to_string())?;
            if renderer_guard.is_none() {
                let mut r = RigRenderer::new()?;
                r.set_render_profile(RenderProfile::NprV2);
                *renderer_guard = Some(r);
            }
            let renderer = renderer_guard
                .as_mut()
                .ok_or_else(|| "Unified wgpu renderer unavailable".to_string())?;
            let (_frame, rgba, sum) = scene.render_frame_with_backend(
                RenderBackend::AetheriaWgpu,
                Some(renderer),
                width,
                height,
                &camera,
                req.time_s,
                clear,
                light_dir,
            )?;
            (rgba, sum.or_else(|| Some(renderer.adapter_summary().to_string())), "wgpu".to_string())
        };

        let png_bytes = aetheria_render::encode_rgba_png(width, height, rgba)?;
        let png_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        Ok(UnifiedRenderResponse {
            scene_id: req.scene_id,
            time_s: req.time_s,
            width,
            height,
            backend: backend_label,
            png_base64,
            backend_summary: summary,
            render_ms: t0.elapsed().as_millis() as u64,
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => {
            (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response()
        }
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified render worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// Shared synchronous 3D -> FFmpeg MP4 video exporter for both HTTP `/api/studio/unified/render-video`
/// and LLM tool `rig_studio(action: "unified_render_video")`, enforcing strict workspace isolation.
pub fn render_registered_scene_video_sync(
    req: UnifiedRenderVideoRequest,
) -> Result<crate::engine::video_export::UnifiedVideoRenderResult, (StatusCode, String)> {
    let ws_root = resolve_workspace_root(req.workspace_dir.as_deref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let ws_str = ws_root.to_string_lossy().to_string();

    let rel_out = req.output_path.trim();
    if rel_out.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "[CHECK] outputPath is required for 3D MP4 export".to_string(),
        ));
    }
    let output_path = resolve_isolated_path(&ws_str, rel_out)
        .ok()
        .filter(|p| contains_path(&ws_root, p))
        .ok_or_else(|| {
            (
                StatusCode::FORBIDDEN,
                format!("Export path '{}' escapes isolated workspace", rel_out),
            )
        })?;

    let mut audio_tracks = Vec::with_capacity(req.audio_tracks.len());
    for tr in &req.audio_tracks {
        let p = resolve_isolated_path(&ws_str, tr.path.trim())
            .ok()
            .filter(|p| contains_path(&ws_root, p))
            .ok_or_else(|| {
                (
                    StatusCode::FORBIDDEN,
                    format!("Audio track path '{}' escapes isolated workspace", tr.path),
                )
            })?;
        audio_tracks.push(crate::engine::video_export::AudioTrackSpec {
            path: p,
            start_s: tr.start_s,
            volume: tr.volume,
        });
    }

    let use_jolteon = req
        .backend
        .as_deref()
        .is_some_and(|b| b.eq_ignore_ascii_case("jolteon") || b.eq_ignore_ascii_case("jolteon_cpu"));
    let backend = if use_jolteon {
        RenderBackend::JolteonCpu {
            path_traced: req.path_traced,
            spp: req.spp.unwrap_or(1).clamp(1, 32),
        }
    } else {
        RenderBackend::AetheriaWgpu
    };

    let mut reg = scene_registry()
        .lock()
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Unified scene registry lock poisoned".to_string()))?;
    let scene = reg.get_mut(&req.scene_id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("Unknown unified sceneId '{}'", req.scene_id),
        )
    })?;

    let frame0 = scene
        .evaluate_at(0.0)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let auto_target = compute_frame_target_yup(&frame0);
    let camera_start = build_studio_camera(
        req.camera_orbit_deg,
        req.camera_pitch_deg,
        req.camera_distance,
        req.camera_pan,
        auto_target,
    );
    let camera_end = req.camera_end_orbit_deg.map(|end_orbit| {
        build_studio_camera(
            end_orbit,
            req.camera_pitch_deg,
            req.camera_distance,
            req.camera_pan,
            auto_target,
        )
    });

    let vreq = crate::engine::video_export::UnifiedVideoRenderRequest {
        width: req.width.unwrap_or(720),
        height: req.height.unwrap_or(720),
        fps: req.fps.unwrap_or(24),
        duration_s: req.duration_s.unwrap_or(scene.motion_duration_s.max(2.0)),
        backend,
        clear_color: scene.visual_style.background_color,
        light_dir: Vec3::new(0.42, 0.74, 0.54).normalize(),
        camera_start,
        camera_end,
        audio_tracks,
        output_path,
    };

    if use_jolteon {
        scene
            .render_video_mp4(None, &vreq)
            .map_err(|e| (StatusCode::BAD_REQUEST, e))
    } else {
        let mut renderer_guard = cached_rig_renderer().lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unified wgpu renderer lock poisoned".to_string(),
            )
        })?;
        if renderer_guard.is_none() {
            let mut r = RigRenderer::new().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            r.set_render_profile(RenderProfile::NprV2);
            *renderer_guard = Some(r);
        }
        let renderer = renderer_guard.as_mut().ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unified wgpu renderer unavailable".to_string(),
            )
        })?;
        scene
            .render_video_mp4(Some(renderer), &vreq)
            .map_err(|e| (StatusCode::BAD_REQUEST, e))
    }
}

/// `POST /api/studio/unified/render-video` — Renders an animated 3D `UnifiedScene` directly to an
/// H.264 MP4 video via `aetheria-render` (`wgpu`) or `jolteon-cpu` + FFmpeg (+ optional audio tracks).
pub async fn handle_unified_render_video(
    Json(req): Json<UnifiedRenderVideoRequest>,
) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || render_registered_scene_video_sync(req)).await;
    match result {
        Ok(Ok(data)) => (StatusCode::OK, Json(json!({ "success": true, "data": data }))).into_response(),
        Ok(Err((status, err))) => (status, Json(json!({ "success": false, "error": err }))).into_response(),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified 3D video worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/export` — Exports glTF 2.0 `.glb` (rigged rest or posed frame),
/// validates roundtrip via `LoadedGltfModel`, and optionally saves inside the isolated workspace.
pub async fn handle_unified_export(Json(req): Json<UnifiedExportRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<(StatusCode, serde_json::Value), String> {
        let format = req
            .format
            .as_deref()
            .unwrap_or("glb")
            .trim()
            .to_ascii_lowercase();

        let bytes = {
            let reg = scene_registry()
                .lock()
                .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
            let scene = reg
                .get(&req.scene_id)
                .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;
            if format == "posed_glb" {
                scene.export_evaluated_frame_glb_bytes(req.time_s)?
            } else {
                scene.export_glb_bytes()?
            }
        };

        let loaded = LoadedGltfModel::load_from_bytes(&bytes, "unified_export.glb")
            .map_err(|e| format!("GLB roundtrip validation failed: {e}"))?;
        let mesh_count = loaded.meshes.len();
        let primitive_count: usize = loaded.meshes.iter().map(|m| m.primitives.len()).sum();

        if let Some(rel_out) = req
            .output_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ws_root = match resolve_workspace_root(req.workspace_dir.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    return Ok((
                        StatusCode::BAD_REQUEST,
                        json!({ "success": false, "error": e }),
                    ));
                }
            };
            let ws_str = ws_root.to_string_lossy().to_string();
            let target = match resolve_isolated_path(&ws_str, rel_out) {
                Ok(p) if contains_path(&ws_root, &p) => p,
                Ok(_) | Err(_) => {
                    return Ok((
                        StatusCode::FORBIDDEN,
                        json!({
                            "success": false,
                            "error": format!("Export path '{}' escapes isolated workspace", rel_out)
                        }),
                    ));
                }
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create export parent directory: {e}"))?;
            }
            std::fs::write(&target, &bytes)
                .map_err(|e| format!("Failed to write GLB export: {e}"))?;

            let resp = UnifiedExportResponse {
                scene_id: req.scene_id,
                format,
                byte_length: bytes.len(),
                mesh_count,
                primitive_count,
                validated: true,
                saved_path: Some(target.to_string_lossy().to_string()),
                glb_base64: None,
            };
            return Ok((StatusCode::OK, json!({ "success": true, "data": resp })));
        }

        let resp = UnifiedExportResponse {
            scene_id: req.scene_id,
            format,
            byte_length: bytes.len(),
            mesh_count,
            primitive_count,
            validated: true,
            saved_path: None,
            glb_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
        };
        Ok((StatusCode::OK, json!({ "success": true, "data": resp })))
    })
    .await;

    match result {
        Ok(Ok((status, val))) => (status, Json(val)).into_response(),
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified export worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/pick` — Performs exact perspective ray-triangle picking against
/// evaluated character meshes at `timeS` so clicking inside the Studio viewport selects a 3D part.
pub async fn handle_unified_pick(Json(req): Json<UnifiedPickRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedPickResponse, String> {
        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let frame = scene.evaluate_at(req.time_s)?;
        let auto_target = compute_frame_target_yup(&frame);
        let camera = build_studio_camera(
            req.camera_orbit_deg,
            req.camera_pitch_deg,
            req.camera_distance,
            req.camera_pan,
            auto_target,
        );
        let aspect = req.aspect.unwrap_or(384.0 / 448.0).clamp(0.25, 4.0);
        let forward = (camera.target - camera.eye).normalize_or_zero();
        let right = forward.cross(camera.up).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let half_h = (camera.fov_deg.to_radians() * 0.5).tan();
        let half_w = half_h * aspect;
        let ndc_x = req.u.clamp(0.0, 1.0) * 2.0 - 1.0;
        let ndc_y = 1.0 - req.v.clamp(0.0, 1.0) * 2.0;
        let ray_dir = (forward + right * (ndc_x * half_w) + up * (ndc_y * half_h)).normalize();

        let named_meshes: Vec<(&str, &aetheria_render::mesh::MeshData)> = scene
            .build_order
            .iter()
            .filter_map(|id| frame.parts.get(id).map(|p| (id.as_str(), &p.mesh_data)))
            .collect();
        let hit = pick_meshes_with_jolteon_bvh(&named_meshes, camera.eye, ray_dir);
        let (best_id, hit_point, distance) = match hit {
            Some((id, t)) => (
                Some(id),
                Some((camera.eye + ray_dir * t).to_array()),
                Some(t),
            ),
            None => (None, None, None),
        };
        Ok(UnifiedPickResponse {
            entity_id: best_id,
            hit_point,
            distance,
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response(),
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified pick worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/edit` — Live Transform Gizmo (Forma mesh translate/rotate/scale),
/// Material Core parameter inspection/re-baking, and editable `CharacterActionSequence` tracks.
pub async fn handle_unified_edit(Json(req): Json<UnifiedEditRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedEditResponse, String> {
        let mut reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get_mut(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let mut need_rebake = false;
        if let Some(ref eid) = req.entity_id {
            let forma_part = scene
                .entities
                .get(eid)
                .ok_or_else(|| format!("Unknown entityId '{eid}'"))?
                .forma_part
                .clone();
            let poly_arc = scene.session.get_poly_part(&forma_part)?;
            let mut poly = (*poly_arc).clone();
            let mut geom_changed = false;

            // Compute centroid in Forma Z-up space
            let mut cx = 0.0f64;
            let mut cy = 0.0f64;
            let mut cz = 0.0f64;
            if !poly.verts.is_empty() {
                for v in &poly.verts {
                    cx += v.x;
                    cy += v.y;
                    cz += v.z;
                }
                let inv = 1.0 / (poly.verts.len() as f64);
                cx *= inv;
                cy *= inv;
                cz *= inv;
            }
            let center = glam::DVec3::new(cx, cy, cz);

            if let Some([sx, sy, sz]) = req.scale {
                // Studio Y-up scale [sx, sy, sz] -> Forma Z-up [sx, sz, sy]
                let sc = glam::DVec3::new(
                    (sx as f64).clamp(0.2, 5.0),
                    (sz as f64).clamp(0.2, 5.0),
                    (sy as f64).clamp(0.2, 5.0),
                );
                for v in &mut poly.verts {
                    let p = glam::DVec3::new(v.x, v.y, v.z) - center;
                    let q = p * sc + center;
                    v.x = q.x;
                    v.y = q.y;
                    v.z = q.z;
                }
                geom_changed = true;
            }
            if let Some([rx, ry, rz]) = req.rotate_deg {
                // Studio Y-up Euler deg -> Forma Z-up rotation
                let rot = glam::DQuat::from_euler(
                    glam::EulerRot::XYZ,
                    (rx as f64).to_radians(),
                    -(rz as f64).to_radians(),
                    (ry as f64).to_radians(),
                );
                for v in &mut poly.verts {
                    let p = glam::DVec3::new(v.x, v.y, v.z) - center;
                    let q = rot * p + center;
                    v.x = q.x;
                    v.y = q.y;
                    v.z = q.z;
                }
                geom_changed = true;
            }
            if let Some([dx, dy, dz]) = req.translate {
                // Studio Y-up delta [dx, dy, dz] -> Forma Z-up [dx, -dz, dy]
                let dt = forma_core::math::Vec3::new(dx as f64, -(dz as f64), dy as f64);
                poly.translate(dt);
                geom_changed = true;
            }

            if let Some(ref mat_edit) = req.material {
                if poly.materials.is_empty() {
                    poly.materials.push(forma_core::mesh::Material {
                        name: eid.clone(),
                        ..Default::default()
                    });
                }
                for m in &mut poly.materials {
                    if let Some([r, g, b]) = mat_edit.base_color {
                        m.color = [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), m.color[3]];
                    }
                    if let Some(met) = mat_edit.metallic {
                        m.metallic = met.clamp(0.0, 1.0);
                    }
                    if let Some(rgh) = mat_edit.roughness {
                        m.roughness = rgh.clamp(0.04, 1.0);
                    }
                }
                // Ensure UVs exist before baking Material Core textures (e.g. if scene was built with bakeMaterials=false)
                let missing_uvs = poly.faces.is_empty()
                    || poly
                        .faces
                        .iter()
                        .any(|f| f.uvs.is_empty() || f.uvs.len() != f.verts.len());
                if missing_uvs {
                    let _ = forma_core::uv::unwrap_lscm(&mut poly, 45.0, 0.015);
                }
                // Update MaterialSystem live & propagate explicit roughness/metallic overrides into baked ORM channels
                let new_color = poly
                    .materials
                    .first()
                    .map(|m| [m.color[0], m.color[1], m.color[2]])
                    .unwrap_or([0.75, 0.75, 0.78]);
                let new_preset = mat_edit
                    .preset
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("woven_plain");
                let patch_doc = serde_json::json!({
                    "version": 1,
                    "materials": {
                        format!("m_edit_{eid}"): {
                            "preset": new_preset,
                            "params": {
                                "base_color": new_color
                            }
                        }
                    },
                    "bindings": [
                        { "select": { "part": eid }, "material": format!("m_edit_{eid}") }
                    ]
                });
                let mut patch_sys = material_lang::MaterialSystem::new();
                let registry = material_core::PresetRegistry::builtin();
                if material_lang::eval_material_doc(&mut patch_sys, &registry, &patch_doc.to_string()).is_ok() {
                    if let Ok(Some((mut maps, toon_ov))) =
                        crate::engine::forma_texture_painter::bake_part_with_material_system(
                            eid,
                            scene.entities.get(eid).and_then(|e| e.rig_group.as_deref()),
                            &poly,
                            [new_color[0], new_color[1], new_color[2], 1.0],
                            &patch_sys,
                            &registry,
                        )
                    {
                        if req.rebake_material {
                            // Remap linear ORM G (roughness) & B (metallic) around explicit slider overrides
                            // while preserving procedural micro-variation and AO (R).
                            let px_count = maps.orm.pixels.len() / 4;
                            if px_count > 0 && (mat_edit.roughness.is_some() || mat_edit.metallic.is_some()) {
                                let (mut sum_g, mut sum_b) = (0.0f32, 0.0f32);
                                for px in maps.orm.pixels.chunks_exact(4) {
                                    sum_g += px[1] as f32 / 255.0;
                                    sum_b += px[2] as f32 / 255.0;
                                }
                                let mean_g = sum_g / (px_count as f32);
                                let mean_b = sum_b / (px_count as f32);
                                for px in maps.orm.pixels.chunks_exact_mut(4) {
                                    if let Some(target_r) = mat_edit.roughness {
                                        let cur_g = px[1] as f32 / 255.0;
                                        let next_g = ((cur_g - mean_g) * 0.35 + target_r.clamp(0.04, 1.0))
                                            .clamp(0.04, 1.0);
                                        px[1] = (next_g * 255.0).round() as u8;
                                    }
                                    if let Some(target_m) = mat_edit.metallic {
                                        let cur_b = px[2] as f32 / 255.0;
                                        let next_b = ((cur_b - mean_b) * 0.25 + target_m.clamp(0.0, 1.0))
                                            .clamp(0.0, 1.0);
                                        px[2] = (next_b * 255.0).round() as u8;
                                    }
                                }
                            }
                            scene.baked_materials.insert(eid.clone(), (maps, toon_ov));
                        }
                    }
                } else {
                    need_rebake = req.rebake_material;
                }
                geom_changed = true;
            }

            if geom_changed {
                let mut mn = [f64::INFINITY; 3];
                let mut mx = [f64::NEG_INFINITY; 3];
                for v in &poly.verts {
                    mn[0] = mn[0].min(v.x);
                    mn[1] = mn[1].min(v.y);
                    mn[2] = mn[2].min(v.z);
                    mx[0] = mx[0].max(v.x);
                    mx[1] = mx[1].max(v.y);
                    mx[2] = mx[2].max(v.z);
                }
                scene.session.set_poly_part(&forma_part, poly)?;
                if let Some(ent) = scene.entities.get_mut(eid) {
                    ent.mesh_revision = ent.mesh_revision.saturating_add(1);
                    if mn[0].is_finite() {
                        ent.bounds = (mn, mx);
                    }
                }
                // Resync XPBD soft-body & Studio ClothBindingSpec when a cloth entity's geometry changes!
                let transform_edited =
                    req.translate.is_some() || req.rotate_deg.is_some() || req.scale.is_some();
                if transform_edited {
                    if let Some(parent_bone) = scene
                        .cloth_bindings
                        .get(eid)
                        .map(|c| c.parent_bone.clone())
                    {
                        let _ = scene.attach_cloth_entity(eid, &parent_bone, 0.20)?;
                    }
                }
            }
        }

        if need_rebake {
            let _ = scene.bake_materials()?;
        }

        let mut motion_frame_count = 0usize;
        if let Some(ref seq) = req.sequence {
            motion_frame_count = scene.apply_character_action_sequence(seq)?;
        }
        if let Some(ref kfs) = req.bone_keyframes {
            scene.bone_keyframes = kfs.clone();
        }
        if let Some(enable_ragdoll) = req.ragdoll_enabled {
            if enable_ragdoll {
                let _ = scene.enable_jolt_ragdoll()?;
            } else {
                scene.disable_jolt_ragdoll();
            }
        }

        let entities = summarize_entities(scene);
        let cloth_bindings: Vec<ClothBindingSpec> = scene.cloth_bindings.values().cloned().collect();
        let ragdoll_body_count = scene
            .jolt_ragdoll
            .as_ref()
            .map(|r| r.bone_bodies.len())
            .unwrap_or(0);
        Ok(UnifiedEditResponse {
            scene_id: req.scene_id,
            duration_sec: scene.motion_duration_s,
            entities,
            cloth_bindings,
            baked_material_count: scene.baked_materials.len(),
            motion_frame_count,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
            ragdoll_body_count,
            bone_keyframes: scene.bone_keyframes.clone(),
            motion_phase_tags: scene.motion_phase_tags.clone(),
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response(),
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified edit worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

/// `POST /api/studio/unified/mesh` — Returns evaluated Y-up mesh buffers, per-part PBR scalars,
/// live body capsules, and pinned cloth targets for Studio's 60fps WebGL2 + `tinyNeDO` viewport.
pub async fn handle_unified_mesh(Json(req): Json<UnifiedMeshRequest>) -> impl IntoResponse {
    let result = tokio::task::spawn_blocking(move || -> Result<UnifiedMeshResponse, String> {
        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

        let frame = scene.evaluate_at(req.time_s)?;
        let rest_poses = scene
            .rig
            .as_ref()
            .map(|r| r.evaluate())
            .transpose()?
            .unwrap_or_default();
        let body_capsules = UnifiedScene::compute_body_capsules_yup(&frame.poses);

        let mut parts = Vec::with_capacity(scene.build_order.len());
        for id in &scene.build_order {
            let Some(part) = frame.parts.get(id) else {
                continue;
            };
            let nv = part.mesh_data.vertices.len();
            let mut positions = Vec::with_capacity(nv * 3);
            let mut normals = Vec::with_capacity(nv * 3);
            let mut sum = [0.0f32; 3];
            for v in &part.mesh_data.vertices {
                positions.extend_from_slice(&v.pos);
                normals.extend_from_slice(&v.normal);
                sum[0] += v.pos[0];
                sum[1] += v.pos[1];
                sum[2] += v.pos[2];
            }
            let inv = if nv > 0 { 1.0 / (nv as f32) } else { 0.0 };
            let centroid = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
            parts.push(UnifiedMeshPartSnapshot {
                id: id.clone(),
                positions,
                normals,
                indices: part.mesh_data.indices.clone(),
                base_color: part.base_color,
                metallic: part.metallic,
                roughness: part.roughness,
                is_cloth: scene.cloth_bindings.contains_key(id),
                centroid,
            });
        }

        // Compute live Y-up pin targets for every attached cloth entity so browser tinyNeDO follows bone motion.
        let mut cloth_pin_targets = BTreeMap::new();
        for (cid, spec) in &scene.cloth_bindings {
            let delta_z = match (
                frame.poses.get(&spec.parent_bone),
                rest_poses.get(&spec.parent_bone),
            ) {
                (Some(cur), Some(rest)) => cur.world_head - rest.world_head,
                _ => Vec3::ZERO,
            };
            let delta_yup = crate::engine::bridges::forma_bridge::z_up_to_y_up(
                forma_core::math::Vec3::new(delta_z.x as f64, delta_z.y as f64, delta_z.z as f64),
            );
            let targets: Vec<[f32; 3]> = spec
                .pinned_vertices
                .iter()
                .filter_map(|&vi| spec.rest_positions_yup.get(vi).copied())
                .map(|p| [p[0] + delta_yup[0], p[1] + delta_yup[1], p[2] + delta_yup[2]])
                .collect();
            cloth_pin_targets.insert(cid.clone(), targets);
        }

        Ok(UnifiedMeshResponse {
            scene_id: req.scene_id,
            time_s: frame.time_s,
            parts,
            body_capsules,
            cloth_pin_targets,
        })
    })
    .await;

    match result {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response(),
        Ok(Err(err)) => {
            let status = if err.starts_with("Unknown unified sceneId") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "success": false, "error": err }))).into_response()
        }
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified mesh worker failed: {join_err}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use crate::handle_local_request;
    use crate::server_auth::server_auth_header;
    use base64::Engine as _;

    fn json_auth_headers() -> Vec<(String, String)> {
        vec![
            ("authorization".to_string(), server_auth_header()),
            ("content-type".to_string(), "application/json".to_string()),
        ]
    }

    #[tokio::test]
    async fn unified_studio_http_build_evaluate_render_export_and_isolation() {
        // 0. Production guard: missing `constructionIr` without `useDemoFixture: true` MUST be rejected
        // (zero silent fallback to hardcoded canonical humanoid).
        let missing_ir_payload = serde_json::json!({
            "objectId": "studio_hero",
            "conditionTorso": true,
            "bakeMaterials": false
        });
        let (st_missing, _, body_missing) = handle_local_request(
            "POST",
            "/api/studio/unified/build",
            json_auth_headers(),
            Some(missing_ir_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(
            st_missing,
            400,
            "production build without constructionIr must return 400: {}",
            String::from_utf8_lossy(&body_missing)
        );
        let err_json: serde_json::Value = serde_json::from_slice(&body_missing).unwrap();
        assert_eq!(err_json["success"], false);
        assert!(
            err_json["error"]
                .as_str()
                .unwrap_or("")
                .contains("constructionIr"),
            "error must explicitly mention missing constructionIr: {err_json}"
        );

        // 0b. Production build with an explicit non-humanoid ConstructionIr succeeds with exact custom parts
        // and does NOT inject a default humanoid walk sequence.
        let custom_ir_payload = serde_json::json!({
            "objectId": "studio_beacon",
            "bakeMaterials": false,
            "constructionIr": {
                "objectId": "studio_beacon",
                "description": "Custom 2-part geometric beacon",
                "unit": "m",
                "materials": {
                    "alloy": { "color": [0.7, 0.72, 0.78], "metallic": 0.85, "roughness": 0.25 }
                },
                "components": [
                    {
                        "id": "base",
                        "role": "base",
                        "geometry": { "kind": "primitive", "primitive": "cylinder", "dims": [0.35, 0.35, 0.20], "segments": 16 },
                        "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.10] },
                        "material": "alloy",
                        "rigGroup": "root"
                    },
                    {
                        "id": "spire",
                        "role": "spire",
                        "parent": "base",
                        "geometry": { "kind": "primitive", "primitive": { "cone": { "top_ratio": 0.2 } }, "dims": [0.18, 0.18, 0.75], "segments": 16 },
                        "placement": { "mode": "onTopOf", "target": "base", "gap": 0.0 },
                        "material": "alloy",
                        "rigGroup": "spire"
                    }
                ]
            }
        });
        let (st_custom, _, body_custom) = handle_local_request(
            "POST",
            "/api/studio/unified/build",
            json_auth_headers(),
            Some(custom_ir_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(
            st_custom,
            200,
            "custom ConstructionIr build failed: {}",
            String::from_utf8_lossy(&body_custom)
        );
        let custom_json: serde_json::Value = serde_json::from_slice(&body_custom).unwrap();
        assert_eq!(custom_json["data"]["entities"].as_array().unwrap().len(), 2);
        assert_eq!(custom_json["data"]["motionFrameCount"].as_u64().unwrap(), 0);
        assert!(custom_json["data"]["sequence"]["sequence"].as_array().unwrap().is_empty());

        // 1. Explicit opt-in demo fixture (`useDemoFixture: true`) with Hullyeah conditioning + fast no-bake smoke
        let build_payload = serde_json::json!({
            "objectId": "studio_hero",
            "useDemoFixture": true,
            "conditionTorso": true,
            "bakeMaterials": false
        });
        let (st, _, body) = handle_local_request(
            "POST",
            "/api/studio/unified/build",
            json_auth_headers(),
            Some(build_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 200, "build response: {}", String::from_utf8_lossy(&body));
        let build_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(build_json["success"], true);
        let scene_id = build_json["data"]["sceneId"].as_str().unwrap().to_string();
        assert_eq!(build_json["data"]["entities"].as_array().unwrap().len(), 17);
        assert!(build_json["data"]["rigHygiene"]["passed"].as_bool().unwrap());
        assert!(build_json["data"]["rigHygiene"]["boneCount"].as_u64().unwrap() >= 14);
        assert!(build_json["data"]["rigHygiene"]["bindingCount"].as_u64().unwrap() >= 15);
        assert_eq!(build_json["data"]["rigHygiene"]["nonUnitWeightVertices"].as_u64().unwrap(), 0);
        let torso_ent = build_json["data"]["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "torso")
            .expect("torso entity");
        assert!(torso_ent["conditioningProvenance"]["outputVerts"].as_u64().unwrap() > 0);
        assert!(torso_ent["conditioningProvenance"]["preservedUvs"].is_boolean());
        assert_eq!(torso_ent["conditioningProvenance"]["preservedMaterials"], true);
        assert_eq!(build_json["data"]["clothBindings"].as_array().unwrap().len(), 1);
        assert_eq!(build_json["data"]["clothBindings"][0]["entityId"], "cloak");
        assert!(!build_json["data"]["clothBindings"][0]["pinnedVertices"].as_array().unwrap().is_empty());
        assert!(!build_json["data"]["clothBindings"][0]["restPositionsYup"].as_array().unwrap().is_empty());
        assert!(!build_json["data"]["clothBindings"][0]["indices"].as_array().unwrap().is_empty());
        assert!(
            !build_json["data"]["sequence"]["sequence"].as_array().unwrap().is_empty(),
            "build response must return active compiled CharacterActionSequence"
        );
        let cloak_y0 = build_json["data"]["clothBindings"][0]["restPositionsYup"][0][1]
            .as_f64()
            .unwrap();

        // 2. Evaluate at t=0.0 and t=1.5 with Jolt physics + XPBD cloth stepping
        let eval_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 1.5,
            "stepPhysics": true,
            "stepCloth": true,
            "horizontalVel": [0.0, 0.0, 0.8]
        });
        let (st, _, body) = handle_local_request(
            "POST",
            "/api/studio/unified/evaluate",
            json_auth_headers(),
            Some(eval_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 200, "evaluate response: {}", String::from_utf8_lossy(&body));
        let eval_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(eval_json["success"], true);
        assert_eq!(eval_json["data"]["partCount"], 17);
        assert!(eval_json["data"]["bonePoses"]["root"].is_object());
        assert!(eval_json["data"]["clothMaxDisplacement"].as_f64().unwrap() > 0.0);
        assert!(!eval_json["data"]["bodyCapsules"].as_array().unwrap().is_empty());

        // 3. Render PNG preview frame via wgpu backend
        let render_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 1.5,
            "width": 128,
            "height": 128,
            "backend": "wgpu",
            "cameraOrbitDeg": 20.0
        });
        let (st, _, body) = handle_local_request(
            "POST",
            "/api/studio/unified/render",
            json_auth_headers(),
            Some(render_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 200, "render response: {}", String::from_utf8_lossy(&body));
        let render_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(render_json["success"], true);
        let png_bytes = base64::engine::general_purpose::STANDARD
            .decode(render_json["data"]["pngBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(&png_bytes[0..4], b"\x89PNG");

        // 3b. Render second frame via cached RigRenderer to prove device reuse works cleanly
        let render_payload_2 = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 2.0,
            "width": 128,
            "height": 128,
            "backend": "wgpu",
            "cameraOrbitDeg": -25.0
        });
        let (st2, _, body2) = handle_local_request(
            "POST",
            "/api/studio/unified/render",
            json_auth_headers(),
            Some(render_payload_2.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st2, 200, "second render response: {}", String::from_utf8_lossy(&body2));
        let render_json_2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
        let png_bytes_2 = base64::engine::general_purpose::STANDARD
            .decode(render_json_2["data"]["pngBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(&png_bytes_2[0..4], b"\x89PNG");
        assert_ne!(png_bytes, png_bytes_2, "second camera angle/time frame must differ");

        // 3c. Interactive 3D ray picking at viewport center hits a character part
        let pick_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 0.0,
            "u": 0.5,
            "v": 0.5,
            "aspect": 1.0,
            "cameraOrbitDeg": 0.0,
            "cameraPitchDeg": 5.0,
            "cameraDistance": 3.0,
            "cameraPan": [0.0, 0.0]
        });
        let (st_pick, _, body_pick) = handle_local_request(
            "POST",
            "/api/studio/unified/pick",
            json_auth_headers(),
            Some(pick_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_pick, 200, "pick response: {}", String::from_utf8_lossy(&body_pick));
        let pick_json: serde_json::Value = serde_json::from_slice(&body_pick).unwrap();
        assert!(
            pick_json["data"]["entityId"].as_str().is_some(),
            "center viewport ray must pick a 3D character entity: {pick_json}"
        );

        // 3d. Live Transform Gizmo (resyncs XPBD cloth!) + Material ORM Re-Bake (with UV unwrap)
        let edit_payload = serde_json::json!({
            "sceneId": scene_id,
            "entityId": "cloak",
            "translate": [0.0, 0.12, 0.0],
            "material": {
                "baseColor": [0.15, 0.45, 0.82],
                "metallic": 0.80,
                "roughness": 0.25,
                "preset": "draped_weave"
            },
            "rebakeMaterial": true
        });
        let (st_edit, _, body_edit) = handle_local_request(
            "POST",
            "/api/studio/unified/edit",
            json_auth_headers(),
            Some(edit_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_edit, 200, "edit response: {}", String::from_utf8_lossy(&body_edit));
        let edit_json: serde_json::Value = serde_json::from_slice(&body_edit).unwrap();
        let cloak_after = edit_json["data"]["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "cloak")
            .expect("cloak entity after edit");
        assert!(cloak_after["meshRevision"].as_u64().unwrap() >= 2);
        assert!((cloak_after["roughness"].as_f64().unwrap() - 0.25).abs() < 1e-3);
        assert_eq!(cloak_after["hasBakedMaterial"], true);
        let cloak_y1 = edit_json["data"]["clothBindings"][0]["restPositionsYup"][0][1]
            .as_f64()
            .unwrap();
        assert!(
            (cloak_y1 - cloak_y0 - 0.12).abs() < 0.02,
            "Transform gizmo on cloth entity must resync XPBD/ClothBindingSpec rest mesh (y0={cloak_y0:.3}, y1={cloak_y1:.3})"
        );
        // Verify baked ORM map channels G (roughness ~0.25) & B (metallic ~0.80) reflect Material Inspector overrides
        {
            let reg = super::scene_registry().lock().unwrap();
            let sc = reg.get(&scene_id).unwrap();
            let (maps, _) = sc.baked_materials.get("cloak").expect("rebaked cloak maps");
            let n = (maps.orm.pixels.len() / 4).max(1) as f32;
            let mean_g: f32 = maps.orm.pixels.chunks_exact(4).map(|p| p[1] as f32 / 255.0).sum::<f32>() / n;
            let mean_b: f32 = maps.orm.pixels.chunks_exact(4).map(|p| p[2] as f32 / 255.0).sum::<f32>() / n;
            assert!((mean_g - 0.25).abs() < 0.08, "ORM roughness channel must reflect edit (mean_g={mean_g:.3})");
            assert!((mean_b - 0.80).abs() < 0.08, "ORM metallic channel must reflect edit (mean_b={mean_b:.3})");
        }

        // 3e. Evaluated mesh snapshot for 60fps client-side WebGL2 + live tinyNeDO viewport
        let mesh_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 1.2
        });
        let (st_mesh, _, body_mesh) = handle_local_request(
            "POST",
            "/api/studio/unified/mesh",
            json_auth_headers(),
            Some(mesh_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_mesh, 200, "mesh response: {}", String::from_utf8_lossy(&body_mesh));
        let mesh_json: serde_json::Value = serde_json::from_slice(&body_mesh).unwrap();
        let mesh_parts = mesh_json["data"]["parts"].as_array().unwrap();
        assert_eq!(mesh_parts.len(), 17);
        let cloak_mesh = mesh_parts.iter().find(|p| p["id"] == "cloak").expect("cloak mesh part");
        assert_eq!(cloak_mesh["isCloth"], true);
        assert!(!cloak_mesh["positions"].as_array().unwrap().is_empty());
        assert!(!mesh_json["data"]["clothPinTargets"]["cloak"].as_array().unwrap().is_empty());

        // 3f. Transparent background PNG (`MVC §2.6`), per-bone keyframe track (`MVC §2.7`), and Jolt Ragdoll toggle (`MVC §2.4`)
        let tr_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 0.5,
            "width": 96,
            "height": 96,
            "backend": "wgpu",
            "transparentBackground": true
        });
        let (st_tr, _, body_tr) = handle_local_request(
            "POST",
            "/api/studio/unified/render",
            json_auth_headers(),
            Some(tr_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_tr, 200, "transparent render response: {}", String::from_utf8_lossy(&body_tr));
        let tr_json: serde_json::Value = serde_json::from_slice(&body_tr).unwrap();
        let tr_png = base64::engine::general_purpose::STANDARD
            .decode(tr_json["data"]["pngBase64"].as_str().unwrap())
            .unwrap();
        let (_tr_w, _tr_h, tr_rgba) =
            aetheria_render::decode_rgba_image(&tr_png).expect("decode transparent PNG");
        assert_eq!(
            tr_rgba[3], 0,
            "transparentBackground=true must produce alpha=0 background pixels"
        );
        assert!(
            tr_rgba.chunks_exact(4).any(|p| p[3] == 255),
            "transparentBackground=true must keep opaque character foreground pixels"
        );

        let kf_rag_payload = serde_json::json!({
            "sceneId": scene_id,
            "boneKeyframes": [
                { "bone": "head", "timeS": 0.0, "rotationDeg": [0.0, 0.0, 0.0] },
                { "bone": "head", "timeS": 1.0, "rotationDeg": [0.0, 0.0, 42.0] }
            ],
            "ragdollEnabled": true
        });
        let (st_kr, _, body_kr) = handle_local_request(
            "POST",
            "/api/studio/unified/edit",
            json_auth_headers(),
            Some(kf_rag_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_kr, 200, "ragdoll+keyframe edit: {}", String::from_utf8_lossy(&body_kr));
        let kr_json: serde_json::Value = serde_json::from_slice(&body_kr).unwrap();
        assert_eq!(kr_json["data"]["ragdollEnabled"], true);
        assert!(kr_json["data"]["ragdollBodyCount"].as_u64().unwrap() >= 12);
        assert_eq!(kr_json["data"]["boneKeyframes"].as_array().unwrap().len(), 2);

        let eval_rag_payload = serde_json::json!({
            "sceneId": scene_id,
            "timeS": 1.0,
            "stepPhysics": true,
            "stepCloth": false
        });
        let (st_er, _, body_er) = handle_local_request(
            "POST",
            "/api/studio/unified/evaluate",
            json_auth_headers(),
            Some(eval_rag_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_er, 200);
        let er_json: serde_json::Value = serde_json::from_slice(&body_er).unwrap();
        assert_eq!(er_json["data"]["ragdollEnabled"], true);

        // Disable ragdoll before exporting rigged rest GLB
        let dis_rag_payload = serde_json::json!({
            "sceneId": scene_id,
            "ragdollEnabled": false
        });
        let (st_dr, _, _) = handle_local_request(
            "POST",
            "/api/studio/unified/edit",
            json_auth_headers(),
            Some(dis_rag_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st_dr, 200);

        // 4. Export validated GLB bytes
        let export_payload = serde_json::json!({
            "sceneId": scene_id,
            "format": "glb"
        });
        let (st, _, body) = handle_local_request(
            "POST",
            "/api/studio/unified/export",
            json_auth_headers(),
            Some(export_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 200, "export response: {}", String::from_utf8_lossy(&body));
        let export_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(export_json["success"], true);
        assert_eq!(export_json["data"]["validated"], true);
        let glb_bytes = base64::engine::general_purpose::STANDARD
            .decode(export_json["data"]["glbBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(&glb_bytes[0..4], b"glTF");

        // 5. Workspace isolation check: path traversal must be rejected with HTTP 403
        let tmp_ws = std::env::temp_dir().join("aetheria_unified_export_test_ws");
        let _ = std::fs::create_dir_all(&tmp_ws);
        let escape_payload = serde_json::json!({
            "sceneId": scene_id,
            "format": "glb",
            "workspaceDir": tmp_ws.to_string_lossy(),
            "outputPath": "../escaped_character.glb"
        });
        let (st, _, _body) = handle_local_request(
            "POST",
            "/api/studio/unified/export",
            json_auth_headers(),
            Some(escape_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 403, "workspace escape must be rejected with 403");

        // 6. Valid isolated export inside tmp workspace succeeds
        let safe_payload = serde_json::json!({
            "sceneId": scene_id,
            "format": "glb",
            "workspaceDir": tmp_ws.to_string_lossy(),
            "outputPath": "exports/hero.glb"
        });
        let (st, _, body) = handle_local_request(
            "POST",
            "/api/studio/unified/export",
            json_auth_headers(),
            Some(safe_payload.to_string().into_bytes()),
        )
        .await;
        assert_eq!(st, 200, "safe export failed: {}", String::from_utf8_lossy(&body));
        assert!(tmp_ws.join("exports").join("hero.glb").is_file());
        let _ = std::fs::remove_dir_all(&tmp_ws);
    }
}
