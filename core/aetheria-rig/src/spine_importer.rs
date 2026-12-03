//! Clean-room P3 importer converting user-supplied Spine JSON exports into canonical Aetheria
//! `MotionClipDef` clips (gated behind `--features spine-importer`).
//!
//! Zero Esoteric Software runtime code or dependencies are included. Input JSON is parsed cleanly
//! via `serde_json` and validated with `[PERIKSA]` before building `MotionClipDef`.

use crate::control_rig::{ControlRigKeyframe, ControlRigPose};
use crate::motion_clip_def::{
    AnimationEventKey, DeformKey, DeformTimeline, DrawOrderKey, DrawOrderOffset, MotionClipDef,
    SlotAttachmentKey, SlotAttachmentTimeline,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpineImportBundle {
    pub skeleton_spine_version: Option<String>,
    pub clips: Vec<MotionClipDef>,
    pub unmapped_bones: Vec<String>,
}

fn check_time(anim: &str, kind: &str, v: &Value) -> Result<f32, String> {
    let t = v.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    if !t.is_finite() || t < 0.0 {
        return Err(format!(
            "[PERIKSA] Spine animation '{anim}' has invalid {kind} key time {t}"
        ));
    }
    Ok(t)
}

fn read_rotate_deg(k: &Value) -> f32 {
    k.get("value")
        .or_else(|| k.get("angle"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32
}

fn sample_scalar_track(keys: &[(f32, f32)], t: f32) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys.len() - 1;
    if t >= keys[last].0 {
        return keys[last].1;
    }
    for w in keys.windows(2) {
        if t >= w[0].0 && t <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1e-6);
            let a = ((t - w[0].0) / span).clamp(0.0, 1.0);
            return w[0].1 + (w[1].1 - w[0].1) * a;
        }
    }
    keys[last].1
}

#[derive(Clone, Copy)]
enum MappedChannel {
    HeadRoll,
    TorsoLean,
    ArmLRaise,
    ArmLBend,
    ArmRRaise,
    ArmRBend,
    LegLForward,
    LegRForward,
    TurnYaw,
    Crouch,
}

fn map_spine_bone_name(raw: &str) -> Option<MappedChannel> {
    let norm: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match norm.as_str() {
        "head" | "neck" => Some(MappedChannel::HeadRoll),
        "spine" | "spineupper" | "chest" | "torso" | "body" => Some(MappedChannel::TorsoLean),
        "upperarml" | "leftupperarm" | "arml" | "leftarm" => Some(MappedChannel::ArmLRaise),
        "forearml" | "leftforearm" | "leftlowerarm" => Some(MappedChannel::ArmLBend),
        "upperarmr" | "rightupperarm" | "armr" | "rightarm" => Some(MappedChannel::ArmRRaise),
        "forearmr" | "rightforearm" | "rightlowerarm" => Some(MappedChannel::ArmRBend),
        "thighl" | "leftthigh" | "legl" | "leftleg" | "leftupperleg" => {
            Some(MappedChannel::LegLForward)
        }
        "thighr" | "rightthigh" | "legr" | "rightleg" | "rightupperleg" => {
            Some(MappedChannel::LegRForward)
        }
        "root" => Some(MappedChannel::TurnYaw),
        "pelvis" | "hip" | "hips" => Some(MappedChannel::Crouch),
        _ => None,
    }
}

fn parse_spine_curve_name(k: &Value) -> &'static str {
    match k.get("curve") {
        Some(Value::String(s)) if s.eq_ignore_ascii_case("stepped") => "step",
        Some(Value::Array(arr)) if arr.len() >= 4 => {
            let cx1 = arr[0].as_f64().unwrap_or(0.5);
            let cx2 = arr[2].as_f64().unwrap_or(0.5);
            if cx1 > 0.35 && cx2 < 0.65 {
                "in_out_cubic"
            } else if cx1 > 0.35 {
                "in_cubic"
            } else {
                "out_cubic"
            }
        }
        _ => "linear",
    }
}

