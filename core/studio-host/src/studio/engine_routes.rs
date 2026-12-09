//! Thin HTTP route adapters exposing `scene_core` (`crate::engine`) construction and
//! compositional kernel endpoints to Studio UI (`crate::studio`).
//!
//! Keeps `axum` HTTP concerns inside `studio_host` so `crate::engine` (`scene_core`) remains
//! completely free of HTTP/web framework dependencies.

use crate::engine::compositional_kernel::{
    evaluate_compositional_scene, get_compositional_grammars, CompositionalSceneRequest,
};
use crate::engine::construction::{plan_and_build, ConstructionBuildResult, ConstructionIr};
use axum::{http::StatusCode, response::IntoResponse, Json};
use base64::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalBuildHttpRequest {
    pub ir: ConstructionIr,
    #[serde(default)]
    pub export_glb: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalBuildHttpResponse {
    pub build: ConstructionBuildResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glb_base64: Option<String>,
    pub glb_bytes: usize,
}

/// `POST /api/studio/construction/build` — compiles & evaluates any universal `ConstructionIr`.
pub async fn handle_universal_construction_build(
    Json(req): Json<UniversalBuildHttpRequest>,
) -> impl IntoResponse {
    match plan_and_build(&req.ir) {
        Ok((build, session)) => {
            if req.export_glb {
                match session.export_scene_glb_bytes() {
                    Ok(bytes) => {
                        let glb_bytes = bytes.len();
                        let glb_base64 = Some(BASE64_STANDARD.encode(&bytes));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!(UniversalBuildHttpResponse {
                                build,
                                glb_base64,
                                glb_bytes,
                            })),
                        )
                    }
                    Err(err) => (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({ "error": err })),
                    ),
                }
            } else {
                (
                    StatusCode::OK,
                    Json(serde_json::json!(UniversalBuildHttpResponse {
                        build,
                        glb_base64: None,
                        glb_bytes: 0,
                    })),
                )
            }
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err })),
        ),
    }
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
