//! Fase 1A — Decoupled Universal Motion JSON Contract (`aetheria.universal-motion/v1`),
//! schema versioning, v0->v1 migration, and strict `[PERIKSA]` validation.

use crate::effects::{validate_effects, EffectSpec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const UNIVERSAL_MOTION_SCHEMA: &str = "aetheria.universal-motion/v1";
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const MAX_DOC_ENTITIES: usize = 256;
pub const MAX_TIMELINE_ITEMS: usize = 512;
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
    pub timeline: Vec<UniversalTimelineItem>,
    #[serde(default)]
    pub channels: Vec<UniversalChannelTrack>,
}

fn default_fps() -> u32 {
    30
}

/// Migrates legacy/v0 JSON (e.g. `version: 0` or `RigFilmSpec`-shaped `stage.props`/`camera`)
/// cleanly into `aetheria.universal-motion/v1` and validates the resulting document.
pub fn migrate_universal_motion_json(mut raw: Value) -> Result<UniversalMotionDoc, String> {
    let obj = raw
        .as_object_mut()
        .ok_or_else(|| "[PERIKSA] Universal Motion JSON harus berupa object".to_string())?;

    let ver = obj
        .get("schemaVersion")
        .or_else(|| obj.get("schema_version"))
        .or_else(|| obj.get("version"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    if ver > CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "[PERIKSA] schemaVersion={} lebih baru dari versi didukung ({})",
            ver, CURRENT_SCHEMA_VERSION
        ));
    }

    if ver == 0 || !obj.contains_key("schema") {
        obj.insert("schema".into(), Value::String(UNIVERSAL_MOTION_SCHEMA.into()));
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
        // Migrate legacy `stage.props` -> `objects`
        if !obj.contains_key("objects") {
            if let Some(props) = obj.get("stage").and_then(|s| s.get("props")).and_then(Value::as_array).cloned() {
                let migrated: Vec<Value> = props
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let id = p.get("id").and_then(Value::as_str).unwrap_or("prop").to_string();
                        let kind = p.get("kind").and_then(Value::as_str).unwrap_or("box").to_string();
                        let pos = p.get("pos").cloned().unwrap_or(serde_json::json!([0.0, 0.0, 0.0]));
                        serde_json::json!({
                            "id": if id.is_empty() { format!("prop_{i}") } else { id },
                            "domain": "object",
                            "kind": kind,
                            "transform": { "pos": pos }
                        })
                    })
                    .collect();
                obj.insert("objects".into(), Value::Array(migrated));
            }
        }
        // Migrate legacy `camera` -> `cameras`
        if !obj.contains_key("cameras") {
            if let Some(cams) = obj.get("camera").and_then(Value::as_array).cloned() {
                let migrated: Vec<Value> = cams
                    .into_iter()
                    .enumerate()
                    .map(|(i, c)| {
                        serde_json::json!({
                            "id": format!("cam_{i}"),
                            "mode": c.get("mode").and_then(Value::as_str).unwrap_or("track"),
                            "target": c.get("target").cloned().unwrap_or(Value::Null),
                            "fov": c.get("fov").and_then(Value::as_f64).unwrap_or(36.0)
                        })
                    })
                    .collect();
                obj.insert("cameras".into(), Value::Array(migrated));
            }
        }
    }

    let doc: UniversalMotionDoc = serde_json::from_value(raw)
        .map_err(|e| format!("[PERIKSA] Gagal parse UniversalMotionDoc: {}", e))?;
    validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

fn check_vec3(v: [f32; 3], ctx: &str, max_abs: f32) -> Result<(), String> {
    if v.iter().any(|x| !x.is_finite() || x.abs() > max_abs) {
        return Err(format!("[PERIKSA] {} harus finite dan |v| <= {}", ctx, max_abs));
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
        if q.iter().any(|x| !x.is_finite()) || q.iter().map(|x| x * x).sum::<f32>() < 1e-6 {
            return Err(format!("[PERIKSA] {ctx}.rotQuat tidak valid (nol atau NaN)"));
        }
    }
    if let Some(s) = t.scale {
        if s.iter().any(|x| !x.is_finite() || *x <= 0.0 || *x > 100.0) {
            return Err(format!("[PERIKSA] {ctx}.scale harus (0..=100]"));
        }
    }
    Ok(())
}

