//! Fase 1A — Decoupled Universal Motion JSON Contract (`aetheria.universal-motion/v1`),
//! schema versioning, v0->v1 migration, and strict `[CHECK]` validation.

use crate::core::action::ActionClip;
use crate::core::dope_ops::TimelineMarker;
use crate::core::effects::{validate_effects, EffectSpec};
use crate::core::interaction::{AttachmentEdge, AttachmentGraph};
use crate::core::interpolation::{
    is_supported_ease, EasingDir, FcurveSpec, HandleType, InterpMode, KeyframeType,
};
use crate::core::overlay::NlaStack;
use crate::core::registry::{ChannelRegistry, CustomBoneBinding};
use crate::core::timeline::driver_eval::SceneDriverSpec;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const UNIVERSAL_MOTION_SCHEMA: &str = "aetheria.universal-motion/v1";
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const MAX_DOC_ENTITIES: usize = 256;
pub const MAX_TIMELINE_ITEMS: usize = 512;
pub const MAX_CHANNELS: usize = 2048;
pub const MAX_PATH_POINTS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UniversalDomain {
    Rig,
    Object,
    Camera,
    Html2d,
    Svg,
    Text,
    Shape,
    Effects,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformSpec {
    #[serde(default)]
    pub pos: Option<[f32; 3]>,
    #[serde(default, alias = "rot_euler_deg")]
    pub rot_euler_deg: Option<[f32; 3]>,
    #[serde(default, alias = "rot_quat")]
    pub rot_quat: Option<[f32; 4]>,
    #[serde(default)]
    pub scale: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentSpec {
    pub parent_id: String,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default, alias = "from_t")]
    pub from_t: Option<f32>,
    #[serde(default, alias = "to_t")]
    pub to_t: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalActor {
    pub id: String,
    #[serde(default = "default_rig_domain")]
    pub domain: UniversalDomain,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub transform: TransformSpec,
    #[serde(default)]
    pub metadata: HashMap<String, Value>,
}

fn default_rig_domain() -> UniversalDomain {
    UniversalDomain::Rig
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalObject {
    pub id: String,
    #[serde(default = "default_object_domain")]
    pub domain: UniversalDomain,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub transform: TransformSpec,
    #[serde(default)]
    pub anchors: HashMap<String, [f32; 3]>,
    #[serde(default)]
    pub attach: Option<AttachmentSpec>,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    #[serde(default)]
    pub metadata: HashMap<String, Value>,
}

fn default_object_domain() -> UniversalDomain {
    UniversalDomain::Object
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalCamera {
    pub id: String,
    #[serde(default = "default_cam_mode")]
    pub mode: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub transform: TransformSpec,
    #[serde(default = "default_fov")]
    pub fov: f32,
    /// Depth-of-field focus distance (scene units, K-MOT10).
    #[serde(default = "default_focus_distance")]
    pub focus_distance: f32,
    /// Depth-of-field f-stop (K-MOT10).
    #[serde(default = "default_f_stop")]
    pub f_stop: f32,
}

fn default_focus_distance() -> f32 {
    10.0
}
fn default_f_stop() -> f32 {
    2.8
}
fn default_cam_mode() -> String {
    "track".to_string()
}
fn default_fov() -> f32 {
    36.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalTarget {
    pub id: String,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub offset: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalAction {
    pub name: String,
    #[serde(default)]
    pub target: Option<UniversalTarget>,
    #[serde(default)]
    pub params: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalKeyframe {
    pub t: f32,
    pub value: f32,
    #[serde(default)]
    pub ease: Option<String>,
    #[serde(default)]
    pub bezier: Option<[f32; 4]>,
    /// K-MOT3 2D Graph Editor handles `(time, value)`.
    #[serde(default)]
    pub handle_left: Option<[f32; 2]>,
    #[serde(default)]
    pub handle_right: Option<[f32; 2]>,
    #[serde(default)]
    pub handle_type: HandleType,
    #[serde(default)]
    pub interpolation: Option<InterpMode>,
    #[serde(default)]
    pub easing_dir: EasingDir,
    #[serde(default = "default_back_overshoot")]
    pub back_overshoot: f32,
    #[serde(default)]
    pub elastic_amplitude: f32,
    #[serde(default)]
    pub elastic_period: f32,
    #[serde(default)]
    pub keyframe_type: KeyframeType,
}

fn default_back_overshoot() -> f32 {
    1.70158
}

impl UniversalKeyframe {
    /// Converts this JSON keyframe to the kernel [`ScalarKeyframe`] (K-MOT3 fields carried).
    pub fn to_scalar(&self) -> crate::core::interpolation::ScalarKeyframe {
        crate::core::interpolation::ScalarKeyframe {
            t: self.t,
            value: self.value,
            ease: self.ease.clone(),
            bezier: self.bezier,
            handle_left: self.handle_left,
            handle_right: self.handle_right,
            handle_type: self.handle_type,
            handle_left_type: None,
            handle_right_type: None,
            interpolation: self.interpolation,
            easing_dir: self.easing_dir,
            back_overshoot: self.back_overshoot,
            elastic_amplitude: self.elastic_amplitude,
            elastic_period: self.elastic_period,
            keyframe_type: self.keyframe_type,
        }
    }
}

/// A standalone F-Curve channel with full modifier spec (K-MOT13): the
/// declarative form an LLM emits instead of hundreds of baked keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FcurveChannelSpec {
    pub target_id: String,
    pub channel: String,
    #[serde(default)]
    pub keys: Vec<UniversalKeyframe>,
    #[serde(default)]
    pub spec: FcurveSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalChannelTrack {
    pub target_id: String,
    pub channel: String,
    #[serde(default = "default_weight")]
    pub weight: f32,
    #[serde(default)]
    pub blend_mode: Option<String>,
    #[serde(default)]
    pub keys: Vec<UniversalKeyframe>,
}

fn default_weight() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalTimelineItem {
    pub id: String,
    pub t: [f32; 2],
    pub target_id: String,
    pub domain: UniversalDomain,
    #[serde(default)]
    pub action: Option<UniversalAction>,
    #[serde(default)]
    pub transform: Option<TransformSpec>,
    #[serde(default)]
    pub path_points: Vec<[f32; 3]>,
    #[serde(default)]
    pub ease: Option<String>,
    #[serde(default = "default_weight")]
    pub weight: f32,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigExtensionSpec {
    #[serde(default)]
    pub actor_rig_ref: Option<String>,
    #[serde(default)]
    pub control_rig_layer_mode: Option<String>,
    #[serde(default)]
    pub personality: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsMode {
    #[default]
    PropOnly,
    Ballistic,
    RagdollSegment,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsExtensionSpec {
    #[serde(default)]
    pub mode: PhysicsMode,
    #[serde(default)]
    pub collision_layer: Option<String>,
    #[serde(default)]
    pub intent_ref: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MocapExtensionSpec {
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub stabilize_lr_swaps: bool,
    #[serde(default)]
    pub foot_lock_hysteresis: Option<f32>,
    #[serde(default)]
    pub additive_layer_weight: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacialExtensionSpec {
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default)]
    pub blink_auto: bool,
    #[serde(default)]
    pub gaze_target_id: Option<String>,
    #[serde(default)]
    pub lipsync_clip_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryExtensionSpec {
    #[serde(default)]
    pub vrm_spring_scale: Option<f32>,
    #[serde(default)]
    pub cloth_wind: Option<[f32; 3]>,
    #[serde(default)]
    pub angular_spring_damping: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraTrackingExtensionSpec {
    #[serde(default)]
    pub follow_target_id: Option<String>,
    #[serde(default)]
    pub framing: Option<String>,
    #[serde(default)]
    pub lead_sec: Option<f32>,
    #[serde(default)]
    pub axis_180_deg: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionExtensionsSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_profile: Option<RigExtensionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<PhysicsExtensionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mocap: Option<MocapExtensionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facial: Option<FacialExtensionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<SecondaryExtensionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_tracking: Option<CameraTrackingExtensionSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalMotionDoc {
    pub schema: String,
    pub schema_version: u32,
    pub duration: f32,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default)]
    pub actors: Vec<UniversalActor>,
    #[serde(default)]
    pub objects: Vec<UniversalObject>,
    #[serde(default)]
    pub cameras: Vec<UniversalCamera>,
    #[serde(default)]
    pub custom_channels: Vec<CustomBoneBinding>,
    #[serde(default)]
    pub timeline: Vec<UniversalTimelineItem>,
    #[serde(default)]
    pub channels: Vec<UniversalChannelTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<MotionExtensionsSpec>,
    // --- K-MOT13 (v2, fully backward compatible: all default-empty) ---
    /// Reusable slotted action clips referenced by NLA strips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionClip>,
    /// Per-entity NLA stacks by entity id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub nla_tracks: std::collections::BTreeMap<String, NlaStack>,
    /// Standalone F-Curve channels with modifier specs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fcurve_channels: Vec<FcurveChannelSpec>,
    /// Scene drivers (K-MOT9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drivers: Vec<SceneDriverSpec>,
    /// Timeline markers (word-sync, beats, camera cuts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<TimelineMarker>,
}

fn default_fps() -> u32 {
    30
}

/// Migrates legacy/v0 JSON (e.g. `version: 0` or `RigFilmSpec`-shaped `actors`/`stage.props`/`camera`/`timeline`)
/// cleanly into `aetheria.universal-motion/v1` without dropping timeline, props, or camera data, and validates it.
pub fn migrate_universal_motion_json(mut raw: Value) -> Result<UniversalMotionDoc, String> {
    let obj = raw
        .as_object_mut()
        .ok_or_else(|| "[CHECK] Universal Motion JSON must be an object".to_string())?;

    let ver_val = obj
        .get("schemaVersion")
        .or_else(|| obj.get("schema_version"))
        .or_else(|| obj.get("version"));
    let ver = if let Some(v) = ver_val {
        let u = v.as_u64().ok_or_else(|| {
            format!(
                "[CHECK] schemaVersion/version must be a non-negative integer (got {})",
                v
            )
        })?;
        u32::try_from(u)
            .map_err(|_| format!("[CHECK] schemaVersion={} exceeds u32 range", u))?
    } else {
        0
    };

    if ver > CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "[CHECK] schemaVersion={} is newer than supported version ({})",
            ver, CURRENT_SCHEMA_VERSION
        ));
    }

    if ver == 0 || !obj.contains_key("schema") {
        obj.insert(
            "schema".into(),
            Value::String(UNIVERSAL_MOTION_SCHEMA.into()),
        );
        obj.insert("schemaVersion".into(), Value::from(CURRENT_SCHEMA_VERSION));
        if !obj.contains_key("duration") {
            let max_t = obj
                .get("timeline")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| it.get("t").and_then(Value::as_array))
                        .filter_map(|pair| pair.get(1).and_then(Value::as_f64))
                        .fold(1.0f64, f64::max)
                })
                .unwrap_or(1.0);
            obj.insert("duration".into(), Value::from(max_t));
        }

        // Preserve legacy `actors[]` `pos`/`yawDeg` into `transform` when absent
        if let Some(actors) = obj.get_mut("actors").and_then(Value::as_array_mut) {
            for a in actors {
                if let Some(am) = a.as_object_mut() {
                    if !am.contains_key("transform") {
                        let pos = am.get("pos").cloned();
                        let yaw = am.get("yawDeg").and_then(Value::as_f64);
                        if pos.is_some() || yaw.is_some() {
                            let mut tr = serde_json::Map::new();
                            if let Some(p) = pos {
                                tr.insert("pos".into(), p);
                            }
                            if let Some(y) = yaw {
                                tr.insert("rotEulerDeg".into(), serde_json::json!([0.0, y, 0.0]));
                            }
                            am.insert("transform".into(), Value::Object(tr));
                        }
                    }
                }
            }
        }

        // Migrate legacy `stage.props` -> `objects` preserving transform, anchors, and attachTo
        if !obj.contains_key("objects") {
            if let Some(props) = obj
                .get("stage")
                .and_then(|s| s.get("props"))
                .and_then(Value::as_array)
                .cloned()
            {
                let migrated: Vec<Value> = props
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                        let kind = p.get("kind").and_then(Value::as_str).unwrap_or("box").to_string();
                        let pos = p.get("pos").cloned().unwrap_or_else(|| serde_json::json!([0.0, 0.0, 0.0]));
                        let yaw = p.get("yawDeg").and_then(Value::as_f64).unwrap_or(0.0);
                        let scale_opt = p.get("scale").cloned();
                        let mut tr = serde_json::json!({
                            "pos": pos,
                            "rotEulerDeg": [0.0, yaw, 0.0]
                        });
                        if let Some(sc) = scale_opt {
                            tr.as_object_mut().expect("obj").insert("scale".into(), sc);
                        }
                        let mut obj_val = serde_json::json!({
                            "id": if id.trim().is_empty() { format!("prop_{i}") } else { id },
                            "domain": "object",
                            "kind": kind,
                            "transform": tr
                        });
                        if let Some(att) = p.get("attachTo") {
                            if let (Some(parent), Some(att_obj)) = (att.get("actor").and_then(Value::as_str), obj_val.as_object_mut()) {
                                att_obj.insert("attach".into(), serde_json::json!({
                                    "parentId": parent,
                                    "anchor": att.get("bone").cloned().unwrap_or(Value::Null),
                                    "offset": att.get("offset").cloned().unwrap_or_else(|| serde_json::json!([0.0, 0.0, 0.0])),
                                    "fromT": att.get("fromT").cloned().unwrap_or(Value::Null),
                                    "toT": att.get("toT").cloned().unwrap_or(Value::Null),
                                }));
                            }
                        }
                        obj_val
                    })
                    .collect();
                obj.insert("objects".into(), Value::Array(migrated));
            }
        }

        // Migrate legacy `camera` -> `cameras` preserving eyePos/transform/target/fov
        if !obj.contains_key("cameras") {
            if let Some(cams) = obj.get("camera").and_then(Value::as_array).cloned() {
                let migrated: Vec<Value> = cams
                    .into_iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let mut cam_val = serde_json::json!({
                            "id": format!("cam_{i}"),
                            "mode": c.get("mode").and_then(Value::as_str).unwrap_or("track"),
                            "target": c.get("target").cloned().unwrap_or(Value::Null),
                            "fov": c.get("fov").and_then(Value::as_f64).unwrap_or(36.0)
                        });
                        if let Some(eye) = c.get("eyePos").cloned() {
                            cam_val
                                .as_object_mut()
                                .expect("obj")
                                .insert("transform".into(), serde_json::json!({ "pos": eye }));
                        }
                        cam_val
                    })
                    .collect();
                obj.insert("cameras".into(), Value::Array(migrated));
            }
        }

        // Migrate legacy Rig `timeline[]` entries (`actor`, `base`, `ease`) -> `UniversalTimelineItem`
        if let Some(tl) = obj.get_mut("timeline").and_then(Value::as_array_mut) {
            for (i, item) in tl.iter_mut().enumerate() {
                if let Some(im) = item.as_object_mut() {
                    if !im.contains_key("id") {
                        im.insert("id".into(), Value::String(format!("tl_{i}")));
                    }
                    if !im.contains_key("targetId") {
                        if let Some(actor) = im.get("actor").and_then(Value::as_str) {
                            im.insert("targetId".into(), Value::String(actor.to_string()));
                        }
                    }
                    if !im.contains_key("domain") {
                        im.insert("domain".into(), Value::String("rig".into()));
                    }
                    if !im.contains_key("action") {
                        if let Some(base) = im.get("base").and_then(Value::as_str) {
                            let mut target = None;
                            if let Some(rp) = im.get("reachProp").and_then(Value::as_str) {
                                target = Some(serde_json::json!({ "id": rp }));
                            } else if let Some(ft) = im.get("focusTarget").and_then(Value::as_str) {
                                target = Some(serde_json::json!({ "id": ft }));
                            }
                            let mut act = serde_json::json!({ "name": base });
                            if let Some(t) = target {
                                act.as_object_mut().expect("obj").insert("target".into(), t);
                            }
                            im.insert("action".into(), act);
                        }
                    }
                }
            }
        }
    }

    let doc: UniversalMotionDoc = serde_json::from_value(raw)
        .map_err(|e| format!("[CHECK] Failed to parse UniversalMotionDoc: {}", e))?;
    validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

fn check_vec3(v: [f32; 3], ctx: &str, max_abs: f32) -> Result<(), String> {
    if v.iter().any(|x| !x.is_finite() || x.abs() > max_abs) {
        return Err(format!(
            "[CHECK] {} must be finite with |v| <= {}",
            ctx, max_abs
        ));
    }
    Ok(())
}

fn validate_transform(t: &TransformSpec, ctx: &str) -> Result<(), String> {
    if let Some(p) = t.pos {
        check_vec3(p, &format!("{ctx}.pos"), 500.0)?;
    }
    if let Some(r) = t.rot_euler_deg {
        check_vec3(r, &format!("{ctx}.rotEulerDeg"), 36000.0)?;
    }
    if let Some(q) = t.rot_quat {
        let norm_sq: f32 = q.iter().map(|x| x * x).sum();
        if q.iter().any(|x| !x.is_finite()) || norm_sq < 1e-6 || norm_sq > 1e4 {
            return Err(format!(
                "[CHECK] {ctx}.rotQuat is invalid (zero, extreme, or NaN)"
            ));
        }
    }
    if let Some(s) = t.scale {
        if s.iter().any(|x| !x.is_finite() || *x <= 0.0 || *x > 100.0) {
            return Err(format!("[CHECK] {ctx}.scale must be in (0..=100]"));
        }
    }
    Ok(())
}

fn domain_compatible_with_channel(
    entity_dom: UniversalDomain,
    channel_dom: UniversalDomain,
) -> bool {
    if entity_dom == channel_dom {
        return true;
    }
    let is_2d = |d| {
        matches!(
            d,
            UniversalDomain::Html2d
                | UniversalDomain::Svg
                | UniversalDomain::Text
                | UniversalDomain::Shape
                | UniversalDomain::Effects
        )
    };
    is_2d(entity_dom) && (is_2d(channel_dom))
}

pub fn validate_universal_motion_doc(doc: &UniversalMotionDoc) -> Result<(), String> {
    let reg = ChannelRegistry::with_builtin_domains();
    validate_universal_motion_doc_with_registry(doc, &reg)
}

pub fn validate_universal_motion_doc_with_registry(
    doc: &UniversalMotionDoc,
    base_registry: &ChannelRegistry,
) -> Result<(), String> {
    if doc.schema.trim() != UNIVERSAL_MOTION_SCHEMA {
        return Err(format!(
            "[CHECK] schema must be '{}' (got '{}')",
            UNIVERSAL_MOTION_SCHEMA, doc.schema
        ));
    }
    if doc.schema_version != CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "[CHECK] schemaVersion must be {} (got {})",
            CURRENT_SCHEMA_VERSION, doc.schema_version
        ));
    }
    if !doc.duration.is_finite() || doc.duration <= 0.0 || doc.duration > 3600.0 {
        return Err(format!(
            "[CHECK] duration must be in (0..=3600] seconds (got {})",
            doc.duration
        ));
    }
    if doc.fps < 1 || doc.fps > 120 {
        return Err(format!("[CHECK] fps must be 1..=120 (got {})", doc.fps));
    }
    if doc.actors.len() + doc.objects.len() + doc.cameras.len() > MAX_DOC_ENTITIES {
        return Err(format!(
            "[CHECK] Total entities exceed limit {}",
            MAX_DOC_ENTITIES
        ));
    }
    if doc.timeline.len() > MAX_TIMELINE_ITEMS {
        return Err(format!(
            "[CHECK] timeline exceeds limit {}",
            MAX_TIMELINE_ITEMS
        ));
    }
    if doc.channels.len() > MAX_CHANNELS {
        return Err(format!(
            "[CHECK] channels exceed limit {}",
            MAX_CHANNELS
        ));
    }

    let mut effective_reg = ChannelRegistry::with_builtin_domains();
    for cid in base_registry.all_ids() {
        if effective_reg.get(cid).is_none() {
            if let Some(meta) = base_registry.get(cid) {
                let _ = effective_reg.register_channel(meta.clone());
            }
        }
    }
    for (ci, cb) in doc.custom_channels.iter().enumerate() {
        effective_reg
            .register_custom_bone_channel(cb.clone())
            .map_err(|e| {
                format!(
                    "[CHECK] customChannels[{ci}]: {}",
                    e.trim_start_matches("[CHECK] ")
                )
            })?;
    }
    effective_reg.validate_dependencies()?;

    let mut entity_domains: HashMap<String, UniversalDomain> = HashMap::new();
    let mut ids = HashSet::new();
    let mut all_ids_vec = Vec::new();
    for (i, a) in doc.actors.iter().enumerate() {
        if a.id.trim().is_empty() || !ids.insert(a.id.clone()) {
            return Err(format!(
                "[CHECK] actors[{i}].id '{}' is empty or duplicate",
                a.id
            ));
        }
        if a.domain != UniversalDomain::Rig {
            return Err(format!("[CHECK] actors[{i}].domain must be 'rig'"));
        }
        entity_domains.insert(a.id.clone(), a.domain);
        all_ids_vec.push(a.id.clone());
        validate_transform(&a.transform, &format!("actors[{i}]"))?;
    }
    for (i, o) in doc.objects.iter().enumerate() {
        if o.id.trim().is_empty() || !ids.insert(o.id.clone()) {
            return Err(format!(
                "[CHECK] objects[{i}].id '{}' is empty or duplicate",
                o.id
            ));
        }
        if matches!(o.domain, UniversalDomain::Rig | UniversalDomain::Camera) {
            return Err(format!(
                "[CHECK] objects[{i}].domain cannot be 'rig' or 'camera'"
            ));
        }
        entity_domains.insert(o.id.clone(), o.domain);
        all_ids_vec.push(o.id.clone());
        validate_transform(&o.transform, &format!("objects[{i}]"))?;
        for (aname, &apos) in &o.anchors {
            check_vec3(apos, &format!("objects[{i}].anchors.{aname}"), 100.0)?;
        }
        if let Some(att) = &o.attach {
            check_vec3(att.offset, &format!("objects[{i}].attach.offset"), 50.0)?;
            if let Some(f) = att.from_t {
                if !f.is_finite() || f < 0.0 || f > doc.duration + 1e-4 {
                    return Err(format!(
                        "[CHECK] objects[{i}].attach.fromT={f} is invalid (must be 0..=duration)"
                    ));
                }
            }
            if let Some(to) = att.to_t {
                if !to.is_finite() || to < 0.0 || to > doc.duration + 1e-4 {
                    return Err(format!(
                        "[CHECK] objects[{i}].attach.toT={to} is invalid (must be 0..=duration)"
                    ));
                }
            }
            if let (Some(f), Some(to)) = (att.from_t, att.to_t) {
                if to <= f {
                    return Err(format!(
                        "[CHECK] objects[{i}].attach zero/negative duration [{f}, {to}]"
                    ));
                }
            }
        }
        if !o.effects.is_empty() {
            validate_effects(&o.effects, &format!("objects[{i}]"))?;
        }
    }
    for (i, c) in doc.cameras.iter().enumerate() {
        if c.id.trim().is_empty() || !ids.insert(c.id.clone()) {
            return Err(format!(
                "[CHECK] cameras[{i}].id '{}' is empty or duplicate",
                c.id
            ));
        }
        if !c.fov.is_finite() || c.fov < 5.0 || c.fov > 140.0 {
            return Err(format!("[CHECK] cameras[{i}].fov must be [5..=140]"));
        }
        if !c.focus_distance.is_finite() || c.focus_distance < 0.05 || c.focus_distance > 5000.0 {
            return Err(format!("[CHECK] cameras[{i}].focusDistance must be [0.05..=5000]"));
        }
        if !c.f_stop.is_finite() || c.f_stop < 0.5 || c.f_stop > 64.0 {
            return Err(format!("[CHECK] cameras[{i}].fStop must be [0.5..=64]"));
        }
        if let Some(tid) = c.target.as_deref() {
            if tid.trim().is_empty() || !ids.contains(tid) {
                return Err(format!(
                    "[CHECK] cameras[{i}].target='{}' not found in actors/objects",
                    tid
                ));
            }
        }
        entity_domains.insert(c.id.clone(), UniversalDomain::Camera);
        all_ids_vec.push(c.id.clone());
        validate_transform(&c.transform, &format!("cameras[{i}]"))?;
    }

    // Validate attachment parent references and cycle-free DAG at schema validation time
    let mut graph = AttachmentGraph::default();
    for (i, o) in doc.objects.iter().enumerate() {
        if let Some(att) = &o.attach {
            if !ids.contains(&att.parent_id) {
                return Err(format!(
                    "[CHECK] objects[{i}].attach.parentId='{}' not found in actors/objects/cameras",
                    att.parent_id
                ));
            }
            graph.add_edge(AttachmentEdge {
                child_id: o.id.clone(),
                parent_id: att.parent_id.clone(),
                anchor: att.anchor.clone(),
                offset: glam::Vec3::from_array(att.offset),
                from_t: att.from_t,
                to_t: att.to_t,
            });
        }
    }
    graph.validate_acyclic(&all_ids_vec)?;

    let mut tl_ids = HashSet::new();
    for (i, item) in doc.timeline.iter().enumerate() {
        if item.id.trim().is_empty() || !tl_ids.insert(item.id.clone()) {
            return Err(format!(
                "[CHECK] timeline[{i}].id '{}' is empty or duplicate",
                item.id
            ));
        }
        if !item.t[0].is_finite()
            || !item.t[1].is_finite()
            || item.t[0] < 0.0
            || item.t[1] <= item.t[0]
            || item.t[1] > doc.duration + 1e-4
        {
            return Err(format!(
                "[CHECK] timeline[{i}].t is invalid [{}, {}] (must satisfy 0 <= t0 < t1 <= {})",
                item.t[0], item.t[1], doc.duration
            ));
        }
        let Some(&target_dom) = entity_domains.get(&item.target_id) else {
            return Err(format!(
                "[CHECK] timeline[{i}].targetId='{}' not found",
                item.target_id
            ));
        };
        if item.domain != target_dom && item.domain != UniversalDomain::Effects {
            return Err(format!(
                "[CHECK] timeline[{i}].domain ({:?}) does not match entity '{}' ({:?})",
                item.domain, item.target_id, target_dom
            ));
        }
        if let Some(ease) = item.ease.as_deref() {
            if !is_supported_ease(ease) {
                return Err(format!(
                    "[CHECK] timeline[{i}].ease='{}' is unsupported",
                    ease
                ));
            }
        }
        if let Some(act) = &item.action {
            if let Some(tgt) = &act.target {
                if !ids.contains(&tgt.id) {
                    return Err(format!(
                        "[CHECK] timeline[{i}].action.target.id='{}' not found",
                        tgt.id
                    ));
                }
                check_vec3(
                    tgt.offset,
                    &format!("timeline[{i}].action.target.offset"),
                    500.0,
                )?;
            }
        }
        if item.path_points.len() > MAX_PATH_POINTS {
            return Err(format!(
                "[CHECK] timeline[{i}].pathPoints exceeds limit {}",
                MAX_PATH_POINTS
            ));
        }
        for (pi, &pt) in item.path_points.iter().enumerate() {
            check_vec3(pt, &format!("timeline[{i}].pathPoints[{pi}]"), 500.0)?;
        }
        if let Some(tr) = &item.transform {
            validate_transform(tr, &format!("timeline[{i}].transform"))?;
        }
        if !item.weight.is_finite() || item.weight < 0.0 || item.weight > 1.0 {
            return Err(format!("[CHECK] timeline[{i}].weight must be [0..=1]"));
        }
        if !item.effects.is_empty() {
            validate_effects(&item.effects, &format!("timeline[{i}]"))?;
        }
    }

    for (i, tr) in doc.channels.iter().enumerate() {
        let Some(&target_dom) = entity_domains.get(&tr.target_id) else {
            return Err(format!(
                "[CHECK] channels[{i}].targetId='{}' not found",
                tr.target_id
            ));
        };
        if tr.channel.trim().is_empty() {
            return Err(format!("[CHECK] channels[{i}].channel is empty"));
        }
        let meta = effective_reg.get(&tr.channel).ok_or_else(|| {
            format!(
                "[CHECK] channels[{i}].channel='{}' is not registered in ChannelRegistry",
                tr.channel
            )
        })?;
        if !domain_compatible_with_channel(target_dom, meta.domain) {
            return Err(format!(
                "[CHECK] channels[{i}].channel='{}' domain {:?} is incompatible with target '{}' ({:?})",
                tr.channel, meta.domain, tr.target_id, target_dom
            ));
        }
        if !tr.weight.is_finite() || tr.weight < 0.0 || tr.weight > 1.0 {
            return Err(format!("[CHECK] channels[{i}].weight must be [0..=1]"));
        }
        if let Some(bm) = tr.blend_mode.as_deref() {
            if !matches!(
                bm.trim().to_ascii_lowercase().as_str(),
                "override" | "additive"
            ) {
                return Err(format!(
                    "[CHECK] channels[{i}].blendMode='{}' must be 'override' or 'additive'",
                    bm
                ));
            }
        }
        if tr.keys.is_empty() {
            return Err(format!("[CHECK] channels[{i}].keys cannot be empty"));
        }
        for (ki, k) in tr.keys.iter().enumerate() {
            if !k.t.is_finite() || k.t < 0.0 || k.t > doc.duration + 1e-4 {
                return Err(format!(
                    "[CHECK] channels[{i}].keys[{ki}].t={} is invalid (must be 0..=duration)",
                    k.t
                ));
            }
            if !k.value.is_finite() || k.value < meta.min || k.value > meta.max {
                return Err(format!(
                    "[CHECK] channels[{i}].keys[{ki}].value={} is outside range [{}, {}] for '{}'",
                    k.value, meta.min, meta.max, tr.channel
                ));
            }
            if let Some(ease) = k.ease.as_deref() {
                if !is_supported_ease(ease) {
                    return Err(format!(
                        "[CHECK] channels[{i}].keys[{ki}].ease='{}' is unsupported",
                        ease
                    ));
                }
            }
            if let Some(b) = k.bezier {
                if b.iter().any(|x| !x.is_finite()) {
                    return Err(format!("[CHECK] channels[{i}].keys[{ki}].bezier NaN/Inf"));
                }
            }
            for (label, h) in [("handleLeft", k.handle_left), ("handleRight", k.handle_right)] {
                if let Some(h) = h {
                    if h.iter().any(|x| !x.is_finite()) {
                        return Err(format!("[CHECK] channels[{i}].keys[{ki}].{label} NaN/Inf"));
                    }
                }
            }
            if !k.back_overshoot.is_finite()
                || !k.elastic_amplitude.is_finite()
                || k.elastic_amplitude < 0.0
                || !k.elastic_period.is_finite()
                || k.elastic_period < 0.0
            {
                return Err(format!(
                    "[CHECK] channels[{i}].keys[{ki}] back/elastic parameters must be finite (elastic >= 0)"
                ));
            }
        }
    }

    // K-MOT13 v2 collections.
    {
        let mut action_ids = HashSet::new();
        for (i, clip) in doc.actions.iter().enumerate() {
            if !action_ids.insert(clip.id.clone()) {
                return Err(format!("[CHECK] actions[{i}].id '{}' is duplicate", clip.id));
            }
            clip.validate().map_err(|e| format!("[CHECK] actions[{i}]: {}", e.trim_start_matches("[CHECK] ")))?;
        }
        for (entity_id, stack) in &doc.nla_tracks {
            if !ids.contains(entity_id) {
                return Err(format!("[CHECK] nlaTracks['{}'] entity not found in actors/objects/cameras", entity_id));
            }
            stack.validate()?;
            for track in &stack.tracks {
                for strip in &track.strips {
                    fn check_strip(strip: &crate::core::overlay::NlaStrip, action_ids: &HashSet<String>) -> Result<(), String> {
                        if strip.kind == crate::core::overlay::NlaStripKind::Clip
                            && !action_ids.contains(&strip.action_id)
                        {
                            return Err(format!(
                                "[CHECK] nlaTracks strip '{}' references unknown action '{}'",
                                strip.id, strip.action_id
                            ));
                        }
                        for child in &strip.strips {
                            check_strip(child, action_ids)?;
                        }
                        Ok(())
                    }
                    check_strip(strip, &action_ids)?;
                }
            }
        }
        for (i, fc) in doc.fcurve_channels.iter().enumerate() {
            if !ids.contains(&fc.target_id) {
                return Err(format!("[CHECK] fcurveChannels[{i}].targetId='{}' not found", fc.target_id));
            }
            if fc.channel.trim().is_empty() {
                return Err(format!("[CHECK] fcurveChannels[{i}].channel is empty"));
            }
            if fc.keys.is_empty() {
                return Err(format!("[CHECK] fcurveChannels[{i}].keys cannot be empty"));
            }
            for (ki, k) in fc.keys.iter().enumerate() {
                if !k.t.is_finite() || !k.value.is_finite() {
                    return Err(format!("[CHECK] fcurveChannels[{i}].keys[{ki}] NaN/Inf"));
                }
                if let Some(ease) = k.ease.as_deref() {
                    if !is_supported_ease(ease) {
                        return Err(format!("[CHECK] fcurveChannels[{i}].keys[{ki}].ease='{}' is unsupported", ease));
                    }
                }
            }
        }
        for (i, d) in doc.drivers.iter().enumerate() {
            if d.target.trim().is_empty() {
                return Err(format!("[CHECK] drivers[{i}].target is empty"));
            }
            let mut names = HashSet::new();
            for v in &d.variables {
                if v.name.trim().is_empty() || !names.insert(v.name.clone()) {
                    return Err(format!("[CHECK] drivers[{i}] variable name empty or duplicate ('{}')", v.name));
                }
            }
        }
        for (i, m) in doc.markers.iter().enumerate() {
            if !m.time_s.is_finite() || m.time_s < 0.0 {
                return Err(format!("[CHECK] markers[{i}].time_s must be finite and >= 0"));
            }
            if m.kind == crate::core::dope_ops::MarkerKind::CameraCut {
                match &m.camera_id {
                    Some(cam) if ids.contains(cam) => {}
                    _ => {
                        return Err(format!(
                            "[CHECK] markers[{i}] cameraCut must reference a camera in the document"
                        ))
                    }
                }
            }
        }
    }

    if let Some(ext) = &doc.extensions {
        if let Some(mocap) = &ext.mocap {
            if let Some(h) = mocap.foot_lock_hysteresis {
                if !h.is_finite() || !(0.0..=1.0).contains(&h) {
                    return Err(format!(
                        "[CHECK] extensions.mocap.footLockHysteresis={} must be [0..=1]",
                        h
                    ));
                }
            }
            if let Some(w) = mocap.additive_layer_weight {
                if !w.is_finite() || !(0.0..=1.0).contains(&w) {
                    return Err(format!(
                        "[CHECK] extensions.mocap.additiveLayerWeight={} must be [0..=1]",
                        w
                    ));
                }
            }
        }
        if let Some(facial) = &ext.facial {
            if let Some(gaze_id) = facial.gaze_target_id.as_deref() {
                if gaze_id.trim().is_empty() || !ids.contains(gaze_id) {
                    return Err(format!(
                        "[CHECK] extensions.facial.gazeTargetId='{}' not found in document entities",
                        gaze_id
                    ));
                }
            }
        }
        if let Some(sec) = &ext.secondary {
            if let Some(sc) = sec.vrm_spring_scale {
                if !sc.is_finite() || !(0.0..=5.0).contains(&sc) {
                    return Err(format!(
                        "[CHECK] extensions.secondary.vrmSpringScale={} must be [0..=5]",
                        sc
                    ));
                }
            }
            if let Some(wind) = sec.cloth_wind {
                check_vec3(wind, "extensions.secondary.clothWind", 100.0)?;
            }
            if let Some(damp) = sec.angular_spring_damping {
                if !damp.is_finite() || !(0.0..=1.0).contains(&damp) {
                    return Err(format!(
                        "[CHECK] extensions.secondary.angularSpringDamping={} must be [0..=1]",
                        damp
                    ));
                }
            }
        }
        if let Some(cam_ext) = &ext.camera_tracking {
            if let Some(fid) = cam_ext.follow_target_id.as_deref() {
                if fid.trim().is_empty() || !ids.contains(fid) {
                    return Err(format!(
                        "[CHECK] extensions.cameraTracking.followTargetId='{}' not found in document entities",
                        fid
                    ));
                }
            }
            if let Some(lead) = cam_ext.lead_sec {
                if !lead.is_finite() || !(-5.0..=5.0).contains(&lead) {
                    return Err(format!(
                        "[CHECK] extensions.cameraTracking.leadSec={} must be [-5..=5]",
                        lead
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_v0_and_validates_cross_domain_v1_doc() {
        let legacy = serde_json::json!({
            "version": 0,
            "actors": [{ "id": "hero", "preset": "aria", "pos": [0.1, 0.0, 0.2] }],
            "stage": { "props": [{ "id": "cup", "kind": "crate", "pos": [0.2, 0.9, 0.5] }] },
            "camera": [{ "mode": "orbit", "target": "hero", "fov": 38.0 }],
            "timeline": [{ "t": [0.0, 1.5], "actor": "hero", "base": "walk" }]
        });
        let migrated = migrate_universal_motion_json(legacy).expect("v0 migration");
        assert_eq!(migrated.schema, UNIVERSAL_MOTION_SCHEMA);
        assert_eq!(migrated.schema_version, 1);
        assert_eq!(migrated.objects.len(), 1);
        assert_eq!(migrated.cameras.len(), 1);
        assert_eq!(migrated.timeline.len(), 1);
        assert_eq!(migrated.timeline[0].target_id, "hero");

        let v1 = serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA,
            "schemaVersion": 1,
            "duration": 4.0,
            "fps": 30,
            "actors": [{ "id": "hero", "domain": "rig", "preset": "aria" }],
            "objects": [
                { "id": "cup", "domain": "object", "kind": "prop", "anchors": { "handle": [0.0, 0.05, 0.0] } },
                { "id": "title_card", "domain": "text", "kind": "headline" }
            ],
            "cameras": [{ "id": "main_cam", "mode": "track", "target": "hero" }],
            "customChannels": [
                { "id": "halo_spin", "bone": "Head", "axis": "roll", "min": -45.0, "max": 45.0, "default": 0.0 }
            ],
            "timeline": [
                { "id": "b1", "t": [0.0, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "walk" } },
                { "id": "b2", "t": [0.5, 3.0], "targetId": "title_card", "domain": "text", "action": { "name": "enter" } }
            ],
            "channels": [
                { "targetId": "title_card", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 0.5, "value": 1.0 }] },
                { "targetId": "hero", "channel": "halo_spin", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 1.0, "value": 25.0 }] }
            ],
            "extensions": {
                "rigProfile": { "actorRigRef": "aria_v2", "personality": "calm" },
                "facial": { "expression": "focused", "blinkAuto": true, "gazeTargetId": "cup" },
                "secondary": { "vrmSpringScale": 1.1, "clothWind": [1.2, 0.0, 0.4] },
                "cameraTracking": { "followTargetId": "hero", "framing": "medium_two_shot", "leadSec": 0.2 }
            }
        });
        let doc = migrate_universal_motion_json(v1).expect("valid v1");
        assert_eq!(doc.timeline.len(), 2);
        assert!(doc.extensions.is_some());

        // Reject future version, NaN offset, zero duration, broken target refs, cycles, unknown channel
        assert!(
            migrate_universal_motion_json(serde_json::json!({ "schemaVersion": 99 }))
                .unwrap_err()
                .contains("[CHECK]")
        );
        assert!(migrate_universal_motion_json(serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA, "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "objects": [{ "id": "cup" }],
            "timeline": [{ "id": "t0", "t": [1.0, 1.0], "targetId": "hero", "domain": "rig" }]
        }))
        .unwrap_err()
        .contains("timeline[0].t"));
        assert!(migrate_universal_motion_json(serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA, "schemaVersion": 1, "duration": 2.0,
            "objects": [
                { "id": "a", "attach": { "parentId": "b" } },
                { "id": "b", "attach": { "parentId": "a" } }
            ]
        }))
        .unwrap_err()
        .contains("cycle"));
        assert!(migrate_universal_motion_json(serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA, "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero" }],
            "channels": [{ "targetId": "hero", "channel": "nonexistent_ch", "keys": [{ "t": 0.0, "value": 1.0 }] }]
        }))
        .unwrap_err()
        .contains("channels[0].channel"));
    }

    #[test]
    fn kmot13_v2_collections_validate_and_compile_to_ir() {
        let v2 = serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA,
            "schemaVersion": 1,
            "duration": 4.0,
            "fps": 30,
            "actors": [{ "id": "hero", "domain": "rig" }],
            "cameras": [{ "id": "cam", "mode": "track", "target": "hero", "fov": 40.0, "focusDistance": 3.5, "fStop": 4.0 }],
            "actions": [{
                "id": "walk", "name": "Walk", "frameRange": [0, 60], "fps": 30,
                "slots": { "default": { "channels": { "legL": [
                    { "t": 0.0, "value": 0.0, "interpolation": "linear" },
                    { "t": 2.0, "value": 10.0, "interpolation": "linear", "handleType": "autoClamped" }
                ] } } }
            }],
            "nlaTracks": { "hero": { "tracks": [{ "name": "base", "strips": [{
                "id": "s1", "actionId": "walk", "startS": 0.0, "endS": 4.0,
                "actionStartS": 0.0, "actionEndS": 2.0, "repeat": 2.0, "blendMode": "combine"
            }] }] } },
            "fcurveChannels": [{ "targetId": "hero", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }], "spec": { "modifiers": [] } }],
            "drivers": [{ "target": "mat:hero/roughness", "kind": { "kind": "scripted", "expression": "x * 2" },
                "variables": [{ "name": "x", "source": { "source": "time" } }] }],
            "markers": [
                { "timeS": 0.5, "name": "hello", "kind": "wordSync" },
                { "timeS": 2.0, "name": "cut:cam", "kind": "cameraCut", "cameraId": "cam" }
            ]
        });
        let doc = migrate_universal_motion_json(v2).expect("valid v2 doc");
        assert_eq!(doc.actions.len(), 1);
        assert_eq!(doc.cameras[0].focus_distance, 3.5);
        assert_eq!(doc.cameras[0].f_stop, 4.0);
        let ir = crate::core::motion_ir::parse_universal_doc_to_ir(&doc).expect("v2 compiles to IR");
        assert!(ir.actions.contains_key("walk"));
        assert!(ir.anim_data.contains_key("hero"));
        assert_eq!(ir.anim_data["hero"].nla.tracks.len(), 1);
        assert_eq!(ir.fcurves.len(), 1);
        assert_eq!(ir.drivers.len(), 1);
        assert_eq!(ir.markers.len(), 2);

        // Unknown action referenced by an NLA strip is a [CHECK] error.
        let bad = serde_json::json!({
            "schema": UNIVERSAL_MOTION_SCHEMA, "schemaVersion": 1, "duration": 2.0,
            "actors": [{ "id": "hero", "domain": "rig" }],
            "nlaTracks": { "hero": { "tracks": [{ "name": "t", "strips": [{
                "id": "s", "actionId": "ghost", "startS": 0.0, "endS": 1.0, "actionEndS": 1.0
            }] }] } }
        });
        assert!(migrate_universal_motion_json(bad).unwrap_err().contains("unknown action"));
    }
}
