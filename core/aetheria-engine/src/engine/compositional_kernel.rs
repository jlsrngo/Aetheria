//! Thin Compositional 4-Kernel Adapter (`compositional_kernel.rs`).
//!
//! Exposes the 4 formal GBNF grammars (`forma`, `rig`, `motion`, `material`) and delegates
//! 100% of 3D Forma -> Rig -> Motion -> Skinning -> Material evaluation to the single
//! authoritative [`UnifiedScene`] runtime (`docs/RUNTIME-AUTHORITY.md`).

use crate::engine::unified_scene::UnifiedScene;
use axum::{http::StatusCode, response::IntoResponse, Json};
use forma_lang::SPEC_PIPE_GBNF;
use material_lang::SPEC_MATERIAL_GBNF;
use motion_lang::SPEC_MOTION_GBNF;
use rig_lang::{RigObservation, SPEC_RIG_GBNF};
use serde::{Deserialize, Serialize};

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

/// Thin adapter that constructs an authoritative [`UnifiedScene`] from Forma/Rig/Motion/Material
/// inputs and delegates evaluation directly to `UnifiedScene::evaluate_at`.
pub fn evaluate_compositional_scene(
    req: &CompositionalSceneRequest,
) -> Result<CompositionalSceneResponse, String> {
    let mut scene =
        UnifiedScene::from_forma_script("compositional_scene", req.forma_script.as_deref())?;

    let mut forma_parts = Vec::with_capacity(scene.build_order.len());
    for name in &scene.build_order {
        let poly = scene.session.get_poly_part(name)?;
        forma_parts.push(FormaPartSummary {
            name: name.clone(),
            vertex_count: poly.verts.len(),
            face_count: poly.faces.len(),
        });
    }

    let rig_observation = if let Some(script) =
        req.rig_script.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        Some(scene.set_rig_script(script)?)
    } else {
        None
    };

    let sample_t = req.sample_time_s.unwrap_or(0.5).max(0.0);
    let motion_summary = if let Some(ref motion_val) = req.motion_json {
        let raw = serde_json::to_string(motion_val)
            .map_err(|e| format!("motion_json serialize error: {e}"))?;
        let bake_dur = sample_t.max(1.0);
        let baked_frames = scene.set_motion_doc(&raw, bake_dur)?;
        let sampled_ok = scene
            .motion
            .as_ref()
            .and_then(|w| w.sample_interpolated(sample_t))
            .is_some();
        Some(MotionEvalSummary {
            baked_frames,
            sample_time_s: sample_t,
            sampled_ok,
        })
    } else {
        None
    };

    if let Some(ref mat_val) = req.material_doc {
        let raw_mat = serde_json::to_string(mat_val)
            .map_err(|e| format!("material_doc serialize error: {e}"))?;
        scene.set_material_doc(&raw_mat)?;
        let _ = scene.bake_materials()?;
    }

    let frame = scene.evaluate_at(sample_t)?;

    let mut skinned_render_meshes = Vec::new();
    if let Some(ref rig) = scene.rig {
        for part_name in rig.bindings.keys() {
            if let Some(ev) = frame.parts.get(part_name) {
                skinned_render_meshes.push(SkinnedMeshSummary {
                    part_name: part_name.clone(),
                    vertex_count: ev.mesh_data.vertices.len(),
                    triangle_count: ev.mesh_data.indices.len() / 3,
                });
            }
        }
    }

    let mut baked_materials: Vec<String> = scene.baked_materials.keys().cloned().collect();
    baked_materials.sort();

    Ok(CompositionalSceneResponse {
        forma_parts,
        rig_observation,
        skinned_render_meshes,
        motion_summary,
        motion_applied_bones: frame.motion_applied_bones,
        baked_materials,
    })
}

/// `GET /api/studio/kernels/grammars` — returns the four canonical GBNF grammars (`forma`, `rig`, `motion`, `material`).
pub async fn handle_get_kernel_grammars() -> impl IntoResponse {
    (StatusCode::OK, Json(get_compositional_grammars()))
}

/// `POST /api/studio/kernels/evaluate` — delegates 4-kernel transactional evaluation to `UnifiedScene`.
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
