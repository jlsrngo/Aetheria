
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

pub async fn handle_get_kernel_grammars() -> impl IntoResponse {
    (StatusCode::OK, Json(get_compositional_grammars()))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionSampleRequest {
    pub t: f32,
    #[serde(default = "default_motion_samples")]
    pub samples: usize,
    #[serde(default)]
    pub range: Option<(f32, f32)>,
    #[serde(default)]
    pub doc: Option<serde_json::Value>,
    #[serde(default)]
    pub channels: Vec<motion::FcurveChannelSpec>,
    #[serde(default)]
    pub drivers: Vec<motion::SceneDriverSpec>,
}

fn default_motion_samples() -> usize {
    1
}

pub fn sample_motion_document(req: &MotionSampleRequest) -> Result<serde_json::Value, String> {
    if !req.t.is_finite() {
        return Err("[CHECK] motion/sample t must be finite".into());
    }
    let mut channel_specs: Vec<motion::FcurveChannelSpec> = req.channels.clone();
    let mut doc_anim: Option<serde_json::Value> = None;
    let mut duration = req.t.max(0.0);
    if let Some(doc_val) = &req.doc {
        let doc = motion::migrate_universal_motion_json(doc_val.clone())?;
        duration = doc.duration;
        for tr in &doc.channels {
            channel_specs.push(motion::FcurveChannelSpec {
                target_id: tr.target_id.clone(),
                channel: tr.channel.clone(),
                keys: tr.keys.clone(),
                spec: motion::FcurveSpec::default(),
            });
        }
        channel_specs.extend(doc.fcurve_channels.iter().cloned());
        let actions: std::collections::BTreeMap<String, motion::ActionClip> = doc
            .actions
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        let mut pose_channels = serde_json::Map::new();
        let mut driver_out = serde_json::Map::new();
        let ctx = motion::SceneEvalContext {
            time_s: req.t as f64,
            ..Default::default()
        };
        for (entity, stack) in &doc.nla_tracks {
            let anim = motion::AnimData {
                nla: stack.clone(),
                drivers: doc.drivers.clone(),
                ..Default::default()
            };
            let out = motion::evaluate_anim_data(&anim, &actions, &ctx, req.t)?;
            for (ch, v) in &out.pose.channels {
                pose_channels.insert(ch.clone(), serde_json::json!(v));
            }
            for (target, v) in &out.drivers {
                driver_out.insert(target.clone(), serde_json::json!(v));
            }
            let _ = entity;
        }
        let active_camera = doc.cameras.first().map(|c| c.id.clone());
        doc_anim = Some(serde_json::json!({
            "poseChannels": pose_channels,
            "drivers": driver_out,
            "activeCamera": active_camera,
        }));
    }

    let range = req.range.unwrap_or((0.0, duration.max(req.t)));
    let n_series = req.samples.clamp(1, 513);
    let mut values = serde_json::Map::new();
    let mut series = serde_json::Map::new();
    let mut ctx = motion::SceneEvalContext {
        time_s: req.t as f64,
        ..Default::default()
    };
    for spec in &channel_specs {
        if spec.keys.is_empty() {
            continue;
        }
        let keys: Vec<motion::ScalarKeyframe> = spec.keys.iter().map(|k| k.to_scalar()).collect();
        let keys = motion::normalize_keyframes(keys)?;
        let key_name = format!("{}/{}", spec.target_id, spec.channel);
        let v = motion::interpolate_keyframes_scalar_ex(&keys, req.t, 0.0, &spec.spec);
        values.insert(key_name.clone(), serde_json::json!(v));
        ctx.values.insert(spec.channel.clone(), v as f64);
        ctx.values.insert(key_name.clone(), v as f64);
        if n_series > 1 {
            let mut pts = Vec::with_capacity(n_series);
            for i in 0..n_series {
                let u = if n_series == 1 { 0.0 } else { i as f32 / (n_series - 1) as f32 };
                let tt = range.0 + (range.1 - range.0) * u;
                pts.push(serde_json::json!([
                    tt,
                    motion::interpolate_keyframes_scalar_ex(&keys, tt, 0.0, &spec.spec)
                ]));
            }
            series.insert(key_name, serde_json::Value::Array(pts));
        }
    }

    let mut drivers_out = serde_json::Map::new();
    if !req.drivers.is_empty() {
        let evaluated = motion::evaluate_all_drivers(&req.drivers, &ctx)?;
        for (target, v) in evaluated {
            drivers_out.insert(target, serde_json::json!(v));
        }
    }

    let mut resp = serde_json::json!({
        "t": req.t,
        "values": values,
        "series": series,
        "drivers": drivers_out,
    });
    if let Some(anim) = doc_anim {
        resp.as_object_mut()
            .expect("resp object")
            .insert("anim".into(), anim);
    }
    Ok(resp)
}

pub async fn handle_post_motion_sample(
    Json(req): Json<MotionSampleRequest>,
) -> impl IntoResponse {
    match sample_motion_document(&req) {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": err })),
        )
            .into_response(),
    }
}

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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeoNodesEvalHttpRequest {
    #[serde(default)]
    pub graph: Option<geometry::nodes::GeometryNodeGraph>,
    #[serde(default)]
    pub graphs: Option<std::collections::BTreeMap<String, geometry::nodes::GeometryNodeGraph>>,
    #[serde(default)]
    pub part: Option<String>,
    #[serde(default)]
    pub time_s: f64,
    #[serde(default)]
    pub export_glb: bool,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub workspace_dir: Option<String>,
}

