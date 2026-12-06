//! Unified 3-Kernel Compositional Bridge for LLM & Studio (`compositional_kernel.rs`).
//!
//! Connects the three symmetric pure-CPU kernels:
//! 1. **Forma** (`forma-lang` -> `forma-core`) for 3D geometry (`PolyMesh`)
//! 2. **Rig** (`rig-lang` -> `rig-core`) for arbitrary skeleton DAG, IK/drivers & DQS skinning
//! 3. **Motion** (`motion-lang` -> `motion-core`) for deterministic timeline & physics simulation
//! and bridges skinned meshes directly into `aetheria-render::rig_core_bridge`.

use aetheria_render::parametric::forma_bridge::new_sandboxed_forma_scene;
use aetheria_render::rig_core_bridge::eval_rig_pipe_to_render_meshes;
use axum::{http::StatusCode, response::IntoResponse, Json};
use forma_core::PolyMesh;
use forma_lang::{eval_script as eval_forma_script, Dialect as FormaDialect, SPEC_PIPE_GBNF};
use motion_lang::{eval_motion_json, SPEC_MOTION_GBNF};
use rig_core::RigSystem;
use rig_lang::{eval_rig_script, RigObservation, SPEC_RIG_GBNF};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// All three formal GBNF grammars exposed to the LLM / constrained decoder.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionalGrammars {
    pub forma_gbnf: String,
    pub rig_gbnf: String,
    pub motion_gbnf: String,
}

pub fn get_compositional_grammars() -> CompositionalGrammars {
    CompositionalGrammars {
        forma_gbnf: SPEC_PIPE_GBNF.to_string(),
        rig_gbnf: SPEC_RIG_GBNF.to_string(),
        motion_gbnf: SPEC_MOTION_GBNF.to_string(),
    }
}

/// Request payload for unified 3-kernel transactional evaluation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionalSceneRequest {
    /// Optional Forma-Pipe script generating named 3D `PolyMesh` parts.
    pub forma_script: Option<String>,
    /// Optional Rig-Pipe script defining arbitrary skeleton, drivers, IK, and mesh bindings.
    pub rig_script: Option<String>,
    /// Optional Universal Motion JSON document evaluated into a `SimulationWorld`.
    pub motion_json: Option<serde_json::Value>,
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
}

/// Evaluates Forma-Pipe, Rig-Pipe (with direct Forma PolyMesh DQS skinning to `aetheria-render`),
/// and Universal Motion JSON transactionally in one unified call.
pub fn evaluate_compositional_scene(
    req: &CompositionalSceneRequest,
) -> Result<CompositionalSceneResponse, String> {
    let mut meshes: BTreeMap<String, PolyMesh> = BTreeMap::new();
    let mut forma_parts = Vec::new();

    // 1. Forma Geometry Kernel (sandboxed + KernelProfile::Enhanced matching native FormaSceneSession)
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

    // 2. Rig Kernel + Direct Render Bridge (DQS skinning to GPU-ready MeshData)
    let mut rig_observation = None;
    let mut skinned_render_meshes = Vec::new();
    if let Some(ref script) = req.rig_script {
        if !script.trim().is_empty() {
            let mut rig = RigSystem::new();
            if meshes.is_empty() {
                rig_observation = Some(eval_rig_script(&mut rig, script)?);
            } else {
                let (obs, rendered) = eval_rig_pipe_to_render_meshes(&mut rig, script, &meshes)?;
                rig_observation = Some(obs);
                for (part_name, md) in rendered {
                    skinned_render_meshes.push(SkinnedMeshSummary {
                        part_name,
                        vertex_count: md.vertices.len(),
                        triangle_count: md.indices.len() / 3,
                    });
                }
            }
        }
    }

    // 3. Motion & Physics Kernel
    let mut motion_summary = None;
    if let Some(ref motion_val) = req.motion_json {
        let raw = serde_json::to_string(motion_val)
            .map_err(|e| format!("motion_json serialize error: {e}"))?;
        let mut world = eval_motion_json(&raw)?;
        let sample_t = req.sample_time_s.unwrap_or(0.5).max(0.0);
        let bake_dur = sample_t.max(1.0);
        let baked_frames = world.bake(bake_dur);
        let sampled_ok = world.sample_cached(sample_t).is_some();
        motion_summary = Some(MotionEvalSummary {
            baked_frames,
            sample_time_s: sample_t,
            sampled_ok,
        });
    }

    Ok(CompositionalSceneResponse {
        forma_parts,
        rig_observation,
        skinned_render_meshes,
        motion_summary,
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