pub fn validate_universal_motion_doc(doc: &UniversalMotionDoc) -> Result<(), String> {
    if doc.schema.trim() != UNIVERSAL_MOTION_SCHEMA {
        return Err(format!(
            "[PERIKSA] schema harus '{}' (dapat '{}')",
            UNIVERSAL_MOTION_SCHEMA, doc.schema
        ));
    }
    if doc.schema_version != CURRENT_SCHEMA_VERSION {
        return Err(format!(
            "[PERIKSA] schemaVersion harus {} (dapat {})",
            CURRENT_SCHEMA_VERSION, doc.schema_version
        ));
    }
    if !doc.duration.is_finite() || doc.duration <= 0.0 || doc.duration > 3600.0 {
        return Err(format!("[PERIKSA] duration harus (0..=3600] detik (dapat {})", doc.duration));
    }
    if doc.fps < 1 || doc.fps > 120 {
        return Err(format!("[PERIKSA] fps harus 1..=120 (dapat {})", doc.fps));
    }
    if doc.actors.len() + doc.objects.len() + doc.cameras.len() > MAX_DOC_ENTITIES {
        return Err(format!("[PERIKSA] Total entitas melebihi batas {}", MAX_DOC_ENTITIES));
    }
    if doc.timeline.len() > MAX_TIMELINE_ITEMS {
        return Err(format!("[PERIKSA] timeline melebihi batas {}", MAX_TIMELINE_ITEMS));
    }

    let mut ids = HashSet::new();
    for (i, a) in doc.actors.iter().enumerate() {
        if a.id.trim().is_empty() || !ids.insert(a.id.clone()) {
            return Err(format!("[PERIKSA] actors[{i}].id '{}' kosong atau duplikat", a.id));
        }
        validate_transform(&a.transform, &format!("actors[{i}]"))?;
    }
    for (i, o) in doc.objects.iter().enumerate() {
        if o.id.trim().is_empty() || !ids.insert(o.id.clone()) {
            return Err(format!("[PERIKSA] objects[{i}].id '{}' kosong atau duplikat", o.id));
        }
        validate_transform(&o.transform, &format!("objects[{i}]"))?;
        for (aname, &apos) in &o.anchors {
            check_vec3(apos, &format!("objects[{i}].anchors.{aname}"), 100.0)?;
        }
        if let Some(att) = &o.attach {
            check_vec3(att.offset, &format!("objects[{i}].attach.offset"), 50.0)?;
            if let (Some(f), Some(to)) = (att.from_t, att.to_t) {
                if !f.is_finite() || !to.is_finite() || to < f {
                    return Err(format!("[PERIKSA] objects[{i}].attach rentang waktu tidak valid"));
                }
            }
        }
        if !o.effects.is_empty() {
            validate_effects(&o.effects, &format!("objects[{i}]"))?;
        }
    }
    for (i, c) in doc.cameras.iter().enumerate() {
        if c.id.trim().is_empty() || !ids.insert(c.id.clone()) {
            return Err(format!("[PERIKSA] cameras[{i}].id '{}' kosong atau duplikat", c.id));
        }
        if !c.fov.is_finite() || c.fov < 5.0 || c.fov > 140.0 {
            return Err(format!("[PERIKSA] cameras[{i}].fov harus [5..=140]"));
        }
        validate_transform(&c.transform, &format!("cameras[{i}]"))?;
    }

    // Validate attachment parent references
    for (i, o) in doc.objects.iter().enumerate() {
        if let Some(att) = &o.attach {
            if !ids.contains(&att.parent_id) {
                return Err(format!(
                    "[PERIKSA] objects[{i}].attach.parentId='{}' tidak ditemukan di actors/objects/cameras",
                    att.parent_id
                ));
            }
        }
    }

    for (i, item) in doc.timeline.iter().enumerate() {
        if !item.t[0].is_finite() || !item.t[1].is_finite() || item.t[0] < 0.0 || item.t[1] < item.t[0] {
            return Err(format!("[PERIKSA] timeline[{i}].t tidak valid [{}, {}]", item.t[0], item.t[1]));
        }
        if !ids.contains(&item.target_id) {
            return Err(format!("[PERIKSA] timeline[{i}].targetId='{}' tidak ditemukan", item.target_id));
        }
        if item.path_points.len() > MAX_PATH_POINTS {
            return Err(format!("[PERIKSA] timeline[{i}].pathPoints melebihi batas {}", MAX_PATH_POINTS));
        }
        for (pi, &pt) in item.path_points.iter().enumerate() {
            check_vec3(pt, &format!("timeline[{i}].pathPoints[{pi}]"), 500.0)?;
        }
        if let Some(tr) = &item.transform {
            validate_transform(tr, &format!("timeline[{i}].transform"))?;
        }
        if !item.weight.is_finite() || item.weight < 0.0 || item.weight > 1.0 {
            return Err(format!("[PERIKSA] timeline[{i}].weight harus [0..=1]"));
        }
        if !item.effects.is_empty() {
            validate_effects(&item.effects, &format!("timeline[{i}]"))?;
        }
    }

    for (i, tr) in doc.channels.iter().enumerate() {
        if !ids.contains(&tr.target_id) {
            return Err(format!("[PERIKSA] channels[{i}].targetId='{}' tidak ditemukan", tr.target_id));
        }
        if tr.channel.trim().is_empty() {
            return Err(format!("[PERIKSA] channels[{i}].channel kosong"));
        }
        if !tr.weight.is_finite() || tr.weight < 0.0 || tr.weight > 1.0 {
            return Err(format!("[PERIKSA] channels[{i}].weight harus [0..=1]"));
        }
        for (ki, k) in tr.keys.iter().enumerate() {
            if !k.t.is_finite() || k.t < 0.0 || !k.value.is_finite() {
                return Err(format!("[PERIKSA] channels[{i}].keys[{ki}] mengandung waktu/nilai tidak valid"));
            }
            if let Some(b) = k.bezier {
                if b.iter().any(|x| !x.is_finite()) {
                    return Err(format!("[PERIKSA] channels[{i}].keys[{ki}].bezier NaN/Inf"));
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
            "actors": [{ "id": "hero", "preset": "aria" }],
            "stage": { "props": [{ "id": "cup", "kind": "crate", "pos": [0.2, 0.9, 0.5] }] },
            "camera": [{ "mode": "orbit", "target": "hero", "fov": 38.0 }],
            "timeline": []
        });
        let migrated = migrate_universal_motion_json(legacy).expect("v0 migration");
        assert_eq!(migrated.schema, UNIVERSAL_MOTION_SCHEMA);
        assert_eq!(migrated.schema_version, 1);
        assert_eq!(migrated.objects.len(), 1);
        assert_eq!(migrated.cameras.len(), 1);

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
            "timeline": [
                { "id": "b1", "t": [0.0, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "walk" } },
                { "id": "b2", "t": [0.5, 3.0], "targetId": "title_card", "domain": "text", "action": { "name": "enter" } }
            ],
            "channels": [
                { "targetId": "title_card", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 0.5, "value": 1.0 }] }
            ]
        });
        let doc = migrate_universal_motion_json(v1).expect("valid v1");
        assert_eq!(doc.timeline.len(), 2);

        // Reject future version & unknown targetId
        let bad_ver = serde_json::json!({ "schemaVersion": 99 });
        assert!(migrate_universal_motion_json(bad_ver).unwrap_err().contains("[PERIKSA]"));
    }
}