pub fn evaluate_geo_nodes_http(req: &GeoNodesEvalHttpRequest) -> Result<serde_json::Value, (StatusCode, String)> {
    let mut graph_map: std::collections::BTreeMap<String, geometry::nodes::GeometryNodeGraph> =
        std::collections::BTreeMap::new();
    if let Some(ref g) = req.graph {
        let name = req
            .part
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("procedural_mesh")
            .to_string();
        graph_map.insert(name, g.clone());
    }
    if let Some(ref gs) = req.graphs {
        for (k, v) in gs {
            graph_map.insert(k.clone(), v.clone());
        }
    }
    if graph_map.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "[CHECK] geo-nodes/eval requires `graph` or `graphs`".to_string(),
        ));
    }
    let mut scene = geometry::lang::session::new_sandboxed_forma_scene();
    scene.strict_manifold = false;
    let mut external: std::collections::BTreeMap<String, geometry::core::PolyMesh> =
        std::collections::BTreeMap::new();
    let mut parts = Vec::with_capacity(graph_map.len());
    for (name, graph) in &graph_map {
        let mesh = graph
            .evaluate_mesh_with_time(&external, req.time_s)
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        let inv = geometry::core::MeshInvariants::compute(&mesh);
        let bb = mesh.aabb();
        let verts = mesh.verts.len();
        let faces = mesh.faces.len();
        external.insert(name.clone(), mesh.clone());
        scene
            .set_part(name.clone(), mesh)
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("{e}")))?;
        parts.push(serde_json::json!({
            "name": name,
            "verts": verts,
            "faces": faces,
            "watertight": inv.watertight,
            "nonManifoldEdges": inv.non_manifold_edges,
            "boundaryEdges": inv.boundary_edges,
            "bboxMin": [bb.min.x, bb.min.y, bb.min.z],
            "bboxMax": [bb.max.x, bb.max.y, bb.max.z],
        }));
    }

    let need_bytes = req.export_glb
        || req
            .output_path
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
    let mut glb_bytes = 0usize;
    let mut glb_base64: Option<String> = None;
    let mut saved_path: Option<String> = None;

    if need_bytes {
        let bytes = scene
            .export_scene_glb_bytes(true)
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("{e}")))?;
        glb_bytes = bytes.len();
        if let Some(rel_out) = req
            .output_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ws_root = crate::paths::resolve_workspace_root(req.workspace_dir.as_deref())
                .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let ws_str = ws_root.to_string_lossy().to_string();
            let target = match crate::tool::path_guard::resolve_isolated_path(&ws_str, rel_out) {
                Ok(p) if crate::paths::contains_path(&ws_root, &p) => p,
                Ok(_) | Err(_) => {
                    return Err((
                        StatusCode::FORBIDDEN,
                        format!("Export path '{rel_out}' escapes isolated workspace"),
                    ));
                }
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("{e}")))?;
            }
            std::fs::write(&target, &bytes)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("{e}")))?;
            saved_path = Some(target.to_string_lossy().to_string());
        }
        if req.export_glb {
            glb_base64 = Some(BASE64_STANDARD.encode(&bytes));
        }
    }

    Ok(serde_json::json!({
        "ok": true,
        "parts": parts,
        "glbBytes": glb_bytes,
        "glbBase64": glb_base64,
        "outputPath": saved_path,
    }))
}

