//! Fase 3 — Bidirectional Domain Adapter bridging `RigFilmSpec` <-> `aetheria_motion::UniversalMotionDoc`
//! so `aetheria-rig` operates as a clean domain backend of the independent Universal Motion Runtime.

use crate::channel_motion::ChannelMotionDoc;
use crate::control_channels::ControlChannels;
use crate::schema::{ActorSpec, CameraBeat, PropSpec, RigFilmSpec, StageSpec, TimelineBeat};
use crate::universal_motion::{PropAttachmentSpec, PropTransformKey};
use aetheria_motion::{
    validate_universal_motion_doc, AttachmentSpec, TransformSpec, UniversalAction, UniversalActor,
    UniversalCamera, UniversalDomain, UniversalMotionDoc, UniversalObject, UniversalTimelineItem,
    CURRENT_SCHEMA_VERSION, UNIVERSAL_MOTION_SCHEMA,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Converts a `RigFilmSpec` into a validated `aetheria_motion::UniversalMotionDoc`
/// without mutating or coupling `aetheria-motion` to `aetheria-rig`.
pub fn rig_film_to_universal_motion(spec: &RigFilmSpec) -> Result<UniversalMotionDoc, String> {
    let duration = spec.duration_sec().max(0.1);
    let actors: Vec<UniversalActor> = spec
        .actors
        .iter()
        .map(|a| UniversalActor {
            id: a.id.clone(),
            domain: UniversalDomain::Rig,
            preset: Some(a.preset.clone()),
            transform: TransformSpec {
                pos: Some(a.start_pos),
                rot_euler_deg: Some([0.0, a.start_yaw, 0.0]),
                rot_quat: None,
                scale: Some([a.scale, a.scale, a.scale]),
            },
            metadata: HashMap::new(),
        })
        .collect();

    let objects: Vec<UniversalObject> = spec
        .stage
        .props
        .iter()
        .map(|p| UniversalObject {
            id: p.id.clone(),
            domain: UniversalDomain::Object,
            kind: p.kind.clone(),
            transform: TransformSpec {
                pos: Some(p.pos),
                rot_euler_deg: Some([0.0, p.yaw, 0.0]),
                rot_quat: None,
                scale: Some([p.scale, p.scale, p.scale]),
            },
            anchors: HashMap::new(),
            attach: p.attach_to.as_ref().map(|att| AttachmentSpec {
                parent_id: att.actor.clone(),
                anchor: Some(att.bone.clone()),
                offset: att.offset,
                from_t: att.from_t,
                to_t: att.to_t,
            }),
            effects: Vec::new(),
            metadata: HashMap::new(),
        })
        .collect();

    let cameras: Vec<UniversalCamera> = spec
        .camera
        .iter()
        .enumerate()
        .map(|(i, c)| UniversalCamera {
            id: format!("cam_{i}"),
            mode: c.mode.clone(),
            target: c.target.clone(),
            transform: TransformSpec {
                pos: c.eye_pos,
                ..Default::default()
            },
            fov: c.fov.unwrap_or(36.0),
        })
        .collect();

    let timeline: Vec<UniversalTimelineItem> = spec
        .timeline
        .iter()
        .enumerate()
        .map(|(i, b)| UniversalTimelineItem {
            id: format!("beat_{i}"),
            t: b.t,
            target_id: b.actor.clone(),
            domain: UniversalDomain::Rig,
            action: Some(UniversalAction {
                name: b.base.clone(),
                target: None,
                params: HashMap::new(),
            }),
            transform: b.move_to.map(|p| TransformSpec {
                pos: Some(p),
                ..Default::default()
            }),
            path_points: b.path_points.clone().unwrap_or_default(),
            ease: b.ease.clone(),
            weight: 1.0,
            effects: Vec::new(),
        })
        .collect();

    let doc = UniversalMotionDoc {
        schema: UNIVERSAL_MOTION_SCHEMA.to_string(),
        schema_version: CURRENT_SCHEMA_VERSION,
        duration,
        fps: spec.fps.clamp(1, 120),
        actors,
        objects,
        cameras,
        custom_channels: Vec::new(),
        timeline,
        channels: Vec::new(),
        extensions: None,
    };
    validate_universal_motion_doc(&doc)?;
    Ok(doc)
}

/// Compiles a validated `aetheria_motion::UniversalMotionDoc` into a specialized
/// `RigFilmSpec` covering all `Rig`, `Object`, and `Camera` entities in the scene
/// so one Universal Motion JSON can render 3D/2.5D characters + props through `RigScene`.
pub fn universal_motion_to_rig_film(
    doc: &UniversalMotionDoc,
    width: u32,
    height: u32,
) -> Result<RigFilmSpec, String> {
    validate_universal_motion_doc(doc)?;
    let reg = ControlChannels::load_embedded();
    let valid_rig_ids: HashSet<&str> = reg.channels.iter().map(|c| c.id.as_str()).collect();
    let custom_ids: HashSet<&str> = doc.custom_channels.iter().map(|c| c.id.as_str()).collect();

    let mut actors: Vec<ActorSpec> = Vec::with_capacity(doc.actors.len());
    for a in &doc.actors {
        let mut tracks_json: Vec<Value> = Vec::new();
        for tr in &doc.channels {
            if tr.target_id != a.id {
                continue;
            }
            if !valid_rig_ids.contains(tr.channel.as_str()) && !custom_ids.contains(tr.channel.as_str()) {
                continue;
            }
            let keys: Vec<Value> = tr
                .keys
                .iter()
                .map(|k| match (&k.ease, k.bezier) {
                    (_, Some(bz)) => json!([k.t, k.value, bz]),
                    (Some(ez), None) => json!([k.t, k.value, ez]),
                    _ => json!([k.t, k.value]),
                })
                .collect();
            tracks_json.push(json!({ "ch": tr.channel, "keys": keys }));
        }

        let inline_cm = if !tracks_json.is_empty() {
            let cm_val = json!({
                "version": 1,
                "id": format!("um_{}", a.id),
                "duration": doc.duration,
                "layerMode": "overlay",
                "customChannels": doc.custom_channels.iter().map(|c| json!({
                    "id": c.id,
                    "bone": c.bone,
                    "axis": c.axis,
                    "min": c.min,
                    "max": c.max,
                    "default": c.default,
                    "wrap": c.wrap,
                })).collect::<Vec<_>>(),
                "tracks": tracks_json,
            });
            Some(ChannelMotionDoc::from_json_str(&cm_val.to_string(), reg)?)
        } else {
            None
        };

        actors.push(ActorSpec {
            id: a.id.clone(),
            preset: a.preset.clone().unwrap_or_else(|| "aria".to_string()),
            blueprint_path: a.metadata.get("blueprintPath").and_then(Value::as_str).map(str::to_string),
            start_pos: a.transform.pos.unwrap_or([0.0, 0.0, 0.0]),
            start_yaw: a.transform.rot_euler_deg.map(|r| r[1]).unwrap_or(0.0),
            scale: a.transform.scale.map(|s| s[0]).unwrap_or(1.0),
            inline_channel_motion: inline_cm,
            ..Default::default()
        });
    }

    // Collect `grab` / `attach` interaction windows so objects map seamlessly to `PropSpec.attach_to`
    let mut grab_attach_for_obj: HashMap<String, PropAttachmentSpec> = HashMap::new();
    for item in &doc.timeline {
        if let Some(act) = &item.action {
            let name = act.name.trim().to_ascii_lowercase();
            if matches!(name.as_str(), "grab" | "attach") {
                if let Some(tgt) = &act.target {
                    let bone = act
                        .params
                        .get("handBone")
                        .or_else(|| act.params.get("hand_bone"))
                        .and_then(Value::as_str)
                        .unwrap_or("HandR")
                        .to_string();
                    grab_attach_for_obj.entry(tgt.id.clone()).or_insert(PropAttachmentSpec {
                        actor: item.target_id.clone(),
                        bone,
                        offset: tgt.offset,
                        from_t: Some(item.t[0]),
                        to_t: Some(item.t[1]),
                    });
                }
            }
        }
    }

    let props: Vec<PropSpec> = doc
        .objects
        .iter()
        .filter(|o| o.domain == UniversalDomain::Object)
        .map(|o| {
            let attach_to = o
                .attach
                .as_ref()
                .map(|att| PropAttachmentSpec {
                    actor: att.parent_id.clone(),
                    bone: att.anchor.clone().unwrap_or_else(|| "HandR".to_string()),
                    offset: att.offset,
                    from_t: att.from_t,
                    to_t: att.to_t,
                })
                .or_else(|| grab_attach_for_obj.get(&o.id).cloned());

            // Collect object.posX/Y/Z or timeline Place/Move keyframes
            let mut key_times: Vec<f32> = Vec::new();
            for tr in &doc.channels {
                if tr.target_id == o.id {
                    for k in &tr.keys {
                        if !key_times.iter().any(|&kt| (kt - k.t).abs() < 1e-4) {
                            key_times.push(k.t);
                        }
                    }
                }
            }
            key_times.sort_by(f32::total_cmp);
            let mut keys: Vec<PropTransformKey> = Vec::new();
            for kt in key_times {
                let mut pos = o.transform.pos.unwrap_or([0.0, 0.0, 0.0]);
                let mut yaw: Option<f32> = None;
                let mut scale: Option<f32> = None;
                let mut key_ease: Option<String> = None;
                for tr in &doc.channels {
                    if tr.target_id != o.id {
                        continue;
                    }
                    if let Some(k) = tr.keys.iter().find(|k| (k.t - kt).abs() < 1e-4) {
                        if k.ease.is_some() {
                            key_ease = k.ease.clone();
                        }
                        match tr.channel.as_str() {
                            "object.posX" => pos[0] = k.value,
                            "object.posY" => pos[1] = k.value,
                            "object.posZ" => pos[2] = k.value,
                            "object.yawDeg" => yaw = Some(k.value),
                            "object.scale" => scale = Some(k.value),
                            _ => {}
                        }
                    }
                }
                keys.push(PropTransformKey {
                    t: kt,
                    pos: Some(pos),
                    yaw,
                    scale,
                    ease: key_ease,
                    ..Default::default()
                });
            }
            for item in &doc.timeline {
                if item.domain == UniversalDomain::Object && item.target_id == o.id {
                    if !item.path_points.is_empty() {
                        let first_pt = item.path_points.first().copied();
                        let last_pt = item.path_points.last().copied();
                        if !keys.iter().any(|k| (k.t - item.t[0]).abs() < 1e-4) {
                            keys.push(PropTransformKey {
                                t: item.t[0],
                                pos: first_pt,
                                ease: item.ease.clone(),
                                ..Default::default()
                            });
                        }
                        if let Some(existing) = keys.iter_mut().find(|k| (k.t - item.t[1]).abs() < 1e-4) {
                            if last_pt.is_some() {
                                existing.pos = last_pt;
                            }
                            existing.path_points = Some(item.path_points.clone());
                            if existing.ease.is_none() {
                                existing.ease = item.ease.clone();
                            }
                        } else {
                            keys.push(PropTransformKey {
                                t: item.t[1],
                                pos: last_pt,
                                path_points: Some(item.path_points.clone()),
                                ease: item.ease.clone(),
                                ..Default::default()
                            });
                        }
                    } else if let Some(tr_pos) = item.transform.as_ref().and_then(|t| t.pos) {
                        if let Some(existing) = keys.iter_mut().find(|k| (k.t - item.t[1]).abs() < 1e-4) {
                            existing.pos = Some(tr_pos);
                        } else {
                            keys.push(PropTransformKey {
                                t: item.t[1],
                                pos: Some(tr_pos),
                                ease: item.ease.clone(),
                                ..Default::default()
                            });
                        }
                    }
                }
            }
            keys.sort_by(|a, b| a.t.total_cmp(&b.t));

            PropSpec {
                id: o.id.clone(),
                kind: if o.kind.trim().is_empty() { "crate".into() } else { o.kind.clone() },
                pos: o.transform.pos.unwrap_or([0.0, 0.0, 0.0]),
                yaw: o.transform.rot_euler_deg.map(|r| r[1]).unwrap_or(0.0),
                scale: o.transform.scale.map(|s| s[0]).unwrap_or(0.35),
                seat_height: None,
                color: o.metadata.get("color").and_then(Value::as_str).map(str::to_string),
                keys,
                attach_to,
                generator: None,
            }
        })
        .collect();

    let mut timeline: Vec<TimelineBeat> = Vec::new();
    let mut overlay_items: Vec<(&UniversalTimelineItem, String)> = Vec::new();
    for item in &doc.timeline {
        if item.domain != UniversalDomain::Rig {
            continue;
        }
        let act_name = item
            .action
            .as_ref()
            .map(|a| a.name.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "idle".to_string());
        if matches!(act_name.as_str(), "grab" | "release" | "attach" | "detach" | "place") {
            continue;
        }
        let is_overlay_req = matches!(act_name.as_str(), "gesture" | "wave" | "talk_gesture")
            || item
                .action
                .as_ref()
                .and_then(|a| a.params.get("layerMode").and_then(Value::as_str))
                .is_some_and(|m| m.eq_ignore_ascii_case("overlay"));
        if is_overlay_req && timeline.iter().any(|b| b.actor == item.target_id && b.t[0] < item.t[1] && b.t[1] > item.t[0]) {
            overlay_items.push((item, act_name));
            continue;
        }
        let mapped_base = if act_name == "gesture" {
            "idle".to_string()
        } else {
            act_name.clone()
        };
        let act_params = item.action.as_ref().map(|a| &a.params);
        let beat_intent: Vec<crate::schema::BeatIntentSpec> = act_params
            .and_then(|p| p.get("intent"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        timeline.push(TimelineBeat {
            t: item.t,
            actor: item.target_id.clone(),
            base: mapped_base,
            yaw_to: act_params.and_then(|p| p.get("yawTo")).and_then(Value::as_f64).map(|v| v as f32),
            move_to: item
                .transform
                .as_ref()
                .and_then(|t| t.pos)
                .or_else(|| item.path_points.last().copied()),
            path_points: if item.path_points.is_empty() {
                None
            } else {
                Some(item.path_points.clone())
            },
            ease: item.ease.clone(),
            reach_prop: item
                .action
                .as_ref()
                .and_then(|a| {
                    if a.name.eq_ignore_ascii_case("reach") {
                        a.target.as_ref().map(|t| t.id.clone())
                    } else {
                        a.params.get("reachProp").and_then(Value::as_str).map(str::to_string)
                    }
                }),
            reach_hand: act_params.and_then(|p| p.get("reachHand")).and_then(Value::as_str).map(str::to_string),
            focus_target: item
                .action
                .as_ref()
                .and_then(|a| {
                    if a.name.eq_ignore_ascii_case("look_at") || a.name.eq_ignore_ascii_case("focus") {
                        a.target.as_ref().map(|t| t.id.clone())
                    } else {
                        a.params.get("focusTarget").and_then(Value::as_str).map(str::to_string)
                    }
                }),
            expr: act_params.and_then(|p| p.get("expression")).and_then(Value::as_str).map(str::to_string),
            intent: beat_intent,
            ..Default::default()
        });
    }
    for (ov, act_name) in overlay_items {
        let mapped_upper = if act_name == "gesture" {
            "talk_gesture".to_string()
        } else {
            act_name
        };
        for beat in timeline.iter_mut() {
            if beat.actor == ov.target_id && beat.t[0] < ov.t[1] && beat.t[1] > ov.t[0] {
                beat.upper = Some(mapped_upper.clone());
                beat.upper_weight = Some(ov.weight.clamp(0.0, 1.0));
            }
        }
    }
    if timeline.is_empty() {
        for a in &actors {
            timeline.push(TimelineBeat {
                t: [0.0, doc.duration],
                actor: a.id.clone(),
                base: "idle".to_string(),
                ..Default::default()
            });
        }
    }

    let camera: Vec<CameraBeat> = if doc.cameras.is_empty() {
        vec![CameraBeat {
            t: [0.0, doc.duration],
            mode: "track".into(),
            target: actors.first().map(|a| a.id.clone()).or_else(|| props.first().map(|p| p.id.clone())),
            fov: Some(36.0),
            dist: Some(2.8),
            ..Default::default()
        }]
    } else {
        doc.cameras
            .iter()
            .map(|c| CameraBeat {
                t: [0.0, doc.duration],
                mode: c.mode.clone(),
                target: c.target.clone(),
                eye_pos: c.transform.pos,
                fov: Some(c.fov),
                dist: Some(2.8),
                ..Default::default()
            })
            .collect()
    };

    let phys_val = doc
        .objects
        .iter()
        .find_map(|o| o.metadata.get("physicsIntent").cloned())
        .or_else(|| {
            doc.extensions
                .as_ref()
                .and_then(|e| e.physics.as_ref())
                .and_then(|p| p.intent_ref.as_deref())
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
        });
    let (physics, physics_bake) = if let Some(pv) = phys_val {
        let (_, phys_scene, dur, phys_fps) = crate::physics_intent::compile_physics_intent_json(pv)?;
        let bake = crate::bake::PhysicsBake::generate(&phys_scene, dur.max(doc.duration).max(0.1), phys_fps.max(12.0))?;
        (Some(phys_scene), Some(bake))
    } else if let Some(phys_ext) = doc.extensions.as_ref().and_then(|e| e.physics.as_ref()) {
        if !doc.objects.is_empty() {
            let mut bodies = vec![crate::rigid_body::PhysicsBodySpec::fixed_floor("floor", 0.0)];
            for o in &doc.objects {
                let mass_kg = o
                    .metadata
                    .get("massKg")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(1.0)
                    .max(0.05);
                let radius = (o.transform.scale.unwrap_or([1.0, 1.0, 1.0]).iter().copied().fold(0.25f32, f32::max) * 0.25).max(0.05);
                let mut body = crate::rigid_body::PhysicsBodySpec::sphere(o.id.clone(), mass_kg, radius);
                body.position = o.transform.pos.unwrap_or([0.0, 1.0, 0.0]);
                if matches!(phys_ext.mode, aetheria_motion::PhysicsMode::PropOnly) {
                    body.kind = crate::rigid_body::PhysicsBodyKind::KinematicPosition;
                }
                bodies.push(body);
            }
            let wind_vec = doc
                .extensions
                .as_ref()
                .and_then(|e| e.secondary.as_ref())
                .and_then(|s| s.cloth_wind);
            let force_field = wind_vec.map(|w| crate::sim_core::SimForceField {
                wind_accel: w,
                ..Default::default()
            });
            let phys_scene = crate::rigid_body::PhysicsSceneSpec {
                bodies,
                force_field,
                ..Default::default()
            };
            let bake = crate::bake::PhysicsBake::generate(
                &phys_scene,
                doc.duration.max(0.1),
                (doc.fps.clamp(12, 120)) as f32,
            )?;
            (Some(phys_scene), Some(bake))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    let stage_preset = doc
        .actors
        .iter()
        .find_map(|a| a.metadata.get("stagePreset").and_then(Value::as_str).map(str::to_string))
        .or_else(|| {
            doc.objects
                .iter()
                .find_map(|o| o.metadata.get("stagePreset").and_then(Value::as_str).map(str::to_string))
        });

    let style = doc
        .actors
        .iter()
        .find_map(|a| a.metadata.get("style").and_then(Value::as_str).map(str::to_string))
        .or_else(|| {
            doc.objects
                .iter()
                .find_map(|o| o.metadata.get("style").and_then(Value::as_str).map(str::to_string))
        });

    let spec = RigFilmSpec {
        version: 1,
        width: width.max(64),
        height: height.max(64),
        fps: doc.fps.clamp(1, 120),
        render_profile: Some("npr_v2".to_string()),
        style,
        actors,
        stage: StageSpec {
            preset: stage_preset,
            props,
            ..Default::default()
        },
        camera,
        timeline,
        physics,
        physics_bake,
        ..Default::default()
    };
    spec.validate()?;
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aetheria_motion::UniversalMotionRuntime;

    #[test]
    fn demo_rig_film_adapts_cleanly_into_universal_motion_runtime() {
        let spec = crate::demo_12s_film_spec();
        let doc = rig_film_to_universal_motion(&spec).expect("adapt rig film");
        let rt = UniversalMotionRuntime::with_builtin_evaluators();
        let snap = rt.evaluate_frame(&doc, 1.0).expect("evaluate adapted frame");
        assert!(snap.domains[&UniversalDomain::Rig].entities.contains_key("kribo"));
    }

    #[test]
    fn complex_universal_motion_doc_compiles_to_rig_scene_and_drives_rendering() {
        let raw: Value = serde_json::from_str(include_str!(
            "../../aetheria-motion/examples/complex_multidomain.json"
        ))
        .expect("parse complex example");
        let doc = aetheria_motion::migrate_universal_motion_json(raw).expect("valid universal doc");
        let rig_spec = universal_motion_to_rig_film(&doc, 320, 320).expect("adapt universal doc -> RigFilmSpec");
        let scene = crate::RigScene::new(rig_spec, None).expect("build RigScene from UniversalMotionDoc");
        let props = scene.resolve_prop_transforms_at(1.5);
        assert!(props.contains_key("cup"));
        // Verify hero grabbed cup at t in [0.5..3.5] while walking along pathPoints
        let (tl, _pose) = scene.eval_actor_pose_public(&scene.spec.actors[0], &HashMap::new(), 1.5);
        assert!(tl.pos.z > 0.2);
    }

    #[test]
    fn universal_motion_physics_extension_compiles_into_rig_film_physics() {
        let mut doc = rig_film_to_universal_motion(&crate::demo_12s_film_spec()).expect("base doc");
        doc.fps = 24;
        doc.objects.push(UniversalObject {
            id: "falling_crate".to_string(),
            domain: UniversalDomain::Object,
            kind: "box".to_string(),
            transform: TransformSpec {
                pos: Some([0.0, 2.0, 0.0]),
                ..Default::default()
            },
            attach: None,
            anchors: HashMap::new(),
            effects: Vec::new(),
            metadata: HashMap::new(),
        });
        doc.extensions = Some(aetheria_motion::MotionExtensionsSpec {
            physics: Some(aetheria_motion::PhysicsExtensionSpec {
                mode: aetheria_motion::PhysicsMode::Ballistic,
                ..Default::default()
            }),
            ..Default::default()
        });
        let rig_spec = universal_motion_to_rig_film(&doc, 160, 120).expect("adapt with physics ext");
        assert!(rig_spec.physics.is_some(), "RigFilmSpec.physics must be populated");
        let bake = rig_spec.physics_bake.as_ref().expect("RigFilmSpec.physics_bake must be populated");
        let y0 = bake.sample_at(0.0).bodies["falling_crate"].position[1];
        let y_end = bake.sample_at(0.6).bodies["falling_crate"].position[1];
        assert!(y_end < y0 - 0.5, "ballistic object must fall: y0={y0}, y_end={y_end}");
    }
}
