//! Narrow declarative `physics_intent` contract for LLM motion authoring (`G-06`).
//!
//! LLMs declare only physical intent and parameters (`massKg`, `restitution`, `friction`,
//! shapes, initial pose/velocity, impulses, constraints). Manual frame-by-frame fields
//! (`frames`, `channels`, `manualPoses`, `keyframes`, raw code/scripts) are strictly rejected
//! with `[PERIKSA]` diagnostics before compilation into deterministic `PhysicsBake` frames.

use crate::bake::{PhysicsBake, PhysicsBakeCache};
use crate::cloth_sim::{simulate_cloth_mesh, ClothBakeResult, ClothMeshSpec};
use crate::rigid_body::{
    validate_physics_scene, ContactEventRecord, PhysicsBodyKind, PhysicsBodySpec,
    PhysicsJointKind, PhysicsJointSpec, PhysicsSceneSpec, PhysicsShapeSpec, PhysicsStepFrame,
    TimedImpulseSpec, DEFAULT_FIXED_DT, DEFAULT_GRAVITY_M_S2,
};
use crate::soft_body::{simulate_soft_body, SoftBodyBake, SoftBodySpec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

const FORBIDDEN_INTENT_FIELDS: &[&str] = &[
    "frames",
    "channels",
    "manualPoses",
    "manual_poses",
    "keyframes",
    "rawPoses",
    "raw_poses",
    "vertices",
    "positions",
    "code",
    "script",
    "expression",
    "eval",
];

/// Scans the raw JSON tree for forbidden frame/curve/code authoring fields.
pub fn validate_intent_json_raw(raw: &Value) -> Result<(), String> {
    fn walk(val: &Value, path: &str) -> Result<(), String> {
        match val {
            Value::Object(map) => {
                for (k, v) in map {
                    if FORBIDDEN_INTENT_FIELDS.iter().any(|&f| k == f) {
                        return Err(format!(
                            "[PERIKSA] Forbidden frame/curve authoring field '{}.{}' in physics_intent; declare physical parameters only",
                            path, k
                        ));
                    }
                    walk(v, &format!("{}.{}", path, k))?;
                }
            }
            Value::Array(arr) => {
                for (idx, item) in arr.iter().enumerate() {
                    walk(item, &format!("{}[{}]", path, idx))?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    if !raw.is_object() {
        return Err("[PERIKSA] physics_intent payload must be a JSON object".to_string());
    }
    walk(raw, "$")
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsInitialState {
    #[serde(default)]
    pub pos: Option<[f32; 3]>,
    #[serde(default)]
    pub rot_quat: Option<[f32; 4]>,
    #[serde(default)]
    pub vel: Option<[f32; 3]>,
    #[serde(default)]
    pub ang_vel: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsObjectParams {
    #[serde(default = "default_mass")]
    pub mass_kg: f32,
    #[serde(default = "default_restitution")]
    pub restitution: f32,
    #[serde(default = "default_friction")]
    pub friction: f32,
    #[serde(default)]
    pub linear_damping: f32,
    #[serde(default = "default_ang_damping")]
    pub angular_damping: f32,
    #[serde(default = "default_sphere_shape")]
    pub shape: PhysicsShapeSpec,
    /// Optional declarative collider reference (`prop:<id>`, `set:<id>`, or glTF path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider: Option<String>,
    #[serde(default)]
    pub initial: Option<PhysicsInitialState>,
    #[serde(default)]
    pub kind: PhysicsBodyKind,
}

fn default_mass() -> f32 {
    1.0
}
fn default_restitution() -> f32 {
    0.5
}
fn default_friction() -> f32 {
    0.5
}
fn default_ang_damping() -> f32 {
    0.05
}
fn default_sphere_shape() -> PhysicsShapeSpec {
    PhysicsShapeSpec::Sphere { radius_m: 0.2 }
}

impl Default for PhysicsObjectParams {
    fn default() -> Self {
        Self {
            mass_kg: 1.0,
            restitution: 0.5,
            friction: 0.5,
            linear_damping: 0.0,
            angular_damping: 0.05,
            shape: default_sphere_shape(),
            collider: None,
            initial: None,
            kind: PhysicsBodyKind::Dynamic,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsIntentObjectEntry {
    pub id: String,
    #[serde(flatten)]
    pub params: PhysicsObjectParams,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsImpulseIntent {
    #[serde(default)]
    pub at_sec: f32,
    pub object: String,
    pub impulse: [f32; 3],
    #[serde(default)]
    pub torque_impulse: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsIntentDoc {
    pub intent: String,
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub physics: Option<PhysicsObjectParams>,
    #[serde(default)]
    pub objects: Vec<PhysicsIntentObjectEntry>,
    #[serde(default)]
    pub impulse: Option<[f32; 3]>,
    #[serde(default)]
    pub at_sec: Option<f32>,
    #[serde(default)]
    pub impulses: Vec<PhysicsImpulseIntent>,
    #[serde(default)]
    pub constraints: Vec<PhysicsJointSpec>,
    #[serde(default)]
    pub floor: Option<bool>,
    #[serde(default)]
    pub floor_y: Option<f32>,
    #[serde(default)]
    pub gravity: Option<[f32; 3]>,
    #[serde(default)]
    pub wind: Option<[f32; 3]>,
    #[serde(default)]
    pub wind_gust_amp: Option<[f32; 3]>,
    #[serde(default)]
    pub wind_gust_hz: Option<f32>,
    #[serde(default)]
    pub duration_sec: Option<f32>,
    #[serde(default)]
    pub fps: Option<f32>,
    #[serde(default)]
    pub cloth: Option<ClothMeshSpec>,
    #[serde(default)]
    pub soft_body: Option<SoftBodySpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeformableIntentResult {
    Cloth {
        duration_sec: f32,
        sample_fps: f32,
        bake: ClothBakeResult,
    },
    SoftBody {
        duration_sec: f32,
        sample_fps: f32,
        bake: SoftBodyBake,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsIntentResult {
    pub intent: String,
    pub bake_key: String,
    pub cache_hit: bool,
    pub solver_version: u32,
    pub duration_sec: f32,
    pub sample_fps: f32,
    pub frames: Vec<PhysicsStepFrame>,
    pub contact_events: Vec<ContactEventRecord>,
    pub scene: PhysicsSceneSpec,
}

fn to_body_spec(id: String, p: &PhysicsObjectParams, default_pos: [f32; 3]) -> PhysicsBodySpec {
    let init = p.initial.as_ref();
    PhysicsBodySpec {
        id,
        kind: p.kind,
        shape: if let Some(ref col) = p.collider {
            PhysicsShapeSpec::MeshRef {
                source: col.clone(),
            }
        } else {
            p.shape.clone()
        },
        mass_kg: p.mass_kg,
        restitution: p.restitution,
        friction: p.friction,
        linear_damping: p.linear_damping,
        angular_damping: p.angular_damping,
        position: init.and_then(|i| i.pos).unwrap_or(default_pos),
        rotation_xyzw: init.and_then(|i| i.rot_quat).unwrap_or([0.0, 0.0, 0.0, 1.0]),
        linear_velocity: init.and_then(|i| i.vel).unwrap_or([0.0, 0.0, 0.0]),
        angular_velocity: init.and_then(|i| i.ang_vel).unwrap_or([0.0, 0.0, 0.0]),
        collision_group: 0xFFFF_FFFF,
        collision_mask: 0xFFFF_FFFF,
        is_sensor: false,
        can_sleep: true,
        enable_ccd: true,
    }
}

/// Validates a raw JSON physics intent, rejects forbidden frame-authoring fields,
/// and compiles it into a validated `PhysicsSceneSpec`.
pub fn compile_physics_intent_json(raw: Value) -> Result<(String, PhysicsSceneSpec, f32, f32), String> {
    validate_intent_json_raw(&raw)?;
    let doc: PhysicsIntentDoc = serde_json::from_value(raw)
        .map_err(|e| format!("[PERIKSA] invalid physics_intent schema: {}", e))?;

    let intent_kind = doc.intent.trim().to_ascii_lowercase();
    if !matches!(
        intent_kind.as_str(),
        "drop" | "push" | "pendulum" | "stack" | "scene"
    ) {
        return Err(format!(
            "[PERIKSA] unknown physics_intent '{}' (expected drop|push|pendulum|stack|scene)",
            doc.intent
        ));
    }

    let duration_sec = doc.duration_sec.unwrap_or(2.0);
    let sample_fps = doc.fps.unwrap_or(30.0);
    if !duration_sec.is_finite() || duration_sec <= 0.0 || duration_sec > 120.0 {
        return Err(format!("[PERIKSA] durationSec ({}) must be in (0, 120]", duration_sec));
    }
    if !sample_fps.is_finite() || !(1.0..=240.0).contains(&sample_fps) {
        return Err(format!("[PERIKSA] fps ({}) must be in [1, 240]", sample_fps));
    }

    let mut bodies = Vec::new();
    let mut joints = doc.constraints;
    let mut impulses: Vec<TimedImpulseSpec> = doc
        .impulses
        .into_iter()
        .map(|i| TimedImpulseSpec {
            at_sec: i.at_sec,
            body_id: i.object,
            impulse: i.impulse,
            torque_impulse: i.torque_impulse,
        })
        .collect();

    if doc.floor.unwrap_or(true) {
        bodies.push(PhysicsBodySpec::fixed_floor(
            "floor",
            doc.floor_y.unwrap_or(0.0),
        ));
    }

    if let Some(ref primary) = doc.physics {
        let obj_id = doc
            .object
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "object_1".to_string());
        let default_pos = match intent_kind.as_str() {
            "drop" => [0.0, 2.0, 0.0],
            "pendulum" => [0.15, 2.0, 0.0],
            _ => [0.0, 0.5, 0.0],
        };
        let body = to_body_spec(obj_id.clone(), primary, default_pos);
        if intent_kind == "pendulum" && joints.is_empty() {
            let mut pivot = PhysicsBodySpec::sphere(format!("{}_pivot", obj_id), 1.0, 0.04);
            pivot.kind = PhysicsBodyKind::Fixed;
            pivot.position = [body.position[0] - 0.15, body.position[1] + 1.0, body.position[2]];
            pivot.collision_group = 0;
            joints.push(PhysicsJointSpec {
                id: format!("{}_hinge", obj_id),
                body_a: pivot.id.clone(),
                body_b: obj_id.clone(),
                anchor_a: [0.0, 0.0, 0.0],
                anchor_b: [-0.15, 1.0, 0.0],
                kind: PhysicsJointKind::Hinge {
                    axis: [0.0, 0.0, 1.0],
                    limits_rad: None,
                    motor_target_vel: None,
                    motor_max_force: None,
                },
                contacts_enabled: false,
            });
            bodies.push(pivot);
        }
        bodies.push(body);
        if let Some(imp) = doc.impulse {
            impulses.push(TimedImpulseSpec {
                at_sec: doc.at_sec.unwrap_or(0.0),
                body_id: obj_id,
                impulse: imp,
                torque_impulse: None,
            });
        }
    } else if !doc.objects.is_empty() {
        for (idx, item) in doc.objects.iter().enumerate() {
            bodies.push(to_body_spec(
                item.id.clone(),
                &item.params,
                [0.0, 0.5 + idx as f32 * 0.6, 0.0],
            ));
        }
    } else if let Some(obj_id) = doc.object.clone().filter(|s| !s.trim().is_empty()) {
        let mut fallback = PhysicsObjectParams::default();
        if let Some(imp) = doc.impulse {
            impulses.push(TimedImpulseSpec {
                at_sec: doc.at_sec.unwrap_or(0.0),
                body_id: obj_id.clone(),
                impulse: imp,
                torque_impulse: None,
            });
        }
        if intent_kind == "drop" {
            fallback.initial = Some(PhysicsInitialState {
                pos: Some([0.0, 2.0, 0.0]),
                ..Default::default()
            });
        }
        bodies.push(to_body_spec(obj_id, &fallback, [0.0, 2.0, 0.0]));
    } else {
        return Err("[PERIKSA] physics_intent requires `physics` or non-empty `objects`".to_string());
    }

    let force_field = if doc.wind.is_some() || doc.wind_gust_amp.is_some() {
        Some(crate::sim_core::SimForceField {
            gravity: doc.gravity.unwrap_or(DEFAULT_GRAVITY_M_S2),
            wind_accel: doc.wind.unwrap_or([0.0, 0.0, 0.0]),
            wind_gust_amp: doc.wind_gust_amp.unwrap_or([0.0, 0.0, 0.0]),
            wind_gust_hz: doc.wind_gust_hz.unwrap_or(1.4),
        })
    } else {
        None
    };

    let scene = PhysicsSceneSpec {
        gravity: doc.gravity.unwrap_or(DEFAULT_GRAVITY_M_S2),
        fixed_dt: DEFAULT_FIXED_DT,
        bodies,
        joints,
        impulses,
        force_field,
    };
    validate_physics_scene(&scene)?;
    Ok((intent_kind, scene, duration_sec, sample_fps))
}

/// Validates and simulates a declarative `"cloth"` or `"soft_body"` physics intent.
pub fn evaluate_deformable_intent_json(raw: Value) -> Result<DeformableIntentResult, String> {
    validate_intent_json_raw(&raw)?;
    let doc: PhysicsIntentDoc = serde_json::from_value(raw)
        .map_err(|e| format!("[PERIKSA] Invalid deformable physics_intent JSON: {}", e))?;
    let intent_kind = doc.intent.trim().to_ascii_lowercase();
    let duration_sec = doc.duration_sec.unwrap_or(1.0);
    let sample_fps = doc.fps.unwrap_or(30.0);
    let floor_y = if doc.floor.unwrap_or(true) {
        Some(doc.floor_y.unwrap_or(0.0))
    } else {
        None
    };

    match intent_kind.as_str() {
        "cloth" => {
            let mut spec = doc.cloth.unwrap_or_default();
            if let Some(w) = doc.wind {
                spec.wind_accel = w;
            }
            if let Some(ga) = doc.wind_gust_amp {
                spec.wind_gust_amp = ga;
            }
            if let Some(hz) = doc.wind_gust_hz {
                spec.wind_gust_hz = hz;
            }
            let bake = simulate_cloth_mesh(&spec, &[], floor_y, duration_sec, sample_fps)?;
            Ok(DeformableIntentResult::Cloth {
                duration_sec,
                sample_fps,
                bake,
            })
        }
        "soft_body" | "softbody" => {
            let mut spec = doc.soft_body.unwrap_or_default();
            if let Some(w) = doc.wind {
                spec.wind_accel = w;
            }
            if let Some(ga) = doc.wind_gust_amp {
                spec.wind_gust_amp = ga;
            }
            if let Some(hz) = doc.wind_gust_hz {
                spec.wind_gust_hz = hz;
            }
            let bake = simulate_soft_body(&spec, &[], floor_y, duration_sec, sample_fps)?;
            Ok(DeformableIntentResult::SoftBody {
                duration_sec,
                sample_fps,
                bake,
            })
        }
        _ => Err(format!(
            "[PERIKSA] Unsupported deformable intent '{}'; expected 'cloth' or 'soft_body'",
            doc.intent
        )),
    }
}

/// Validates, compiles, simulates, and caches a `physics_intent` document deterministically.
pub fn evaluate_physics_intent_cached(
    raw: Value,
    cache: Option<&mut PhysicsBakeCache>,
) -> Result<PhysicsIntentResult, String> {
    let (intent, scene, duration_sec, sample_fps) = compile_physics_intent_json(raw)?;
    let (bake, cache_hit): (Arc<PhysicsBake>, bool) = if let Some(c) = cache {
        c.get_or_bake(&scene, duration_sec, sample_fps)?
    } else {
        (Arc::new(PhysicsBake::generate(&scene, duration_sec, sample_fps)?), false)
    };

    Ok(PhysicsIntentResult {
        intent,
        bake_key: bake.key.clone(),
        cache_hit,
        solver_version: bake.solver_version,
        duration_sec: bake.duration_sec,
        sample_fps: bake.sample_fps,
        frames: bake.frames.clone(),
        contact_events: bake.contact_events.clone(),
        scene,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn valid_drop_intent_produces_moving_frames_and_caches() {
        let mut cache = PhysicsBakeCache::default();
        let intent = json!({
            "intent": "drop",
            "object": "ball",
            "physics": {
                "massKg": 0.45,
                "restitution": 0.6,
                "friction": 0.4,
                "shape": { "type": "sphere", "radiusM": 0.11 },
                "initial": { "pos": [0.0, 2.0, 0.0], "vel": [0.0, 0.0, 0.0] }
            }
        });
        let r1 = evaluate_physics_intent_cached(intent.clone(), Some(&mut cache)).expect("valid intent");
        assert!(!r1.cache_hit);
        assert!(r1.frames.len() > 1);
        let y0 = r1.frames.first().unwrap().bodies["ball"].position[1];
        let y_mid = r1.frames[r1.frames.len() / 2].bodies["ball"].position[1];
        assert!(y_mid < y0, "ball must fall downward from y={y0}");

        let r2 = evaluate_physics_intent_cached(intent, Some(&mut cache)).expect("cached intent");
        assert!(r2.cache_hit);
        assert_eq!(r1.bake_key, r2.bake_key);
    }

    #[test]
    fn rejects_invalid_params_and_forbidden_frame_fields_with_periksa() {
        let bad_mass = json!({
            "intent": "drop",
            "object": "ball",
            "physics": { "massKg": -1.0 }
        });
        let err = evaluate_physics_intent_cached(bad_mass, None).expect_err("negative mass");
        assert!(err.contains("[PERIKSA]"), "err={err}");

        for field in ["frames", "channels", "manualPoses"] {
            let forbidden = json!({
                "intent": "drop",
                "object": "ball",
                field: [[0.0, 0.0, 0.0]]
            });
            let err_f = evaluate_physics_intent_cached(forbidden, None).expect_err("forbidden field");
            assert!(err_f.contains("[PERIKSA]"), "err={err_f}");
        }
    }

    #[test]
    fn generic_wind_intent_drives_rigid_bodies_cloth_and_soft_bodies() {
        let rb_wind = json!({
            "intent": "drop",
            "floor": false,
            "gravity": [0.0, 0.0, 0.0],
            "wind": [6.0, 0.0, 0.0],
            "objects": [
                { "id": "light", "massKg": 0.2, "initial": { "pos": [0.0, 1.0, 0.0] } },
                { "id": "heavy", "massKg": 5.0, "initial": { "pos": [0.0, 1.0, 0.0] } }
            ],
            "durationSec": 0.8,
            "fps": 30.0
        });
        let rb_res = evaluate_physics_intent_cached(rb_wind, None).expect("rb wind");
        let last = rb_res.frames.last().unwrap();
        let x_light = last.bodies["light"].position[0];
        let x_heavy = last.bodies["heavy"].position[0];
        assert!(x_light > x_heavy && x_heavy > 0.01, "light={x_light}, heavy={x_heavy}");

        let cloth_no_wind = json!({
            "intent": "cloth",
            "durationSec": 0.5,
            "fps": 30.0
        });
        let cloth_wind = json!({
            "intent": "cloth",
            "wind": [6.0, 0.0, 12.0],
            "durationSec": 0.5,
            "fps": 30.0
        });
        let DeformableIntentResult::Cloth { bake: cb_none, .. } =
            evaluate_deformable_intent_json(cloth_no_wind).expect("cloth no wind")
        else {
            panic!("expected Cloth");
        };
        let DeformableIntentResult::Cloth { bake: cb, .. } =
            evaluate_deformable_intent_json(cloth_wind).expect("cloth wind")
        else {
            panic!("expected Cloth");
        };
        let free_none = cb_none.frames.last().unwrap().vertices.last().unwrap();
        let free_wind = cb.frames.last().unwrap().vertices.last().unwrap();
        assert!(
            free_wind[2] > free_none[2] + 0.02,
            "wind must deflect cloth free edge along +Z: none={free_none:?} wind={free_wind:?}"
        );

        let sb_wind = json!({
            "intent": "soft_body",
            "wind": [8.0, 0.0, 0.0],
            "durationSec": 0.5,
            "fps": 30.0
        });
        let DeformableIntentResult::SoftBody { bake: sb, .. } =
            evaluate_deformable_intent_json(sb_wind).expect("soft body wind")
        else {
            panic!("expected SoftBody");
        };
        assert!(sb.frames.last().unwrap().vertices[0][0] > sb.frames[0].vertices[0][0] + 0.05);
    }
}
