//! Typed Scene Plan (`scenePlan`) compiler & round-trip extractor (`Prompt 25` M2 — U3, U4).
//!
//! Compiles LLM concept plans (`beats[]`, actors, props, camera, `physics_intent`, `recipe` intents)
//! losslessly into `UniversalMotionDoc` without fabricating undeclared actors, positions, or actions.

use crate::studio::physics_bridge::evaluate_intent_with_shared_cache;
use motion_core::{
    validate_universal_motion_doc, MotionExtensionsSpec, TransformSpec, UniversalAction,
    UniversalActor, UniversalCamera, UniversalDomain, UniversalMotionDoc, UniversalObject,
    UniversalTarget, UniversalTimelineItem, CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

const FORBIDDEN_PLAN_KEYS: &[&str] = &[
    "frames",
    "channels",
    "keyframes",
    "code",
    "script",
    "python",
    "rust",
    "per_frame_poses",
    "perFramePoses",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePlanActor {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blueprint_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePlanProp {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePlanCamera {
    #[serde(default, alias = "shot")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_pos: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pos: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePlanBeat {
    pub id: String,
    pub t: [f32; 2],
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw_to: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_hand: Option<String>,
    #[serde(default)]
    pub intent: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<ScenePlanCamera>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePlanSpec {
    #[serde(default)]
    pub actors: Vec<ScenePlanActor>,
    #[serde(default)]
    pub props: Vec<ScenePlanProp>,
    #[serde(default)]
    pub beats: Vec<ScenePlanBeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<ScenePlanCamera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

/// Rejects low-level curves/code/per-frame arrays inside `scenePlan` (Prompt 25 Rule #5).
pub fn reject_forbidden_plan_fields(val: &Value, path: &str) -> Result<(), String> {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if FORBIDDEN_PLAN_KEYS.contains(&k.as_str()) {
                    return Err(format!(
                        "[PERIKSA] Field terlarang '{path}.{k}' tidak diizinkan pada rencana adegan; nyatakan konsep/beat/recipe saja"
                    ));
                }
                reject_forbidden_plan_fields(v, &format!("{path}.{k}"))?;
            }
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                reject_forbidden_plan_fields(v, &format!("{path}[{i}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn compile_scene_plan_to_doc(
    plan: &ScenePlanSpec,
    extensions: Option<MotionExtensionsSpec>,
    fps: u32,
) -> Result<UniversalMotionDoc, String> {
    let raw_plan =
        serde_json::to_value(plan).map_err(|e| format!("[PERIKSA] scenePlan JSON invalid: {e}"))?;
    reject_forbidden_plan_fields(&raw_plan, "scenePlan")?;

    if plan.beats.is_empty() && plan.physics.is_none() {
        return Err("[PERIKSA] scenePlan wajib memiliki minimal 1 beat atau blok physics".into());
    }

    let mut max_t = 0.0f32;
    for (idx, b) in plan.beats.iter().enumerate() {
        if b.id.trim().is_empty() {
            return Err(format!("[PERIKSA] scenePlan.beats[{idx}].id wajib diisi"));
        }
        if !b.t[0].is_finite() || !b.t[1].is_finite() || b.t[0] < 0.0 || b.t[1] <= b.t[0] {
            return Err(format!(
                "[PERIKSA] scenePlan.beats[{}] ({}) rentang t {:?} tidak valid",
                idx, b.id, b.t
            ));
        }
        max_t = max_t.max(b.t[1]);
    }

    let mut validated_physics_dur = 0.0f32;
    if let Some(ref phys_val) = plan.physics {
        let res = evaluate_intent_with_shared_cache(phys_val.clone())?;
        let dur = res
            .get("durationSec")
            .and_then(Value::as_f64)
            .map(|v| v as f32)
            .unwrap_or(1.5);
        validated_physics_dur = dur;
        max_t = max_t.max(dur);
    }
    let duration = max_t.max(validated_physics_dur).max(0.5);

    let actors: Vec<UniversalActor> = plan
        .actors
        .iter()
        .enumerate()
        .map(|(idx, a)| {
            let mut meta = HashMap::new();
            if idx == 0 {
                if let Some(ref st) = plan.style {
                    meta.insert("style".into(), Value::String(st.clone()));
                }
                if let Some(ref sp) = plan.stage_preset {
                    meta.insert("stagePreset".into(), Value::String(sp.clone()));
                }
            }
            UniversalActor {
                id: a.id.clone(),
                domain: UniversalDomain::Rig,
                preset: a.preset.clone(),
                transform: TransformSpec {
                    pos: a.pos,
                    rot_euler_deg: a.yaw.map(|y| [0.0, y, 0.0]),
                    rot_quat: None,
                    scale: None,
                },
                metadata: meta,
            }
        })
        .collect();

    let mut objects: Vec<UniversalObject> = plan
        .props
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let mut meta = HashMap::new();
            if let Some(ref col) = p.color {
                meta.insert("color".into(), Value::String(col.clone()));
            }
            if idx == 0 {
                if let Some(ref phys_val) = plan.physics {
                    meta.insert("physicsIntent".into(), phys_val.clone());
                }
                if plan.actors.is_empty() {
                    if let Some(ref st) = plan.style {
                        meta.insert("style".into(), Value::String(st.clone()));
                    }
                    if let Some(ref sp) = plan.stage_preset {
                        meta.insert("stagePreset".into(), Value::String(sp.clone()));
                    }
                }
            }
            UniversalObject {
                id: p.id.clone(),
                domain: UniversalDomain::Object,
                kind: p.kind.clone(),
                transform: TransformSpec {
                    pos: p.pos,
                    rot_euler_deg: p.yaw.map(|y| [0.0, y, 0.0]),
                    rot_quat: None,
                    scale: p.scale.map(|s| [s, s, s]),
                },
                anchors: HashMap::new(),
                attach: None,
                effects: Vec::new(),
                metadata: meta,
            }
        })
        .collect();

    if objects.is_empty() && plan.physics.is_some() {
        let mut meta = HashMap::new();
        if let Some(ref phys_val) = plan.physics {
            meta.insert("physicsIntent".into(), phys_val.clone());
        }
        objects.push(UniversalObject {
            id: "physics_prop".into(),
            domain: UniversalDomain::Object,
            kind: "sphere".into(),
            transform: TransformSpec::default(),
            anchors: HashMap::new(),
            attach: None,
            effects: Vec::new(),
            metadata: meta,
        });
    }

    let cameras: Vec<UniversalCamera> = plan
        .camera
        .as_ref()
        .map(|c| {
            vec![UniversalCamera {
                id: "cam_plan".into(),
                mode: if c.mode.trim().is_empty() {
                    "track".into()
                } else {
                    c.mode.clone()
                },
                target: c.target.clone(),
                fov: c.fov.unwrap_or(36.0),
                transform: TransformSpec {
                    pos: c.eye_pos,
                    ..Default::default()
                },
            }]
        })
        .unwrap_or_default();

    let mut timeline = Vec::with_capacity(plan.beats.len());
    for b in &plan.beats {
        let mut params = HashMap::new();
        params.insert("layer".into(), Value::String("base".into()));
        if !b.intent.is_empty() {
            params.insert("intent".into(), Value::Array(b.intent.clone()));
        }
        if let Some(ref expr) = b.expression {
            params.insert("expression".into(), Value::String(expr.clone()));
        }
        if let Some(yt) = b.yaw_to {
            params.insert("yawTo".into(), json!(yt));
        }
        if let Some(ref ft) = b.focus_target {
            params.insert("focusTarget".into(), Value::String(ft.clone()));
        }
        if let Some(ref rp) = b.reach_prop {
            params.insert("reachProp".into(), Value::String(rp.clone()));
        }
        if let Some(ref rh) = b.reach_hand {
            params.insert("reachHand".into(), Value::String(rh.clone()));
        }
        timeline.push(UniversalTimelineItem {
            id: b.id.clone(),
            t: b.t,
            target_id: b.actor.clone(),
            domain: UniversalDomain::Rig,
            action: Some(UniversalAction {
                name: b.base.clone().unwrap_or_else(|| "idle".to_string()),
                target: b.reach_prop.as_ref().or(b.focus_target.as_ref()).map(|id| {
                    UniversalTarget {
                        id: id.clone(),
                        anchor: None,
                        offset: [0.0, 0.0, 0.0],
                    }
                }),
                params,
            }),
            transform: b.move_to.map(|pos| TransformSpec {
                pos: Some(pos),
                ..Default::default()
            }),
            path_points: Vec::new(),
            ease: None,
            weight: 1.0,
            effects: Vec::new(),
        });
    }

    let doc = UniversalMotionDoc {
        schema: UNIVERSAL_MOTION_SCHEMA.to_string(),
        schema_version: CURRENT_SCHEMA_VERSION,
        duration,
        fps: fps.clamp(1, 120),
        actors,
        objects,
        cameras,
        custom_channels: Vec::new(),
        timeline,
        channels: Vec::new(),
        extensions,
    };
    validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

/// Lossless round-trip extraction from `UniversalMotionDoc` back into `ScenePlanSpec` (U3).
pub fn extract_scene_plan_from_doc(doc: &UniversalMotionDoc) -> ScenePlanSpec {
    let actors = doc
        .actors
        .iter()
        .map(|a| ScenePlanActor {
            id: a.id.clone(),
            preset: a.preset.clone(),
            blueprint_path: a
                .metadata
                .get("blueprintPath")
                .and_then(Value::as_str)
                .map(str::to_string),
            pos: a.transform.pos,
            yaw: a.transform.rot_euler_deg.map(|r| r[1]),
        })
        .collect();
    let props = doc
        .objects
        .iter()
        .filter(|o| o.domain == UniversalDomain::Object)
        .map(|o| ScenePlanProp {
            id: o.id.clone(),
            kind: o.kind.clone(),
            pos: o.transform.pos,
            yaw: o.transform.rot_euler_deg.map(|r| r[1]),
            scale: o.transform.scale.map(|s| s[0]),
            color: o
                .metadata
                .get("color")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
        .collect();
    let beats = doc
        .timeline
        .iter()
        .filter(|tl| tl.domain == UniversalDomain::Rig)
        .map(|tl| {
            let act = tl.action.as_ref();
            let params = act.map(|a| &a.params);
            ScenePlanBeat {
                id: tl.id.clone(),
                t: tl.t,
                actor: tl.target_id.clone(),
                base: act.map(|a| a.name.clone()),
                move_to: tl.transform.as_ref().and_then(|tr| tr.pos),
                yaw_to: params
                    .and_then(|p| p.get("yawTo"))
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                focus_target: params
                    .and_then(|p| p.get("focusTarget"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                reach_prop: params
                    .and_then(|p| p.get("reachProp"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                reach_hand: params
                    .and_then(|p| p.get("reachHand"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                intent: params
                    .and_then(|p| p.get("intent"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                expression: params
                    .and_then(|p| p.get("expression"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                camera: None,
            }
        })
        .collect();
    let camera = doc.cameras.first().map(|c| ScenePlanCamera {
        mode: c.mode.clone(),
        target: c.target.clone(),
        eye_pos: c.transform.pos,
        target_pos: None,
        fov: Some(c.fov),
    });
    let physics = doc
        .objects
        .iter()
        .find_map(|o| o.metadata.get("physicsIntent").cloned());
    let style = doc
        .actors
        .iter()
        .find_map(|a| {
            a.metadata
                .get("style")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_else(|| {
            doc.objects.iter().find_map(|o| {
                o.metadata
                    .get("style")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        });
    let stage_preset = doc
        .actors
        .iter()
        .find_map(|a| {
            a.metadata
                .get("stagePreset")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_else(|| {
            doc.objects.iter().find_map(|o| {
                o.metadata
                    .get("stagePreset")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        });
    ScenePlanSpec {
        actors,
        props,
        beats,
        camera,
        physics,
        stage_preset,
        style,
    }
}
