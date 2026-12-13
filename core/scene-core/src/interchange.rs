//! Cross-pipeline interchange I/O (`scene_core::interchange`, K-WF16).
//!
//! - OTIO (OpenTimelineIO) subset: timeline/track/clip JSON with
//!   source ranges in seconds, exported from a VSE `StripStack`
//!   and imported back (frame-exact within float rounding).
//! - Scene-level glTF 2.0 JSON skeleton: entity hierarchy nodes
//!   (mesh-level glTF lives in the geometry owner; see
//!   `core/geometry` glb export + `bridges::glb_reader`).
//! - Full scene round-trip bundle (collections + entity parents +
//!   strip stack) as one JSON document.
//!
//! USD/Hydra and FBX are documented deferred (no USD/FBX runtime
//! dependency exists in this workspace; geometry interchange for
//! Alembic/PLY/SPZ/OBJ/STL already lives in `core/geometry`).
//! Grease Pencil datablocks ride the generic JSON payload path of
//! `linked_datablocks` (K-WF3).

use crate::collection::CollectionTree;
use crate::sequencer::strips::{Strip, StripKind, StripStack};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Exports a `StripStack` to an OTIO timeline document (K-WF16
/// subset): one track per channel (ascending), clips from strips
/// with source ranges in seconds at `fps`.
pub fn export_strip_stack_to_otio(stack: &StripStack, fps: f32, name: &str) -> Result<Value, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] OTIO fps must be finite and > 0 (got {fps})"));
    }
    fn collect<'a>(strip: &'a Strip, out: &mut Vec<&'a Strip>) {
        if strip.kind != StripKind::Meta {
            out.push(strip);
        }
        for c in &strip.children {
            collect(c, out);
        }
    }
    let mut leaves: Vec<&Strip> = Vec::new();
    for s in &stack.strips {
        collect(s, &mut leaves);
    }
    let mut channels: Vec<i32> = leaves.iter().map(|s| s.channel).collect();
    channels.sort();
    channels.dedup();
    let mut tracks = Vec::new();
    for ch in channels {
        let mut clips: Vec<&Strip> = leaves.iter().filter(|s| s.channel == ch).copied().collect();
        clips.sort_by_key(|s| s.start_frame);
        let items: Vec<Value> = clips
            .iter()
            .map(|s| {
                json!({
                    "OTIO_SCHEMA": "Clip.2",
                    "name": s.name,
                    "metadata": {"aetheria": {"stripId": s.id, "kind": format!("{:?}", s.kind), "channel": s.channel}},
                    "source_range": {
                        "start_time": (s.start_frame as f32 / fps) as f64,
                        "duration": ((s.end_frame - s.start_frame + 1) as f32 / fps) as f64,
                    },
                    "available_range": {
                        "start_time": (s.start_frame as f32 / fps) as f64,
                        "duration": ((s.end_frame - s.start_frame + 1) as f32 / fps) as f64,
                    },
                })
            })
            .collect();
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": format!("CH{ch}"),
            "kind": "Video",
            "children": {"OTIO_SCHEMA": "Stack.1", "children": items},
        }));
    }
    Ok(json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": name,
        "metadata": {"aetheria": {"fps": fps}},
        "tracks": {"OTIO_SCHEMA": "Stack.1", "children": tracks},
    }))
}

