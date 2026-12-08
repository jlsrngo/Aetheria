//! HTTP/IPC Studio Bridge for [`UnifiedScene`] (`AT-11` & `AT-12`).
//!
//! Exposes stateful Construction -> Forma -> Hullyeah -> BoneDry/RigCore -> Motion/Jolt/XPBD
//! -> Material Core -> `wgpu`/`Jolteon` Render & `.glb` Export endpoints under `/api/studio/unified/*`
//! with strict `contains_path` / `resolve_isolated_path` workspace isolation.

use crate::paths::{contains_path, gen_id, resolve_workspace_root};
use crate::studio::unified_scene::{
    BodyCapsuleSummary, CharacterActionKind, CharacterActionSequence, CharacterActionStep,
    ClothBindingSpec, RenderBackend, UnifiedScene,
};
use crate::studio::universal_construction::ConstructionIr;
use crate::tool::path_guard::resolve_isolated_path;
use aetheria_render::camera::Camera3D;
use aetheria_render::gltf_model::LoadedGltfModel;
use aetheria_render::parametric::hullyeah_bridge::{ConditioningOp, ConditioningProvenance};
use aetheria_render::renderer::RigRenderer;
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

fn cached_rig_renderer() -> &'static Mutex<Option<RigRenderer>> {
    static RENDERER: OnceLock<Mutex<Option<RigRenderer>>> = OnceLock::new();
    RENDERER.get_or_init(|| Mutex::new(None))
}

fn default_mvc_action_sequence(actor: &str) -> CharacterActionSequence {
    CharacterActionSequence {
        actor: actor.to_string(),
        duration: 4.0,
        sequence: vec![
            CharacterActionStep {
                action: CharacterActionKind::Idle,
                start: 0.0,
                end: 0.6,
                speed: None,
                direction: None,
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::Walk,
                start: 0.6,
                end: 2.0,
                speed: Some(1.15),
                direction: Some([0.0, 1.0, 0.0]),
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::Stop,
                start: 2.0,
                end: 2.5,
                speed: None,
                direction: None,
                target_direction: None,
            },
            CharacterActionStep {
                action: CharacterActionKind::LookAt,
                start: 2.5,
                end: 3.2,
                speed: None,
                direction: None,
                target_direction: Some([1.0, 0.0, 0.25]),
            },
            CharacterActionStep {
                action: CharacterActionKind::RaiseHand,
                start: 3.2,
                end: 4.0,
                speed: None,
                direction: None,
                target_direction: None,
            },
        ],
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedBuildRequest {
    pub scene_id: Option<String>,
    pub object_id: Option<String>,
    /// Optional structured `ConstructionIr` planned by AI/user (arbitrary character/creature/prop).
    pub construction_ir: Option<ConstructionIr>,
    /// Optional natural-language prompt compiled into `ConstructionIr` + `CharacterActionSequence`.
    pub prompt: Option<String>,
    /// Optional inline Material Core JSON document overriding auto-synthesized materials.
    pub material_doc: Option<String>,
    #[serde(default = "default_true")]
    pub condition_torso: bool,
    #[serde(default = "default_true")]
    pub bake_materials: bool,
    pub sequence: Option<CharacterActionSequence>,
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedBuildResponse {
    pub scene_id: String,
    pub object_id: String,
    pub duration_sec: f32,
    pub entities: Vec<UnifiedEntitySummary>,
    pub rig_hygiene: RigHygieneReport,
    pub cloth_bindings: Vec<ClothBindingSpec>,
    pub baked_material_count: usize,
    pub motion_frame_count: usize,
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

fn build_camera_for_orbit(orbit_deg: f32) -> Camera3D {
    let rad = orbit_deg.to_radians();
    let dist = 3.1f32;
    let target = Vec3::new(0.0, 0.95, 0.0);
    let pos = Vec3::new(rad.sin() * dist, 1.32, rad.cos() * dist);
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
        let (mut scene, planned_seq) = if let Some(ref ir) = req.construction_ir {
            let s = UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
                ir,
                req.material_doc.as_deref(),
            )?;
            (s, None)
        } else if let Some(ref prompt) = req.prompt.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            let (s, seq) = UnifiedScene::build_from_prompt(prompt, Some(&object_id))?;
            (s, Some(seq))
        } else {
            (UnifiedScene::build_canonical_humanoid(&object_id)?, None)
        };
        if let Some(ref mat_doc) = req.material_doc {
            if req.construction_ir.is_none() {
                scene.set_material_doc(mat_doc)?;
            }
        }
        if req.condition_torso && scene.entities.contains_key("torso") {
            let _ = scene.condition_part_with_hullyeah(
                "torso",
                ConditioningOp::Repair {
                    weld_eps: 1e-4,
                    max_hole_edges: 16,
                },
            )?;
        }
        let seq = req
            .sequence
            .or(planned_seq)
            .unwrap_or_else(|| default_mvc_action_sequence(&scene.object_id));
        let motion_frame_count = scene.apply_character_action_sequence(&seq)?;
        let baked_material_count = if req.bake_materials {
            scene.bake_materials()?
        } else {
            0
        };
        let rig_hygiene = scene.lint_rig_hygiene()?;
        let entities: Vec<UnifiedEntitySummary> = scene
            .build_order
            .iter()
            .filter_map(|id| scene.entities.get(id))
            .map(|e| UnifiedEntitySummary {
                id: e.id.clone(),
                part_type: e.role.clone(),
                parent: e.parent_id.clone(),
                rig_group: e.rig_group.clone(),
                mesh_revision: e.mesh_revision,
                conditioning_provenance: e.conditioning_provenance.clone(),
                bounds_min: e.bounds.0,
                bounds_max: e.bounds.1,
                has_baked_material: scene.baked_materials.contains_key(&e.id),
            })
            .collect();
        let cloth_bindings: Vec<ClothBindingSpec> = scene.cloth_bindings.values().cloned().collect();
        let resp = UnifiedBuildResponse {
            scene_id: scene_id.clone(),
            object_id: scene.object_id.clone(),
            duration_sec: scene.motion_duration_s,
            entities,
            rig_hygiene,
            cloth_bindings,
            baked_material_count,
            motion_frame_count,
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

        let camera = build_camera_for_orbit(req.camera_orbit_deg);
        let clear = [0.10, 0.12, 0.16, 1.0];
        let light_dir = Vec3::new(0.45, 0.78, 0.42).normalize();

        let reg = scene_registry()
            .lock()
            .map_err(|_| "Unified scene registry lock poisoned".to_string())?;
        let scene = reg
            .get(&req.scene_id)
            .ok_or_else(|| format!("Unknown unified sceneId '{}'", req.scene_id))?;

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
                *renderer_guard = Some(RigRenderer::new()?);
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
        // 1. Build canonical humanoid with Hullyeah conditioning + fast no-bake smoke
        let build_payload = serde_json::json!({
            "objectId": "studio_hero",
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