pub async fn handle_evaluate_geo_nodes(
    Json(req): Json<GeoNodesEvalHttpRequest>,
) -> impl IntoResponse {
    match tokio::task::spawn_blocking(move || evaluate_geo_nodes_http(&req)).await {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err((code, err))) => (code, Json(serde_json::json!({ "ok": false, "error": err }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("geo-nodes eval task failed: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin_key(t: f32, v: f32) -> motion::UniversalKeyframe {
        serde_json::from_value(serde_json::json!({
            "t": t, "value": v, "interpolation": "linear"
        }))
        .expect("parse keyframe")
    }

    #[test]
    fn kmot14_sample_endpoint_returns_rust_evaluated_values_and_series() {
        let req = MotionSampleRequest {
            t: 0.5,
            samples: 5,
            range: Some((0.0, 1.0)),
            doc: None,
            channels: vec![motion::FcurveChannelSpec {
                target_id: "hero".into(),
                channel: "opacity".into(),
                keys: vec![lin_key(0.0, 0.0), lin_key(1.0, 10.0)],
                spec: motion::FcurveSpec::default(),
            }],
            drivers: vec![motion::SceneDriverSpec {
                target: "mat:hero/roughness".into(),
                kind: motion::DriverKind::Scripted { expression: "opacity * 0.1".into() },
                variables: vec![motion::DriverVarBinding {
                    name: "opacity".into(),
                    source: motion::DriverVarSource::Property("opacity".into()),
                }],
                rest_value: 0.0,
                influence: 1.0,
            }],
        };
        let resp = sample_motion_document(&req).expect("sample motion document");
        assert!((resp["values"]["hero/opacity"].as_f64().expect("opacity f64") - 5.0).abs() < 1e-4);
        let series = resp["series"]["hero/opacity"].as_array().expect("opacity series");
        assert_eq!(series.len(), 5);
        assert!((series[4][1].as_f64().expect("series sample f64") - 10.0).abs() < 1e-4);
        assert!((resp["drivers"]["mat:hero/roughness"].as_f64().expect("driver roughness f64") - 0.5).abs() < 1e-9);

        let doc = serde_json::json!({
            "schema": motion::UNIVERSAL_MOTION_SCHEMA,
            "schemaVersion": 1,
            "duration": 4.0,
            "fps": 30,
            "actors": [{ "id": "hero", "domain": "rig" }],
            "actions": [{
                "id": "walk", "name": "Walk", "frameRange": [0, 60], "fps": 30,
                "slots": { "default": { "channels": { "legL": [
                    { "t": 0.0, "value": 0.0, "interpolation": "linear" },
                    { "t": 2.0, "value": 10.0, "interpolation": "linear" }
                ] } } }
            }],
            "nlaTracks": { "hero": { "tracks": [{ "name": "base", "strips": [{
                "id": "s1", "actionId": "walk", "startS": 0.0, "endS": 4.0,
                "actionStartS": 0.0, "actionEndS": 2.0, "repeat": 2.0
            }] }] } }
        });
        let req2 = MotionSampleRequest {
            t: 3.0,
            samples: 1,
            range: None,
            doc: Some(doc),
            channels: vec![],
            drivers: vec![],
        };
        let resp2 = sample_motion_document(&req2).expect("sample motion document 2");
        assert!((resp2["anim"]["poseChannels"]["legL"].as_f64().expect("legL f64") - 5.0).abs() < 1e-4);
    }

    #[test]
    fn evaluate_geo_nodes_http_builds_procedural_glb_and_enforces_isolation() {
        let req_json = serde_json::json!({
            "graph": {
                "nodes": {
                    "a": { "kind": "quad_sphere", "radius": 0.08, "subdivisions": 2 },
                    "b_raw": { "kind": "quad_sphere", "radius": 0.06, "subdivisions": 2 },
                    "b": { "kind": "transform", "input": "b_raw", "translate": [0.0, 0.0, -0.05] },
                    "u": { "kind": "smooth_boolean", "a": "a", "b": "b", "op": "union", "blend": 0.02, "voxel_size": 0.01 }
                },
                "outputNode": "u"
            },
            "exportGlb": true
        });
        let req: GeoNodesEvalHttpRequest = serde_json::from_value(req_json).expect("parse req");
        let resp = evaluate_geo_nodes_http(&req).expect("eval procedural graph");
        assert_eq!(resp["ok"], serde_json::json!(true));
        assert!(resp["glbBytes"].as_u64().unwrap_or(0) > 500);
        assert_eq!(resp["parts"][0]["watertight"], serde_json::json!(true));

        let bad_json = serde_json::json!({
            "graph": {
                "nodes": { "a": { "kind": "quad_sphere", "radius": 0.05, "subdivisions": 1 } },
                "outputNode": "a"
            },
            "outputPath": "../../escape.glb",
            "workspaceDir": std::env::temp_dir().to_string_lossy().to_string()
        });
        let bad_req: GeoNodesEvalHttpRequest = serde_json::from_value(bad_json).expect("parse bad req");
        let err = evaluate_geo_nodes_http(&bad_req).expect_err("escape path must fail");
        assert_eq!(err.0, StatusCode::FORBIDDEN);
    }
}