/// Imports an OTIO timeline document (K-WF16 subset) back into a
/// `StripStack`: tracks become channels in document order,
/// clips become strips with frame ranges from seconds × fps
/// (fps from `metadata.aetheria.fps` when present, else argument).
/// Nested `Stack`/`Track` wrappers are unwrapped tolerantly.
pub fn import_otio_to_strip_stack(value: &Value, fps: f32, channel_base: i32) -> Result<StripStack, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] OTIO fps must be finite and > 0 (got {fps})"));
    }
    fn children_of(v: &Value) -> Vec<Value> {
        if let Some(arr) = v.get("children").and_then(|c| c.as_array()) {
            return arr.clone();
        }
        if let Some(inner) = v.get("children") {
            if let Some(arr) = inner.get("children").and_then(|c| c.as_array()) {
                return arr.clone();
            }
        }
        Vec::new()
    }
    fn range_seconds(clip: &Value, key: &str) -> Option<(f64, f64)> {
        let r = clip.get(key)?;
        Some((
            r.get("start_time").and_then(|v| v.as_f64())?,
            r.get("duration").and_then(|v| v.as_f64())?,
        ))
    }
    let tracks = value
        .get("tracks")
        .map(children_of)
        .unwrap_or_else(|| children_of(value));
    if tracks.is_empty() {
        return Err("[CHECK] OTIO document has no tracks".into());
    }
    let mut stack = StripStack::new();
    for (ti, track) in tracks.iter().enumerate() {
        let channel = channel_base + ti as i32;
        for clip in children_of(track) {
            let schema = clip.get("OTIO_SCHEMA").and_then(|v| v.as_str()).unwrap_or("");
            if schema != "Clip.2" && schema != "Clip.1" && clip.get("source_range").is_none() {
                continue;
            }
            let (start_s, dur_s) = range_seconds(&clip, "source_range")
                .or_else(|| range_seconds(&clip, "available_range"))
                .ok_or("[CHECK] OTIO clip missing source_range")?;
            let start_frame = (start_s * fps as f64).round() as i32;
            let end_frame = start_frame + ((dur_s * fps as f64).round() as i32).max(1) - 1;
            let meta = clip.get("metadata").and_then(|m| m.get("aetheria"));
            let id = meta
                .and_then(|m| m.get("stripId"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("otio_{ti}_{start_frame}"));
            let name = clip
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let strip = Strip::new(id, name, StripKind::Image, channel, start_frame, end_frame);
            stack.add_strip(strip)?;
        }
    }
    if stack.strips.is_empty() {
        return Err("[CHECK] OTIO document contains no clips".into());
    }
    Ok(stack)
}

/// Scene-level glTF 2.0 index skeleton (K-WF16): one node per
/// entity with parent children lists and bounds-center translation.
pub fn export_scene_gltf_json(
    entities: &[(String, Option<String>, [f32; 3])],
) -> Value {
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (i, (id, _, _)) in entities.iter().enumerate() {
        index.insert(id.clone(), i);
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); entities.len()];
    let mut roots: Vec<usize> = Vec::new();
    for (i, (_, parent, _)) in entities.iter().enumerate() {
        match parent {
            Some(p) if index.contains_key(p) => children[index[p]].push(i),
            _ => roots.push(i),
        }
    }
    let nodes: Vec<Value> = entities
        .iter()
        .enumerate()
        .map(|(i, (id, _, center))| {
            let mut node = json!({
                "name": id,
                "translation": [center[0], center[1], center[2]],
            });
            if !children[i].is_empty() {
                node["children"] = json!(children[i]);
            }
            node
        })
        .collect();
    json!({
        "asset": {"version": "2.0", "generator": "aetheria-scene-core K-WF16"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
    })
}

/// Validates/parses a scene-level glTF skeleton (K-WF16): asset
/// version must be 2.0; returns `(name, children-indices)` nodes.
pub fn parse_scene_gltf_json(value: &Value) -> Result<Vec<(String, Vec<usize>)>, String> {
    let version = value
        .get("asset")
        .and_then(|a| a.get("version"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if version != "2.0" {
        return Err(format!("[CHECK] glTF asset version must be \"2.0\" (got '{version}')"));
    }
    let nodes = value
        .get("nodes")
        .and_then(|v| v.as_array())
        .ok_or("[CHECK] glTF missing nodes array")?;
    let mut out = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let name = n
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("node_{i}"));
        let kids: Vec<usize> = n
            .get("children")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|c| c.as_u64().map(|x| x as usize)).collect())
            .unwrap_or_default();
        out.push((name, kids));
    }
    Ok(out)
}