/// Imports user-supplied Spine export bytes (validating binary `.skel` vs Spine 3.x/4.x JSON).
pub fn import_spine_bytes(bytes: &[u8], default_loop: bool) -> Result<SpineImportBundle, String> {
    if bytes.is_empty() {
        return Err("[PERIKSA] Empty Spine export buffer".to_string());
    }
    let trimmed = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .next();
    let has_nul = bytes.iter().take(256).any(|&b| b == 0);
    if has_nul || trimmed != Some(b'{') {
        if let Ok(as_utf8) = std::str::from_utf8(bytes) {
            if !as_utf8.trim_start().starts_with('{') && has_nul {
                return Err(
                    "[PERIKSA] Binary Spine `.skel` export detected; re-export as JSON from Spine Editor (clean-room P3 supports Spine 3.8/4.x JSON without binary runtime)"
                        .to_string(),
                );
            }
        } else {
            return Err(
                "[PERIKSA] Binary Spine `.skel` export detected; re-export as JSON from Spine Editor (clean-room P3 supports Spine 3.8/4.x JSON without binary runtime)"
                    .to_string(),
            );
        }
    }
    let raw_json = std::str::from_utf8(bytes)
        .map_err(|e| format!("[PERIKSA] Invalid UTF-8 in Spine export: {e}"))?;
    import_spine_json(raw_json, default_loop)
}

/// Imports a user-supplied Spine JSON file from disk with explicit `.skel` extension/binary `[PERIKSA]` guard.
pub fn import_spine_file(
    path: &std::path::Path,
    default_loop: bool,
) -> Result<SpineImportBundle, String> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("skel"))
    {
        return Err(
            "[PERIKSA] Binary Spine `.skel` file is not supported in clean-room build; export `.json` from Spine Editor"
                .to_string(),
        );
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("[PERIKSA] Failed reading Spine file '{}': {e}", path.display()))?;
    import_spine_bytes(&bytes, default_loop)
}

