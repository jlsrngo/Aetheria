//! Unified Motion Fase 4–5 — Single Central Motion Orchestrator (`T017`).
//!
//! Unifies `SceneMotionIntent -> IntelligentFeatureSelector -> MotionEngineRegistry
//! -> MotionExtensionsSpec -> MotionConflictCoordinator -> UniversalMotionDoc
//! -> UniversalMotionRuntime / FilmTimeline / render_cache / film_qc` without
//! creating a second motion runtime or duplicate JSON format.

use axum::{http::StatusCode, response::IntoResponse, Json};
use motion_core::{
    coordinate_motion_claims, migrate_universal_motion_json, validate_universal_motion_doc,
    AttachmentSpec, BlendMode, CameraTrackingExtensionSpec, CoordinatedExecutionPlan,
    EffectPrefixCache, FacialExtensionSpec, InteractionActionKind, JointGroup, KinematicsSource,
    MocapExtensionSpec, MotionClaim, MotionExtensionsSpec, PhysicsExtensionSpec, PhysicsMode,
    RigExtensionSpec, SecondaryExtensionSpec, TransformSpec, UniversalAction, UniversalActor,
    UniversalCamera, UniversalDomain, UniversalFrameSnapshot, UniversalMotionDoc,
    UniversalMotionRuntime, UniversalObject, UniversalTarget, UniversalTimelineItem,
    CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use super::feature_selector::{
    select_motion_features, FeatureSelectionPlan, SceneActorIntent, SceneMotionIntent,
};
use crate::engine::motion_registry::{discover_motion_engines, MotionCapabilityId};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrateMotionRequest {
    pub intent: SceneMotionIntent,
    #[serde(default)]
    pub duration_sec: Option<f32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub sample_t: Option<f32>,
    #[serde(default)]
    pub override_doc: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratedMotionOutput {
    pub selected_engine_ids: Vec<String>,
    pub selection: FeatureSelectionPlan,
    pub coordinated_plan: CoordinatedExecutionPlan,
    pub doc: UniversalMotionDoc,
    pub snapshot: UniversalFrameSnapshot,
}

fn has_cap(plan: &FeatureSelectionPlan, cap: MotionCapabilityId) -> bool {
    plan.selected_capabilities.contains(&cap)
}

fn build_extensions_from_intent(
    intent: &SceneMotionIntent,
    plan: &FeatureSelectionPlan,
) -> Option<MotionExtensionsSpec> {
    let first_actor: Option<&SceneActorIntent> = intent.actors.first();
    let personality = first_actor.and_then(|a| a.personality.clone());
    let rig_profile = if has_cap(plan, MotionCapabilityId::Locomotion) || personality.is_some() {
        Some(RigExtensionSpec {
            actor_rig_ref: first_actor.map(|a| a.id.clone()),
            control_rig_layer_mode: Some("universal_coordinated".to_string()),
            personality,
        })
    } else {
        None
    };

    let physics = if has_cap(plan, MotionCapabilityId::RigidBodyPhysics) {
        Some(PhysicsExtensionSpec {
            mode: if has_cap(plan, MotionCapabilityId::BallisticTrajectory) {
                PhysicsMode::Ballistic
            } else {
                PhysicsMode::PropOnly
            },
            collision_layer: Some("default_scene".to_string()),
            intent_ref: intent
                .props
                .iter()
                .find(|p| p.physics_body)
                .map(|p| p.id.clone()),
        })
    } else {
        None
    };

    let mocap = if has_cap(plan, MotionCapabilityId::BvhRetarget)
        || has_cap(plan, MotionCapabilityId::MocapCleanup)
    {
        Some(MocapExtensionSpec {
            source_path: intent.actors.iter().find_map(|a| a.mocap_path.clone()),
            stabilize_lr_swaps: true,
            foot_lock_hysteresis: Some(0.12),
            additive_layer_weight: if has_cap(plan, MotionCapabilityId::Locomotion) {
                Some(0.65)
            } else {
                None
            },
        })
    } else {
        None
    };

    let facial = if has_cap(plan, MotionCapabilityId::FacialExpression)
        || has_cap(plan, MotionCapabilityId::LipSync)
    {
        let actor_with_face = intent
            .actors
            .iter()
            .find(|a| a.speech_active || a.emotion.is_some())
            .or(first_actor);
        let gaze_target_id = intent
            .actors
            .get(1)
            .map(|a| a.id.clone())
            .or_else(|| intent.props.first().map(|p| p.id.clone()));
        Some(FacialExtensionSpec {
            expression: actor_with_face.and_then(|a| a.emotion.clone()),
            blink_auto: true,
            gaze_target_id,
            lipsync_clip_id: actor_with_face.and_then(|a| a.audio_lipsync_path.clone()),
        })
    } else {
        None
    };

    let secondary = if has_cap(plan, MotionCapabilityId::SpringSecondary)
        || has_cap(plan, MotionCapabilityId::ClothDeform)
        || has_cap(plan, MotionCapabilityId::ParticleWind)
    {
        Some(SecondaryExtensionSpec {
            vrm_spring_scale: has_cap(plan, MotionCapabilityId::SpringSecondary).then_some(1.0),
            cloth_wind: if intent.wind_active || has_cap(plan, MotionCapabilityId::ParticleWind) {
                Some([1.2, 0.0, 0.35])
            } else {
                None
            },
            angular_spring_damping: Some(0.18),
        })
    } else {
        None
    };

    let camera_tracking = if has_cap(plan, MotionCapabilityId::CameraTracking) {
        Some(CameraTrackingExtensionSpec {
            follow_target_id: first_actor.map(|a| a.id.clone()),
            framing: intent
                .camera_goal
                .clone()
                .or_else(|| Some("medium_follow".into())),
            lead_sec: Some(0.18),
            axis_180_deg: true,
        })
    } else {
        None
    };

    let ext = MotionExtensionsSpec {
        rig_profile,
        physics,
        mocap,
        facial,
        secondary,
        camera_tracking,
    };
    if ext == MotionExtensionsSpec::default() {
        None
    } else {
        Some(ext)
    }
}

fn synthesize_doc_from_intent(
    intent: &SceneMotionIntent,
    plan: &FeatureSelectionPlan,
    duration: f32,
    fps: u32,
) -> Result<UniversalMotionDoc, String> {
    if let Some(ref sp) = intent.scene_plan {
        return super::scene_plan::compile_scene_plan_to_doc(
            sp,
            build_extensions_from_intent(intent, plan),
            fps,
        );
    }

    // Derive actors from intent.actors (no hardcoded defaults)
    let mut actors: Vec<UniversalActor> = intent
        .actors
        .iter()
        .enumerate()
        .map(|(idx, a)| UniversalActor {
            id: a.id.clone(),
            domain: UniversalDomain::Rig,
            preset: None, // Let engine pick default
            transform: TransformSpec {
                pos: Some([idx as f32 * 1.0, 0.0, 0.0]), // Simple spacing
                rot_euler_deg: Some([0.0, 0.0, 0.0]),
                rot_quat: None,
                scale: None,
            },
            metadata: HashMap::new(),
        })
        .collect();

    if actors.is_empty() && !has_cap(plan, MotionCapabilityId::MotionGraphicsHtml) {
        actors.push(UniversalActor {
            id: "actor_main".to_string(),
            domain: UniversalDomain::Rig,
            preset: None,
            transform: TransformSpec {
                pos: Some([0.0, 0.0, 0.0]),
                ..Default::default()
            },
            metadata: HashMap::new(),
        });
    }

    let first_actor_id = actors.first().map(|a| a.id.clone());

    // Derive props from intent.props
    let mut objects: Vec<UniversalObject> = intent
        .props
        .iter()
        .enumerate()
        .map(|(i, p)| UniversalObject {
            id: p.id.clone(),
            domain: UniversalDomain::Object,
            kind: "prop".to_string(),
            transform: TransformSpec {
                pos: Some([i as f32 * 0.6, 0.75, 0.3]),
                ..Default::default()
            },
            anchors: HashMap::from([("handle".to_string(), [0.0, 0.05, 0.0])]),
            attach: if p.carried {
                first_actor_id.as_ref().map(|parent_id| AttachmentSpec {
                    parent_id: parent_id.clone(),
                    anchor: Some("handR".to_string()),
                    offset: [0.05, -0.02, 0.08],
                    from_t: Some(0.0),
                    to_t: Some(duration),
                })
            } else {
                None
            },
            effects: Vec::new(),
            metadata: HashMap::new(),
        })
        .collect();

    // Motion graphics elements
    for (idx, label) in intent.mograph_elements.iter().enumerate() {
        objects.push(UniversalObject {
            id: format!("mograph_{idx}"),
            domain: if label.to_ascii_lowercase().contains("title")
                || label.to_ascii_lowercase().contains("caption")
            {
                UniversalDomain::Text
            } else {
                UniversalDomain::Html2d
            },
            kind: label.clone(),
            transform: TransformSpec {
                pos: Some([0.0, 0.2 * idx as f32, 0.0]),
                ..Default::default()
            },
            anchors: HashMap::new(),
            attach: None,
            effects: Vec::new(),
            metadata: HashMap::new(),
        });
    }

    // Camera from intent.camera_goal or default track
    let cameras = if has_cap(plan, MotionCapabilityId::CameraTracking) {
        vec![UniversalCamera {
            id: "cam_main".to_string(),
            mode: "track".to_string(),
            target: first_actor_id.clone(),
            fov: 36.0, // Reasonable default
            transform: TransformSpec {
                pos: Some([0.0, 1.4, 3.5]), // Reasonable default
                ..Default::default()
            },
        }]
    } else {
        Vec::new()
    };

    // Timeline from intent.actions and capabilities
    let mut timeline = Vec::new();
    for (idx, actor) in actors.iter().enumerate() {
        let base_action = if has_cap(plan, MotionCapabilityId::BallisticTrajectory) {
            "run"
        } else if has_cap(plan, MotionCapabilityId::Locomotion) {
            "walk"
        } else if has_cap(plan, MotionCapabilityId::AttachmentHandoff) && idx == 0 {
            "reach"
        } else {
            "idle"
        };
        let end_pos = if base_action == "idle" {
            actor.transform.pos.unwrap_or([0.0, 0.0, 0.0])
        } else {
            let start = actor.transform.pos.unwrap_or([0.0, 0.0, 0.0]);
            [start[0] + 1.5, start[1], start[2] + 0.4]
        };
        timeline.push(UniversalTimelineItem {
            id: format!("tl_actor_{idx}"),
            t: [0.0, duration],
            target_id: actor.id.clone(),
            domain: UniversalDomain::Rig,
            action: Some(UniversalAction {
                name: base_action.to_string(),
                target: intent.props.first().map(|p| UniversalTarget {
                    id: p.id.clone(),
                    anchor: Some("handle".to_string()),
                    offset: [0.0, 0.0, 0.0],
                }),
                params: {
                    let mut m = HashMap::new();
                    m.insert("layer".to_string(), Value::String("base".to_string()));
                    if let Some(expr) = intent.actors.get(idx).and_then(|a| a.emotion.clone()) {
                        m.insert("expression".to_string(), Value::String(expr));
                    }
                    m
                },
            }),
            transform: None,
            path_points: if base_action != "idle" {
                vec![actor.transform.pos.unwrap_or([0.0, 0.0, 0.0]), end_pos]
            } else {
                Vec::new()
            },
            ease: Some("out_cubic".to_string()),
            weight: 1.0,
            effects: Vec::new(),
        });
    }

    for (idx, obj) in objects.iter().enumerate() {
        if obj.domain != UniversalDomain::Object {
            timeline.push(UniversalTimelineItem {
                id: format!("tl_mograph_{idx}"),
                t: [0.0, duration],
                target_id: obj.id.clone(),
                domain: obj.domain,
                action: Some(UniversalAction {
                    name: "enter".to_string(),
                    target: None,
                    params: HashMap::from([(
                        "layer".to_string(),
                        Value::String("overlay".to_string()),
                    )]),
                }),
                transform: Some(TransformSpec {
                    pos: Some([0.0, 0.0, 0.0]),
                    ..Default::default()
                }),
                path_points: Vec::new(),
                ease: Some("anime_snap".to_string()),
                weight: 1.0,
                effects: Vec::new(),
            });
        }
    }

    for cam in &cameras {
        timeline.push(UniversalTimelineItem {
            id: format!("tl_{}", cam.id),
            t: [0.0, duration],
            target_id: cam.id.clone(),
            domain: UniversalDomain::Camera,
            action: None,
            transform: Some(TransformSpec {
                pos: Some([0.4, 1.5, 3.2]),
                ..Default::default()
            }),
            path_points: vec![[0.0, 1.4, 3.5], [0.8, 1.44, 3.3]],
            ease: Some("in_out_quad".to_string()),
            weight: 1.0,
            effects: Vec::new(),
        });
    }

    let doc = UniversalMotionDoc {
        schema: UNIVERSAL_MOTION_SCHEMA.to_string(),
        schema_version: CURRENT_SCHEMA_VERSION,
        duration,
        fps,
        actors,
        objects,
        cameras,
        custom_channels: Vec::new(),
        timeline,
        channels: Vec::new(),
        extensions: build_extensions_from_intent(intent, plan),
    };
    validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

/// Builds coordinated `MotionClaim`s from any `UniversalMotionDoc` + extensions.
pub fn derive_motion_claims_from_doc(
    doc: &UniversalMotionDoc,
    plan: Option<&FeatureSelectionPlan>,
) -> Vec<MotionClaim> {
    let mut claims = Vec::new();
    let has_mocap = doc
        .extensions
        .as_ref()
        .and_then(|e| e.mocap.as_ref())
        .is_some();
    let mocap_additive = doc
        .extensions
        .as_ref()
        .and_then(|e| e.mocap.as_ref())
        .and_then(|m| m.additive_layer_weight)
        .is_some();

    for (idx, item) in doc.timeline.iter().enumerate() {
        match item.domain {
            UniversalDomain::Rig => {
                let source = if has_mocap && !mocap_additive {
                    KinematicsSource::MocapRetarget
                } else {
                    KinematicsSource::ProceduralLocomotion
                };
                let is_additive = item
                    .action
                    .as_ref()
                    .and_then(|a| a.params.get("layer"))
                    .and_then(Value::as_str)
                    .is_some_and(|l| {
                        l.eq_ignore_ascii_case("overlay") || l.eq_ignore_ascii_case("additive")
                    });
                claims.push(MotionClaim {
                    claim_id: format!("claim_tl_{}_{}", idx, item.id),
                    entity_id: item.target_id.clone(),
                    source: if is_additive {
                        KinematicsSource::AdditivePersonality
                    } else {
                        source
                    },
                    joints: vec![
                        JointGroup::Root,
                        JointGroup::LowerBody,
                        JointGroup::SpineHead,
                    ],
                    from_t: item.t[0],
                    to_t: item.t[1],
                    blend_mode: if is_additive {
                        BlendMode::Additive
                    } else {
                        BlendMode::Override
                    },
                    blend_window_sec: if has_mocap && !is_additive && !mocap_additive {
                        None
                    } else {
                        Some(0.25)
                    },
                    weight: item.weight,
                    handoff_phase: None,
                });

                if has_mocap && mocap_additive {
                    claims.push(MotionClaim {
                        claim_id: format!("claim_mocap_add_{}", item.id),
                        entity_id: item.target_id.clone(),
                        source: KinematicsSource::MocapRetarget,
                        joints: vec![JointGroup::UpperBody, JointGroup::SpineHead],
                        from_t: item.t[0],
                        to_t: item.t[1],
                        blend_mode: BlendMode::Additive,
                        blend_window_sec: Some(0.25),
                        weight: doc
                            .extensions
                            .as_ref()
                            .and_then(|e| e.mocap.as_ref())
                            .and_then(|m| m.additive_layer_weight)
                            .unwrap_or(0.65),
                        handoff_phase: None,
                    });
                }
            }
            UniversalDomain::Camera => {
                claims.push(MotionClaim {
                    claim_id: format!("claim_cam_{}", item.id),
                    entity_id: item.target_id.clone(),
                    source: KinematicsSource::CameraRig,
                    joints: vec![JointGroup::Camera],
                    from_t: item.t[0],
                    to_t: item.t[1],
                    blend_mode: BlendMode::Override,
                    blend_window_sec: None,
                    weight: item.weight,
                    handoff_phase: None,
                });
            }
            UniversalDomain::Html2d
            | UniversalDomain::Svg
            | UniversalDomain::Text
            | UniversalDomain::Shape
            | UniversalDomain::Effects => {
                claims.push(MotionClaim {
                    claim_id: format!("claim_stage_{}", item.id),
                    entity_id: item.target_id.clone(),
                    source: KinematicsSource::HtmlMotionStage,
                    joints: vec![JointGroup::Stage2d],
                    from_t: item.t[0],
                    to_t: item.t[1],
                    blend_mode: BlendMode::Additive,
                    blend_window_sec: None,
                    weight: item.weight,
                    handoff_phase: None,
                });
            }
            UniversalDomain::Object => {
                claims.push(MotionClaim {
                    claim_id: format!("claim_obj_{}", item.id),
                    entity_id: item.target_id.clone(),
                    source: KinematicsSource::KeyframeReplace,
                    joints: vec![JointGroup::PropTransform],
                    from_t: item.t[0],
                    to_t: item.t[1],
                    blend_mode: BlendMode::Override,
                    blend_window_sec: Some(0.15),
                    weight: item.weight,
                    handoff_phase: None,
                });
            }
        }
    }

    for obj in &doc.objects {
        if let Some(att) = &obj.attach {
            claims.push(MotionClaim {
                claim_id: format!("claim_carry_{}", obj.id),
                entity_id: obj.id.clone(),
                source: KinematicsSource::ContactIk,
                joints: vec![JointGroup::PropTransform],
                from_t: att.from_t.unwrap_or(0.0),
                to_t: att.to_t.unwrap_or(doc.duration),
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: Some(InteractionActionKind::Attach),
            });
        }
    }

    if let Some(ext) = &doc.extensions {
        if let Some(phys) = &ext.physics {
            let phys_entity = phys
                .intent_ref
                .clone()
                .or_else(|| doc.objects.first().map(|o| o.id.clone()))
                .or_else(|| doc.actors.first().map(|a| a.id.clone()));
            if let Some(ent) = phys_entity {
                claims.push(MotionClaim {
                    claim_id: format!("claim_physics_{}", ent),
                    entity_id: ent,
                    source: KinematicsSource::RigidBodyPhysics,
                    joints: vec![JointGroup::PropTransform],
                    from_t: 0.0,
                    to_t: doc.duration,
                    blend_mode: BlendMode::Override,
                    blend_window_sec: None,
                    weight: 1.0,
                    handoff_phase: Some(InteractionActionKind::Release),
                });
            }
        }
        if ext.secondary.is_some()
            || plan.is_some_and(|p| has_cap(p, MotionCapabilityId::SpringSecondary))
        {
            if let Some(actor) = doc.actors.first() {
                claims.push(MotionClaim {
                    claim_id: format!("claim_secondary_{}", actor.id),
                    entity_id: actor.id.clone(),
                    source: KinematicsSource::SecondaryDynamics,
                    joints: vec![JointGroup::Secondary],
                    from_t: 0.0,
                    to_t: doc.duration,
                    blend_mode: BlendMode::Additive,
                    blend_window_sec: None,
                    weight: 1.0,
                    handoff_phase: None,
                });
            }
        }
        if ext.facial.is_some() {
            if let Some(actor) = doc.actors.first() {
                claims.push(MotionClaim {
                    claim_id: format!("claim_facial_{}", actor.id),
                    entity_id: actor.id.clone(),
                    source: KinematicsSource::FacialRig,
                    joints: vec![JointGroup::Facial],
                    from_t: 0.0,
                    to_t: doc.duration,
                    blend_mode: BlendMode::Override,
                    blend_window_sec: None,
                    weight: 1.0,
                    handoff_phase: None,
                });
            }
        }
    }

    claims
}

/// Validates a standalone `UniversalMotionDoc` through the coordinator (`film_qc` adapter).
pub fn validate_orchestrated_doc(
    doc: &UniversalMotionDoc,
) -> Result<CoordinatedExecutionPlan, String> {
    validate_universal_motion_doc(doc)?;
    let claims = derive_motion_claims_from_doc(doc, None);
    coordinate_motion_claims(&claims)
}

/// Single authoritative entry point coordinating feature selection, contract synthesis,
/// conflict resolution, and unified `UniversalMotionRuntime` frame evaluation.
pub fn orchestrate_motion(
    req: OrchestrateMotionRequest,
) -> Result<OrchestratedMotionOutput, String> {
    let duration = req.duration_sec.unwrap_or(3.0);
    if !duration.is_finite() || !(0.1..=120.0).contains(&duration) {
        return Err(format!(
            "[CHECK] durationSec {} must be within [0.1, 120.0]",
            duration
        ));
    }
    let fps = req.fps.unwrap_or(30).clamp(1, 120);
    let sample_t = req.sample_t.unwrap_or(0.0);
    if !sample_t.is_finite() || sample_t < 0.0 || sample_t > duration + 1e-4 {
        return Err(format!(
            "[CHECK] sampleT {} must be within [0.0, {}]",
            sample_t, duration
        ));
    }

    let registry = discover_motion_engines();
    let selection = select_motion_features(&req.intent, &registry)?;
    let selected_engine_ids: Vec<String> = selection
        .selected_engines
        .iter()
        .map(|e| e.id.clone())
        .collect();

    let doc = match req.override_doc {
        Some(raw) => migrate_universal_motion_json(raw)?,
        None => synthesize_doc_from_intent(&req.intent, &selection, duration, fps)?,
    };

    let claims = derive_motion_claims_from_doc(&doc, Some(&selection));
    let coordinated_plan = coordinate_motion_claims(&claims)?;

    let runtime = UniversalMotionRuntime::with_builtin_evaluators();
    let snapshot = runtime.evaluate_frame(&doc, sample_t)?;

    Ok(OrchestratedMotionOutput {
        selected_engine_ids,
        selection,
        coordinated_plan,
        doc,
        snapshot,
    })
}

/// Summarizes active motion domains present in a `UniversalMotionDoc`.
pub fn domain_summary(doc: &UniversalMotionDoc) -> Vec<String> {
    let mut out = Vec::new();
    if !doc.actors.is_empty() {
        out.push("rig".into());
    }
    for d in [
        UniversalDomain::Object,
        UniversalDomain::Camera,
        UniversalDomain::Html2d,
        UniversalDomain::Svg,
        UniversalDomain::Text,
        UniversalDomain::Shape,
        UniversalDomain::Effects,
    ] {
        let present = match d {
            UniversalDomain::Camera => !doc.cameras.is_empty(),
            _ => {
                doc.objects.iter().any(|o| o.domain == d)
                    || doc.timeline.iter().any(|t| t.domain == d)
            }
        };
        if present {
            let s = serde_json::to_value(d)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            if !s.is_empty() {
                out.push(s);
            }
        }
    }
    out
}

/// Validates (migrating v0 if needed) and evaluates one frame via `UniversalMotionRuntime`.
pub fn evaluate_universal_motion_json(
    raw: Value,
    t: f32,
) -> Result<(UniversalMotionDoc, UniversalFrameSnapshot), String> {
    let doc = migrate_universal_motion_json(raw)?;
    let rt = UniversalMotionRuntime::with_builtin_evaluators();
    let mut cache = EffectPrefixCache::default();
    let snap = rt.evaluate_frame_with_cache(&doc, t, &mut cache)?;
    Ok((doc, snap))
}

/// `GET /api/studio/motion/capabilities`
pub async fn handle_motion_capabilities() -> impl IntoResponse {
    Json(discover_motion_engines().describe_capabilities_json())
}

/// `POST /api/studio/motion/orchestrate`
pub async fn handle_motion_orchestrate(
    Json(req): Json<OrchestrateMotionRequest>,
) -> impl IntoResponse {
    match orchestrate_motion(req) {
        Ok(res) => (StatusCode::OK, Json(json!({ "ok": true, "result": res }))),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::feature_selector::ScenePropIntent;

    #[test]
    fn orchestrates_mixed_scene_through_single_pipeline_and_runtime() {
        let req = OrchestrateMotionRequest {
            intent: SceneMotionIntent {
                summary: "Karakter berjalan membawa keranjang sambil berbicara dan kamera mengikuti + judul HTML".to_string(),
                actors: vec![SceneActorIntent {
                    id: "hero".into(),
                    speech_active: true,
                    clothing_or_hair: true,
                    emotion: Some("warm".into()),
                    audio_lipsync_path: Some("audio/hero.levels.json".into()),
                    personality: Some("gentle".into()),
                    ..Default::default()
                }],
                actions: vec!["walk".into(), "emotional_dialogue".into(), "camera_follow".into()],
                props: vec![ScenePropIntent {
                    id: "basket".into(),
                    carried: true,
                    physics_body: true,
                    collidable: true,
                }],
                camera_goal: Some("medium_follow".into()),
                mograph_elements: vec!["title_card".into()],
                wind_active: true,
                requested_external: vec![],
                ..Default::default()
            },
            duration_sec: Some(4.0),
            fps: Some(30),
            sample_t: Some(1.5),
            override_doc: None,
        };

        let res = orchestrate_motion(req).expect("unified orchestration succeeds");
        assert!(res
            .selected_engine_ids
            .contains(&"engine.locomotion".to_string()));
        assert!(res
            .selected_engine_ids
            .contains(&"engine.facial_lipsync".to_string()));
        assert!(res
            .selected_engine_ids
            .contains(&"engine.camera_3d".to_string()));
        assert!(res
            .selected_engine_ids
            .contains(&"engine.html_am".to_string()));
        assert_eq!(res.coordinated_plan.arbitrations.len(), 1);
        assert!(res
            .doc
            .extensions
            .as_ref()
            .and_then(|e| e.facial.as_ref())
            .is_some());
        assert!(res
            .snapshot
            .domains
            .get(&UniversalDomain::Rig)
            .is_some_and(|rig| rig.entities.contains_key("hero")));
    }
}