/// Full-scene interchange bundle (K-WF16 round-trip): collections,
/// entity parents, and the VSE strip stack as one JSON document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneInterchange {
    pub collections: CollectionTree,
    pub entity_parents: BTreeMap<String, Option<String>>,
    pub strip_stack: StripStack,
}

impl SceneInterchange {
    pub fn to_json(&self) -> Result<Value, String> {
        serde_json::to_value(self).map_err(|e| format!("[CHECK] scene interchange serialize failed: {e}"))
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        serde_json::from_value(value.clone())
            .map_err(|e| format!("[CHECK] scene interchange parse failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_stack() -> StripStack {
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("hero", "Hero Shot", StripKind::Image, 2, 0, 24))
            .unwrap();
        stack
            .add_strip(Strip::new("vo", "Voiceover", StripKind::Sound, 1, 12, 36))
            .unwrap();
        stack
    }

    #[test]
    fn otio_roundtrip_frames() {
        let stack = sample_stack();
        let otio = export_strip_stack_to_otio(&stack, 25.0, "Shot010").unwrap();
        assert_eq!(otio["OTIO_SCHEMA"], "Timeline.1");
        let tracks = otio["tracks"]["children"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        let back = import_otio_to_strip_stack(&otio, 25.0, 1).unwrap();
        assert_eq!(back.strips.len(), 2);
        let hero = back.strips.iter().find(|s| s.id == "hero").unwrap();
        assert_eq!((hero.start_frame, hero.end_frame), (0, 24));
        assert_eq!(hero.channel, 2, "second track (channels ascending in export)");
        let vo = back.strips.iter().find(|s| s.id == "vo").unwrap();
        assert_eq!((vo.start_frame, vo.end_frame), (12, 36));
        // Validation.
        assert!(export_strip_stack_to_otio(&stack, 0.0, "x").is_err());
        assert!(import_otio_to_strip_stack(&json!({"nope": true}), 25.0, 1).is_err());
    }

    #[test]
    fn gltf_skeleton_and_scene_roundtrip() {
        let entities = vec![
            ("root".to_string(), None, [0.0, 0.0, 0.0]),
            ("hero".to_string(), Some("root".into()), [1.0, 2.0, 3.0]),
            ("prop".to_string(), Some("root".into()), [4.0, 0.0, 0.0]),
        ];
        let gltf = export_scene_gltf_json(&entities);
        assert_eq!(gltf["asset"]["version"], "2.0");
        assert_eq!(gltf["scenes"][0]["nodes"], json!([0]));
        assert_eq!(gltf["nodes"][0]["children"], json!([1, 2]));
        assert_eq!(gltf["nodes"][1]["translation"], json!([1.0, 2.0, 3.0]));
        let parsed = parse_scene_gltf_json(&gltf).unwrap();
        assert_eq!(parsed[0], ("root".to_string(), vec![1, 2]));
        assert!(parse_scene_gltf_json(&json!({"asset": {"version": "1.0"}, "nodes": []}))
            .unwrap_err()
            .contains("2.0"));

        // Scene round-trip bundle.
        let mut tree = CollectionTree::new_root("Scene");
        let chars = tree.add_collection("root", "Characters").unwrap();
        tree.link_object(&chars, "hero").unwrap();
        let bundle = SceneInterchange {
            collections: tree.clone(),
            entity_parents: BTreeMap::from([
                ("hero".to_string(), Some("root".to_string())),
                ("prop".to_string(), None),
            ]),
            strip_stack: sample_stack(),
        };
        let json = bundle.to_json().unwrap();
        let back = SceneInterchange::from_json(&json).unwrap();
        assert_eq!(back, bundle);
        assert!(SceneInterchange::from_json(&json!({"bogus": 1})).is_err());
    }
}
