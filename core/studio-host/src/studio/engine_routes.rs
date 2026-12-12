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

/// Request for `POST /api/studio/motion/sample` (K-MOT14): sample F-Curve
/// channels / a full UniversalMotionDoc v2 through Rust `core/motion` so the
/// Studio timeline never evaluates curves locally.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionSampleRequest {
    /// Evaluation time in seconds.
    pub t: f32,
    /// Series points to return per channel (1 = values only).
    #[serde(default = "default_motion_samples")]
    pub samples: usize,
    /// Optional `[t0, t1]` series range in seconds.
    #[serde(default)]
    pub range: Option<(f32, f32)>,
    /// Optional full UniversalMotionDoc (v1/v2) JSON.
    #[serde(default)]
    pub doc: Option<serde_json::Value>,
    /// Standalone F-Curve channels (editor state, frame-converted by client).
    #[serde(default)]
    pub channels: Vec<motion::FcurveChannelSpec>,
    /// Scene drivers to evaluate (context seeded with sampled channels).
    #[serde(default)]
    pub drivers: Vec<motion::SceneDriverSpec>,
}

fn default_motion_samples() -> usize {
    1
}

/// Pure sampling core (K-MOT14), unit-testable without HTTP.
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
        // AnimData evaluation (actions + NLA + drivers) in pose channels.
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

/// `POST /api/studio/motion/sample` — Rust-authoritative F-Curve/AnimData
/// sampling for the Studio timeline (K-MOT14). The suite sends editor state;
/// all curve math happens in `core/motion`.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lin_key(t: f32, v: f32) -> motion::UniversalKeyframe {
        serde_json::from_value(serde_json::json!({
            "t": t, "value": v, "interpolation": "linear"
        }))
        .unwrap()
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
        let resp = sample_motion_document(&req).unwrap();
        assert!((resp["values"]["hero/opacity"].as_f64().unwrap() - 5.0).abs() < 1e-4);
        let series = resp["series"]["hero/opacity"].as_array().unwrap();
        assert_eq!(series.len(), 5);
        assert!((series[4][1].as_f64().unwrap() - 10.0).abs() < 1e-4);
        assert!((resp["drivers"]["mat:hero/roughness"].as_f64().unwrap() - 0.5).abs() < 1e-9);

        // Full v2 doc path: NLA pose channels come back under `anim`.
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
        let resp2 = sample_motion_document(&req2).unwrap();
        // t=3 is cycle 2 midpoint -> action t=1 -> legL 5 (Rust NLA repeat).
        assert!((resp2["anim"]["poseChannels"]["legL"].as_f64().unwrap() - 5.0).abs() < 1e-4);
    }
}
