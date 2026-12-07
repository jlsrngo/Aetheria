//! Unified 4-Kernel Compositional Bridge for LLM & Studio (`compositional_kernel.rs`).
//!
//! Connects all pure-CPU kernels in one causal pipeline:
//! 1. **Forma** (`forma-lang` -> `forma-core`) for 3D geometry (`PolyMesh`)
//! 2. **Rig** (`rig-lang` -> `rig-core`) for arbitrary skeleton DAG, IK/drivers & DQS skinning
//! 3. **Motion** (`motion-lang` -> `motion-core`) driving Rig pose transforms deterministically
//! 4. **Material** (`material-lang` -> `material-core`) for 3D geometry-aware PBR/toon texture baking
//! and bridges deformed skinned meshes into `aetheria-render::rig_core_bridge`.

use crate::studio::forma_texture_painter::bake_part_with_material_system;
use forma_lang::session::new_sandboxed_forma_scene;
use aetheria_render::rig_core_bridge::build_skinned_mesh_data_with_poses;
use axum::{http::StatusCode, response::IntoResponse, Json};
use forma_core::PolyMesh;
use forma_lang::{eval_script as eval_forma_script, Dialect as FormaDialect, SPEC_PIPE_GBNF};
use material_core::PresetRegistry;
use material_lang::{eval_material_doc, MaterialSystem, SPEC_MATERIAL_GBNF};
use motion_core::SimulationWorld;
use motion_lang::{eval_motion_json, SPEC_MOTION_GBNF};
use rig_core::RigSystem;
use rig_lang::{eval_rig_script, eval_rig_script_with_meshes, RigObservation, SPEC_RIG_GBNF};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// All four formal GBNF grammars exposed to the LLM / constrained decoder.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionalGrammars {
    pub forma_gbnf: String,
    pub rig_gbnf: String,
    pub motion_gbnf: String,
    #[serde(default)]
    pub material_gbnf: String,
}

pub fn get_compositional_grammars() -> CompositionalGrammars {
    CompositionalGrammars {
        forma_gbnf: SPEC_PIPE_GBNF.to_string(),
        rig_gbnf: SPEC_RIG_GBNF.to_string(),
        motion_gbnf: SPEC_MOTION_GBNF.to_string(),
        material_gbnf: SPEC_MATERIAL_GBNF.to_string(),
    }
}