/// Converts a user-supplied Spine JSON export string into validated `MotionClipDef` clips.
pub fn import_spine_json(raw_json: &str, default_loop: bool) -> Result<SpineImportBundle, String> {
    let root: Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("[PERIKSA] Invalid Spine JSON: {e}"))?;
    let root_obj = root
        .as_object()
        .ok_or_else(|| "[PERIKSA] Spine JSON root must be an object".to_string())?;
    let skeleton_spine_version = root_obj
        .get("skeleton")
        .and_then(|s| s.get("spine"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let anims_obj = root_obj
        .get("animations")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| {
            "[PERIKSA] Spine JSON missing non-empty 'animations' map".to_string()
        })?;

    let mut clips = Vec::with_capacity(anims_obj.len());
    let mut unmapped_set = BTreeSet::new();

    for (anim_name, anim_val) in anims_obj {
        let anim_obj = anim_val.as_object().ok_or_else(|| {
            format!("[PERIKSA] Spine animation '{anim_name}' must be an object")
        })?;

        let mut time_grid = BTreeSet::<i32>::new();
        time_grid.insert(0);
        let push_time = |grid: &mut BTreeSet<i32>, t: f32| {
            grid.insert((t * 1000.0).round() as i32);
        };

        let mut channel_tracks: Vec<(MappedChannel, Vec<(f32, f32)>)> = Vec::new();
        let mut scale_tracks: Vec<(f32, f32)> = Vec::new();
        let mut shear_tracks: Vec<(f32, f32)> = Vec::new();
        let mut curve_by_ms: BTreeMap<i32, &'static str> = BTreeMap::new();
        if let Some(bones_obj) = anim_obj.get("bones").and_then(Value::as_object) {
            for (bname, btracks_val) in bones_obj {
                let Some(btracks) = btracks_val.as_object() else {
                    continue;
                };
                let Some(ch) = map_spine_bone_name(bname) else {
                    unmapped_set.insert(bname.clone());
                    continue;
                };

                if let Some(rot_arr) = btracks.get("rotate").and_then(Value::as_array) {
                    let mut pts = Vec::with_capacity(rot_arr.len());
                    for k in rot_arr {
                        let t = check_time(anim_name, "bone.rotate", k)?;
                        let deg = read_rotate_deg(k);
                        push_time(&mut time_grid, t);
                        curve_by_ms
                            .entry((t * 1000.0).round() as i32)
                            .or_insert_with(|| parse_spine_curve_name(k));
                        pts.push((t, deg));
                    }
                    if !pts.is_empty() {
                        channel_tracks.push((ch, pts));
                    }
                }
                if let Some(tr_arr) = btracks.get("translate").and_then(Value::as_array) {
                    if matches!(ch, MappedChannel::Crouch) {
                        let mut pts = Vec::with_capacity(tr_arr.len());
                        for k in tr_arr {
                            let t = check_time(anim_name, "bone.translate", k)?;
                            let y = k.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                            push_time(&mut time_grid, t);
                            curve_by_ms
                                .entry((t * 1000.0).round() as i32)
                                .or_insert_with(|| parse_spine_curve_name(k));
                            pts.push((t, (-y / 80.0).clamp(0.0, 1.0)));
                        }
                        if !pts.is_empty() {
                            channel_tracks.push((MappedChannel::Crouch, pts));
                        }
                    }
                }
                if matches!(ch, MappedChannel::TorsoLean | MappedChannel::Crouch) {
                    if let Some(sc_arr) = btracks.get("scale").and_then(Value::as_array) {
                        for k in sc_arr {
                            let t = check_time(anim_name, "bone.scale", k)?;
                            let sy = k.get("y").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                            push_time(&mut time_grid, t);
                            scale_tracks.push((t, sy.clamp(0.78, 1.28)));
                        }
                    }
                    if let Some(sh_arr) = btracks.get("shear").and_then(Value::as_array) {
                        for k in sh_arr {
                            let t = check_time(anim_name, "bone.shear", k)?;
                            let sx = k.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                            push_time(&mut time_grid, t);
                            shear_tracks.push((t, (sx / 45.0).clamp(-1.0, 1.0)));
                        }
                    }
                }
            }
        }

        let mut slot_timelines = Vec::new();
        if let Some(slots_obj) = anim_obj.get("slots").and_then(Value::as_object) {
            for (slot_name, stracks) in slots_obj {
                if let Some(att_arr) = stracks.get("attachment").and_then(Value::as_array) {
                    let mut keys = Vec::with_capacity(att_arr.len());
                    for k in att_arr {
                        let t = check_time(anim_name, "slots.attachment", k)?;
                        push_time(&mut time_grid, t);
                        keys.push(SlotAttachmentKey {
                            t,
                            attachment: k.get("name").and_then(Value::as_str).map(str::to_string),
                        });
                    }
                    keys.sort_by(|a, b| a.t.total_cmp(&b.t));
                    if !keys.is_empty() {
                        slot_timelines.push(SlotAttachmentTimeline {
                            slot: slot_name.clone(),
                            keys,
                        });
                    }
                }
            }
        }

        let mut draw_order_keys = Vec::new();
        if let Some(do_arr) = anim_obj.get("drawOrder").and_then(Value::as_array) {
            for k in do_arr {
                let t = check_time(anim_name, "drawOrder", k)?;
                push_time(&mut time_grid, t);
                let offsets = k
                    .get("offsets")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| {
                                let slot = entry.get("slot").and_then(Value::as_str)?.to_string();
                                let off = entry.get("offset").and_then(Value::as_i64)? as i32;
                                Some(DrawOrderOffset {
                                    slot,
                                    delta_z: off.saturating_mul(10),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                draw_order_keys.push(DrawOrderKey { t, offsets });
            }
            draw_order_keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }

        let mut deform_by_slot: BTreeMap<String, Vec<DeformKey>> = BTreeMap::new();
        if let Some(deform_skins) = anim_obj.get("deform").and_then(Value::as_object) {
            for (_skin_name, slots_val) in deform_skins {
                let Some(slots_map) = slots_val.as_object() else {
                    continue;
                };
                for (slot_name, meshes_val) in slots_map {
                    let Some(meshes_map) = meshes_val.as_object() else {
                        continue;
                    };
                    for (_mesh_name, keys_val) in meshes_map {
                        let Some(keys_arr) = keys_val.as_array() else {
                            continue;
                        };
                        for k in keys_arr {
                            let t = check_time(anim_name, "deform", k)?;
                            push_time(&mut time_grid, t);
                            let verts = k
                                .get("vertices")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.chunks_exact(2)
                                        .map(|pair| {
                                            [
                                                pair[0].as_f64().unwrap_or(0.0) as f32 * 0.005,
                                                pair[1].as_f64().unwrap_or(0.0) as f32 * 0.005,
                                            ]
                                        })
                                        .collect::<Vec<[f32; 2]>>()
                                })
                                .unwrap_or_default();
                            if !verts.is_empty() {
                                deform_by_slot.entry(slot_name.clone()).or_default().push(
                                    DeformKey {
                                        t,
                                        deltas: verts,
                                        ease: None,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
        let deform_timelines: Vec<DeformTimeline> = deform_by_slot
            .into_iter()
            .map(|(slot, mut keys)| {
                keys.sort_by(|a, b| a.t.total_cmp(&b.t));
                DeformTimeline { slot, keys }
            })
            .collect();

        let mut events = Vec::new();
        if let Some(ev_arr) = anim_obj.get("events").and_then(Value::as_array) {
            for k in ev_arr {
                let t = check_time(anim_name, "events", k)?;
                push_time(&mut time_grid, t);
                let name = k
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        format!("[PERIKSA] Spine animation '{anim_name}' event missing 'name'")
                    })?
                    .to_string();
                events.push(AnimationEventKey {
                    t,
                    name,
                    payload: json!({
                        "int": k.get("int").cloned().unwrap_or(Value::Null),
                        "float": k.get("float").cloned().unwrap_or(Value::Null),
                        "string": k.get("string").cloned().unwrap_or(Value::Null),
                    }),
                });
            }
            events.sort_by(|a, b| a.t.total_cmp(&b.t));
        }

        let max_ms = *time_grid.iter().next_back().unwrap_or(&100);
        let duration_sec = ((max_ms as f32) / 1000.0).max(0.1);
        let mut keys = Vec::with_capacity(time_grid.len().max(2));
        for ms in &time_grid {
            let t = (*ms as f32) / 1000.0;
            let mut pose = ControlRigPose::default();
            for (ch, pts) in &channel_tracks {
                let val = sample_scalar_track(pts, t);
                match ch {
                    MappedChannel::HeadRoll => pose.head_roll = val.clamp(-30.0, 30.0),
                    MappedChannel::TorsoLean => pose.lean_forward = (val / 45.0).clamp(-0.6, 1.0),
                    MappedChannel::ArmLRaise => pose.arm_l.raise = (val / 90.0).clamp(-0.5, 1.0),
                    MappedChannel::ArmLBend => {
                        pose.arm_l.bend = (val.abs() / 120.0).clamp(0.0, 1.0)
                    }
                    MappedChannel::ArmRRaise => pose.arm_r.raise = (val / 90.0).clamp(-0.5, 1.0),
                    MappedChannel::ArmRBend => {
                        pose.arm_r.bend = (val.abs() / 120.0).clamp(0.0, 1.0)
                    }
                    MappedChannel::LegLForward => {
                        pose.leg_l.forward = (val / 60.0).clamp(-1.0, 1.0)
                    }
                    MappedChannel::LegRForward => {
                        pose.leg_r.forward = (val / 60.0).clamp(-1.0, 1.0)
                    }
                    MappedChannel::TurnYaw => pose.turn_yaw_deg = val.clamp(-180.0, 180.0),
                    MappedChannel::Crouch => pose.crouch = pose.crouch.max(val).clamp(0.0, 1.0),
                }
            }
            if !scale_tracks.is_empty() {
                let sy = sample_scalar_track(&scale_tracks, t).clamp(0.78, 1.28);
                let sxz = (1.0 / sy.sqrt()).clamp(0.78, 1.28);
                pose.squash_stretch = Some([sxz, sy, sxz]);
            }
            if !shear_tracks.is_empty() {
                pose.lean_side = sample_scalar_track(&shear_tracks, t).clamp(-1.0, 1.0);
            }
            let ease = curve_by_ms.get(ms).copied().unwrap_or("linear").to_string();
            keys.push(ControlRigKeyframe {
                t,
                ease: Some(ease),
                pose,
                ..Default::default()
            });
        }
        if keys.len() == 1 {
            let mut end_k = keys[0].clone();
            end_k.t = duration_sec;
            keys.push(end_k);
        }

        let clip = MotionClipDef {
            version: 1,
            id: anim_name.clone(),
            duration_sec,
            looping: default_loop,
            keys,
            events,
            slot_timelines,
            draw_order_keys,
            deform_timelines,
        };
        clip.validate()?;
        clips.push(clip);
    }

    Ok(SpineImportBundle {
        skeleton_spine_version,
        clips,
        unmapped_bones: unmapped_set.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation_state::{AnimationState, TrackPlayOptions};
    use crate::skeleton::{RigProportions, SkeletonPose};
    use glam::Vec3;

    #[test]
    fn imports_spine_json_clip_into_validated_animation_state() {
        let spine_json = r#"{
            "skeleton": { "spine": "4.2.00" },
            "animations": {
                "attack": {
                    "bones": {
                        "upper_arm_r": {
                            "rotate": [
                                { "time": 0.0, "value": 0.0 },
                                { "time": 0.4, "value": 85.0 }
                            ]
                        },
                        "forearm_r": {
                            "rotate": [
                                { "time": 0.0, "value": 10.0 },
                                { "time": 0.4, "value": 60.0 }
                            ]
                        },
                        "pelvis": {
                            "translate": [
                                { "time": 0.0, "y": 0.0 },
                                { "time": 0.4, "y": -20.0 }
                            ]
                        }
                    },
                    "slots": {
                        "weapon": {
                            "attachment": [
                                { "time": 0.0, "name": "parts/sword_idle.png" },
                                { "time": 0.25, "name": "parts/sword_glow.png" }
                            ]
                        }
                    },
                    "drawOrder": [
                        { "time": 0.25, "offsets": [{ "slot": "weapon", "offset": 2 }] }
                    ],
                    "deform": {
                        "default": {
                            "cloak": {
                                "cloak_mesh": [
                                    { "time": 0.0, "vertices": [0.0, 0.0, 0.0, 0.0] },
                                    { "time": 0.4, "vertices": [12.0, -4.0, 12.0, -4.0] }
                                ]
                            }
                        }
                    },
                    "events": [
                        { "time": 0.25, "name": "slash_hit", "string": "fx_spark" }
                    ]
                }
            }
        }"#;

        let bundle = import_spine_json(spine_json, false).expect("import spine json");
        assert_eq!(bundle.skeleton_spine_version.as_deref(), Some("4.2.00"));
        assert_eq!(bundle.clips.len(), 1);
        let clip = &bundle.clips[0];
        assert_eq!(clip.id, "attack");
        assert_eq!(clip.slot_timelines.len(), 1);
        assert_eq!(clip.draw_order_keys.len(), 1);
        assert_eq!(clip.deform_timelines.len(), 1);
        assert_eq!(clip.events.len(), 1);

        let mut state = AnimationState::new();
        state
            .set_animation(0, clip.clone(), TrackPlayOptions::default())
            .expect("set animation");
        let events = state.update(0.35).expect("update");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name, "slash_hit");
        let (_pose, extras) = state.apply_pose_and_slots(
            &SkeletonPose::default(),
            Vec3::ZERO,
            0.0,
            RigProportions::anime_hero(),
            1.0,
        );
        assert_eq!(
            extras.slot_attachments.get("weapon"),
            Some(&Some("parts/sword_glow.png".to_string()))
        );
        assert_eq!(extras.slot_z_deltas.get("weapon"), Some(&20));
    }

    #[test]
    fn rejects_invalid_spine_json_or_negative_times_with_periksa() {
        let bad_json = import_spine_json("{ not valid", false).unwrap_err();
        assert!(bad_json.contains("[PERIKSA]"));

        let empty_anims = import_spine_json(r#"{ "animations": {} }"#, false).unwrap_err();
        assert!(empty_anims.contains("[PERIKSA]"));

        let neg_time = import_spine_json(
            r#"{ "animations": { "bad": { "events": [{ "time": -0.2, "name": "hit" }] } } }"#,
            false,
        )
        .unwrap_err();
        assert!(neg_time.contains("[PERIKSA]"));

        // Binary .skel payload detection yields explicit [PERIKSA] error
        let skel_err = import_spine_bytes(&[0x00, 0x05, b'3', b'.', b'8', 0x00, 0x01], false).unwrap_err();
        assert!(skel_err.contains(".skel") && skel_err.contains("[PERIKSA]"));
        let skel_path_err = import_spine_file(std::path::Path::new("hero.skel"), false).unwrap_err();
        assert!(skel_path_err.contains(".skel") && skel_path_err.contains("[PERIKSA]"));
    }

    #[test]
    fn imports_spine_38_angle_stepped_scale_and_shear_json() {
        let spine38 = r#"{
            "skeleton": { "spine": "3.8.99" },
            "animations": {
                "jump_step": {
                    "bones": {
                        "torso": {
                            "rotate": [
                                { "time": 0.0, "angle": 0.0, "curve": "stepped" },
                                { "time": 0.3, "angle": 22.5, "curve": [0.42, 0.0, 0.58, 1.0] }
                            ],
                            "scale": [
                                { "time": 0.0, "y": 1.0 },
                                { "time": 0.3, "y": 1.15 }
                            ],
                            "shear": [
                                { "time": 0.0, "x": 0.0 },
                                { "time": 0.3, "x": 9.0 }
                            ]
                        }
                    }
                }
            }
        }"#;

        let bundle = import_spine_bytes(spine38.as_bytes(), false).expect("import spine 3.8");
        assert_eq!(bundle.skeleton_spine_version.as_deref(), Some("3.8.99"));
        let clip = &bundle.clips[0];
        assert_eq!(clip.keys[0].ease.as_deref(), Some("step"));
        assert_eq!(clip.keys[1].ease.as_deref(), Some("in_out_cubic"));
        assert!((clip.keys[1].pose.lean_forward - 0.5).abs() < 1e-4);
        assert!(clip.keys[1].pose.squash_stretch.is_some());
        assert!((clip.keys[1].pose.lean_side - 0.2).abs() < 1e-4);
    }
}