/// Request payload for unified multi-kernel transactional evaluation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionalSceneRequest {
    /// Optional Forma-Pipe script generating named 3D `PolyMesh` parts.
    pub forma_script: Option<String>,
    /// Optional Rig-Pipe script defining arbitrary skeleton, drivers, IK, and mesh bindings.
    pub rig_script: Option<String>,
    /// Optional Universal Motion JSON document evaluated into a `SimulationWorld` and applied to Rig.
    pub motion_json: Option<serde_json::Value>,
    /// Optional Material-Pipe JSON document evaluated and baked against Forma geometry.
    #[serde(default)]
    pub material_doc: Option<serde_json::Value>,
    /// Sample time in seconds for baking & sampling the motion simulation (default: 0.5s).
    pub sample_time_s: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormaPartSummary {
    pub name: String,
    pub vertex_count: usize,
    pub face_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinnedMeshSummary {
    pub part_name: String,
    pub vertex_count: usize,
    pub triangle_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionEvalSummary {
    pub baked_frames: usize,
    pub sample_time_s: f32,
    pub sampled_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionalSceneResponse {
    pub forma_parts: Vec<FormaPartSummary>,
    pub rig_observation: Option<RigObservation>,
    pub skinned_render_meshes: Vec<SkinnedMeshSummary>,
    pub motion_summary: Option<MotionEvalSummary>,
    #[serde(default)]
    pub motion_applied_bones: Vec<String>,
    #[serde(default)]
    pub baked_materials: Vec<String>,
}

/// Evaluates Forma -> Rig -> Motion (applied to Rig) -> Skin Deformation -> Material Core transactionally.
pub fn evaluate_compositional_scene(
    req: &CompositionalSceneRequest,
) -> Result<CompositionalSceneResponse, String> {
    let mut meshes: BTreeMap<String, PolyMesh> = BTreeMap::new();
    let mut forma_parts = Vec::new();

    // 1. Forma Geometry Kernel (sandboxed + KernelProfile::Enhanced)
    if let Some(ref script) = req.forma_script {
        if !script.trim().is_empty() {
            let mut scene = new_sandboxed_forma_scene();
            let _obs = eval_forma_script(&mut scene, FormaDialect::Pipe, script)?;
            for name in scene.part_names() {
                let mesh_arc = scene
                    .get_part(&name)
                    .map_err(|e| format!("forma part lookup error: {e}"))?;
                forma_parts.push(FormaPartSummary {
                    name: name.clone(),
                    vertex_count: mesh_arc.verts.len(),
                    face_count: mesh_arc.faces.len(),
                });
                meshes.insert(name, (**mesh_arc).clone());
            }
        }
    }

    // 2. Rig Kernel Setup (without double-evaluating after Motion)
    let mut rig = RigSystem::new();
    let mut rig_observation = None;
    if let Some(ref script) = req.rig_script {
        if !script.trim().is_empty() {
            rig_observation = Some(if meshes.is_empty() {
                eval_rig_script(&mut rig, script)?
            } else {
                eval_rig_script_with_meshes(&mut rig, script, &meshes)?
            });
        }
    }

    // 3. Motion & Physics Kernel -> feed evaluated poses directly into RigSystem
    let mut motion_summary = None;
    let mut motion_applied_bones = Vec::new();
    if let Some(ref motion_val) = req.motion_json {
        let raw = serde_json::to_string(motion_val)
            .map_err(|e| format!("motion_json serialize error: {e}"))?;
        let mut world = eval_motion_json(&raw)?;
        let sample_t = req.sample_time_s.unwrap_or(0.5).max(0.0);
        let bake_dur = sample_t.max(1.0);
        let baked_frames = world.bake(bake_dur);
        let sampled = world.sample_interpolated(sample_t);
        if let Some(ref snap) = sampled {
            let pose_map = SimulationWorld::snapshot_to_pose_map(snap);
            motion_applied_bones = rig.apply_bone_poses(&pose_map);
        }
        motion_summary = Some(MotionEvalSummary {
            baked_frames,
            sample_time_s: sample_t,
            sampled_ok: sampled.is_some(),
        });
    }

    // 4. Single-pass Rig Evaluation & DQS Skinning into Render MeshData
    let mut skinned_render_meshes = Vec::new();
    if !rig.bindings.is_empty() && !meshes.is_empty() {
        let poses = rig.evaluate()?;
        for part_name in rig.bindings.keys() {
            if let Some(poly) = meshes.get(part_name) {
                let md = build_skinned_mesh_data_with_poses(poly, &rig, &poses, part_name, true)?;
                skinned_render_meshes.push(SkinnedMeshSummary {
                    part_name: part_name.clone(),
                    vertex_count: md.vertices.len(),
                    triangle_count: md.indices.len() / 3,
                });
            }
        }
    }

    // 5. Material Core Synthesis & Baking onto Forma PolyMeshes
    let mut baked_materials = Vec::new();
    if let Some(ref mat_val) = req.material_doc {
        let raw_mat = serde_json::to_string(mat_val)
            .map_err(|e| format!("material_doc serialize error: {e}"))?;
        let mut mat_sys = MaterialSystem::new();
        let registry = PresetRegistry::builtin();
        eval_material_doc(&mut mat_sys, &registry, &raw_mat)?;
        for (part_name, poly) in &meshes {
            let base_rgba = poly
                .faces
                .first()
                .and_then(|f| poly.materials.get(f.mat_id as usize))
                .map(|m| m.color)
                .unwrap_or([0.8, 0.8, 0.8, 1.0]);
            if bake_part_with_material_system(part_name, None, poly, base_rgba, &mat_sys, &registry)?
                .is_some()
            {
                baked_materials.push(part_name.clone());
            }
        }
    }

    Ok(CompositionalSceneResponse {
        forma_parts,
        rig_observation,
        skinned_render_meshes,
        motion_summary,
        motion_applied_bones,
        baked_materials,
    })
}

/// `GET /api/studio/kernels/grammars` — returns the three canonical GBNF grammars (`forma`, `rig`, `motion`).
pub async fn handle_get_kernel_grammars() -> impl IntoResponse {
    (StatusCode::OK, Json(get_compositional_grammars()))
}

/// `POST /api/studio/kernels/evaluate` — runs unified 3-kernel transactional evaluation.
pub async fn handle_evaluate_compositional_scene(
    Json(req): Json<CompositionalSceneRequest>,
) -> impl IntoResponse {
    match evaluate_compositional_scene(&req) {
        Ok(resp) => (StatusCode::OK, Json(serde_json::json!(resp))).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err })),
        )
            .into_response(),
    }
}
