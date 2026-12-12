//! Fase 3F — Cross-Domain `UniversalMotionRuntime` & `DomainEvaluator` trait.
//!
//! Orchestrates Parse -> Validate -> Sample Channels -> Resolve AttachmentGraph -> Schedule
//! domain evaluators (`Object -> Camera -> Rig -> Html2d -> Svg -> Text -> Shape -> Effects`)
//! so one Universal Motion JSON controls every animation domain in one synchronized timeline.

use crate::core::contract::{
    migrate_universal_motion_json, validate_universal_motion_doc_with_registry, TransformSpec,
    UniversalDomain, UniversalMotionDoc,
};
use crate::core::effects::{
    evaluate_effect_stack, hash_effects_prefix, DeferredPassSpec, EffectPrefixCache, EffectSpec,
    EffectStackEvaluation, PrefixCacheKey,
};
use crate::core::interaction::{
    AttachmentEdge, AttachmentGraph, InteractionActionKind, InteractionEvent,
    ResolvedWorldTransform,
};
use crate::core::interpolation::{
    eval_ease, interpolate_keyframes_scalar, interpolate_keyframes_wrapped_scalar,
    normalize_keyframes, sample_arc_length_path, sample_time_clamped, tangent_to_yaw_deg,
    ScalarKeyframe, Transform3D,
};
use crate::core::overlay::{
    evaluate_character_layer_stack, BlendMode, LayerStage, MotionLayer, RootMotionState,
};
use crate::core::registry::ChannelRegistry;
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub struct DomainEvalContext<'a> {
    pub t: f32,
    pub doc: &'a UniversalMotionDoc,
    pub registry: &'a ChannelRegistry,
    pub resolved_transforms: &'a HashMap<String, ResolvedWorldTransform>,
    pub sampled_channels: &'a HashMap<(String, String), f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainFrameOutput {
    pub domain: UniversalDomain,
    pub entities: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalFrameSnapshot {
    pub t: f32,
    pub domains: BTreeMap<UniversalDomain, DomainFrameOutput>,
    #[serde(default)]
    pub deferred_passes: Vec<DeferredPassSpec>,
}

pub trait DomainEvaluator: Send + Sync {
    fn domain(&self) -> UniversalDomain;
    fn evaluate(&self, ctx: &DomainEvalContext<'_>) -> Result<DomainFrameOutput, String>;
}

fn transform_from_spec(spec: &TransformSpec) -> Transform3D {
    let pos = spec.pos.map(Vec3::from_array).unwrap_or(Vec3::ZERO);
    let rot = if let Some(q) = spec.rot_quat {
        Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize()
    } else if let Some(e) = spec.rot_euler_deg {
        Quat::from_euler(
            EulerRot::YXZ,
            e[1].to_radians(),
            e[0].to_radians(),
            e[2].to_radians(),
        )
    } else {
        Quat::IDENTITY
    };
    let scale = spec.scale.map(Vec3::from_array).unwrap_or(Vec3::ONE);
    Transform3D { pos, rot, scale }
}

pub struct ObjectDomainEvaluator;
impl DomainEvaluator for ObjectDomainEvaluator {
    fn domain(&self) -> UniversalDomain {
        UniversalDomain::Object
    }

    fn evaluate(&self, ctx: &DomainEvalContext<'_>) -> Result<DomainFrameOutput, String> {
        let mut entities = BTreeMap::new();
        for o in &ctx.doc.objects {
            if o.domain != UniversalDomain::Object {
                continue;
            }
            let tr = ctx.resolved_transforms.get(&o.id);
            let pos = tr.map(|r| r.world.pos.to_array()).unwrap_or([0.0; 3]);
            let rot = tr
                .map(|r| r.world.rot.to_array())
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let attached_to = tr.and_then(|r| r.attached_to.clone());
            entities.insert(
                o.id.clone(),
                json!({ "kind": o.kind, "pos": pos, "rotQuat": rot, "attachedTo": attached_to }),
            );
        }
        Ok(DomainFrameOutput {
            domain: self.domain(),
            entities,
        })
    }
}

pub struct CameraDomainEvaluator;
impl DomainEvaluator for CameraDomainEvaluator {
    fn domain(&self) -> UniversalDomain {
        UniversalDomain::Camera
    }

    fn evaluate(&self, ctx: &DomainEvalContext<'_>) -> Result<DomainFrameOutput, String> {
        let mut entities = BTreeMap::new();
        for c in &ctx.doc.cameras {
            let target_pos = c
                .target
                .as_deref()
                .and_then(|tid| ctx.resolved_transforms.get(tid))
                .map(|r| r.world.pos.to_array())
                .unwrap_or([0.0, 0.85, 0.0]);
            let fov = ctx
                .sampled_channels
                .get(&(c.id.clone(), "camera.fov".to_string()))
                .copied()
                .unwrap_or(c.fov);
            let dist = ctx
                .sampled_channels
                .get(&(c.id.clone(), "camera.dist".to_string()))
                .copied()
                .unwrap_or(2.6);
            entities.insert(
                c.id.clone(),
                json!({ "mode": c.mode, "target": c.target, "targetPos": target_pos, "fov": fov, "dist": dist }),
            );
        }
        Ok(DomainFrameOutput {
            domain: self.domain(),
            entities,
        })
    }
}

pub struct RigDomainEvaluator;
impl DomainEvaluator for RigDomainEvaluator {
    fn domain(&self) -> UniversalDomain {
        UniversalDomain::Rig
    }

    fn evaluate(&self, ctx: &DomainEvalContext<'_>) -> Result<DomainFrameOutput, String> {
        let mut entities = BTreeMap::new();
        for a in &ctx.doc.actors {
            if a.domain != UniversalDomain::Rig {
                continue;
            }
            let base_tr = ctx
                .resolved_transforms
                .get(&a.id)
                .map(|r| r.world)
                .unwrap_or_default();
            let mut layers = vec![MotionLayer {
                id: format!("{}_base", a.id),
                stage: LayerStage::Base,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                root_motion: Some(RootMotionState {
                    pos: base_tr.pos,
                    yaw_rad: base_tr.rot.to_euler(EulerRot::YXZ).0,
                    velocity: Vec3::ZERO,
                }),
                ..Default::default()
            }];

            let mut active_actions = Vec::new();
            for (bi, item) in ctx.doc.timeline.iter().enumerate() {
                if item.target_id == a.id
                    && item.domain == UniversalDomain::Rig
                    && ctx.t >= item.t[0]
                    && ctx.t <= item.t[1]
                {
                    if let Some(act) = &item.action {
                        active_actions.push(act.name.clone());
                        let is_loco = matches!(
                            act.name.trim().to_ascii_lowercase().as_str(),
                            "walk" | "run" | "sneak" | "jump" | "idle"
                        );
                        let mut root_motion = None;
                        if let Some(tr) = &item.transform {
                            if tr.pos.is_some() {
                                root_motion = Some(RootMotionState {
                                    pos: base_tr.pos,
                                    yaw_rad: base_tr.rot.to_euler(EulerRot::YXZ).0,
                                    velocity: Vec3::ZERO,
                                });
                            }
                        }
                        layers.push(MotionLayer {
                            id: format!("{}_{}", a.id, item.id),
                            stage: if is_loco {
                                LayerStage::Locomotion
                            } else {
                                LayerStage::Action
                            },
                            priority: bi as i32,
                            weight: item.weight,
                            blend_mode: BlendMode::Override,
                            root_motion,
                            ..Default::default()
                        });
                    }
                }
            }

            // Build prioritized, weighted channel layers honoring Override vs Additive & custom bone bindings
            for (ci, tr) in ctx.doc.channels.iter().enumerate() {
                if tr.target_id != a.id {
                    continue;
                }
                let Some(&val) = ctx
                    .sampled_channels
                    .get(&(a.id.clone(), tr.channel.clone()))
                else {
                    continue;
                };
                let bm = match tr.blend_mode.as_deref().map(str::trim) {
                    Some(s) if s.eq_ignore_ascii_case("additive") => BlendMode::Additive,
                    _ => BlendMode::Override,
                };
                let mut ch_map = HashMap::new();
                ch_map.insert(tr.channel.clone(), val);
                let mut bone_rot_offsets = HashMap::new();
                if let Some(binding) = ctx.registry.custom_bone_binding(&tr.channel) {
                    let rad = val.to_radians();
                    let q = match binding.axis.trim().to_ascii_lowercase().as_str() {
                        "pitch" | "x" => Quat::from_rotation_x(rad),
                        "roll" | "z" => Quat::from_rotation_z(rad),
                        _ => Quat::from_rotation_y(rad),
                    };
                    bone_rot_offsets.insert(binding.bone.clone(), q);
                }
                layers.push(MotionLayer {
                    id: format!("{}_ch_{ci}", a.id),
                    stage: LayerStage::Overlay,
                    priority: ci as i32,
                    weight: tr.weight,
                    blend_mode: bm,
                    channels: ch_map,
                    bone_rot_offsets,
                    ..Default::default()
                });
            }

            let eval_pose = evaluate_character_layer_stack(&layers);
            entities.insert(
                a.id.clone(),
                json!({
                    "preset": a.preset,
                    "rootPos": eval_pose.root.pos.to_array(),
                    "rootYawRad": eval_pose.root.yaw_rad,
                    "channels": eval_pose.channels,
                    "boneRotOffsets": eval_pose.bone_rot_offsets.iter().map(|(k, q)| (k.clone(), q.to_array())).collect::<HashMap<String, [f32; 4]>>(),
                    "activeLayers": eval_pose.active_layers,
                    "activeActions": active_actions,
                }),
            );
        }
        Ok(DomainFrameOutput {
            domain: self.domain(),
            entities,
        })
    }
}

/// Unified evaluator for 2D/HTML/SVG/Text/Shape/Effects emitting `window.AM`-compatible properties.
pub struct Motion2dDomainEvaluator {
    dom: UniversalDomain,
}

impl Motion2dDomainEvaluator {
    pub fn new(dom: UniversalDomain) -> Self {
        Self { dom }
    }
}

impl DomainEvaluator for Motion2dDomainEvaluator {
    fn domain(&self) -> UniversalDomain {
        self.dom
    }

    fn evaluate(&self, ctx: &DomainEvalContext<'_>) -> Result<DomainFrameOutput, String> {
        let mut entities = BTreeMap::new();
        for o in &ctx.doc.objects {
            if o.domain != self.dom {
                continue;
            }
            let get_ch = |name: &str, fallback: f32| {
                ctx.sampled_channels
                    .get(&(o.id.clone(), name.to_string()))
                    .copied()
                    .unwrap_or(fallback)
            };
            let mut progress = 0.0f32;
            let mut active_action: Option<String> = None;
            let mut active_weight = -1.0f32;
            let mut active_items: Vec<String> = Vec::new();
            for item in &ctx.doc.timeline {
                if item.target_id == o.id
                    && (item.domain == self.dom || item.domain == UniversalDomain::Effects)
                    && ctx.t >= item.t[0]
                    && ctx.t <= item.t[1]
                {
                    let span = (item.t[1] - item.t[0]).max(1e-5);
                    let u = ((ctx.t - item.t[0]) / span).clamp(0.0, 1.0);
                    let p = eval_ease(item.ease.as_deref(), None, u);
                    active_items.push(item.id.clone());
                    // Explicit deterministic conflict resolution: higher weight wins, ties break to later timeline order
                    if item.weight >= active_weight {
                        active_weight = item.weight;
                        progress = p;
                        active_action = item.action.as_ref().map(|a| a.name.clone());
                    }
                }
            }
            let mut resolved_tr = ctx
                .resolved_transforms
                .get(&o.id)
                .map(|r| r.world)
                .unwrap_or_default();
            let mut x = get_ch("x", resolved_tr.pos.x);
            let mut y = get_ch("y", resolved_tr.pos.y);
            if o.domain == UniversalDomain::Html2d
                || o.domain == UniversalDomain::Text
                || o.domain == UniversalDomain::Svg
                || o.domain == UniversalDomain::Shape
            {
                // Allow AttachmentGraph world offsets to drive 2D entities when not overridden by x/y channels
                if !ctx
                    .sampled_channels
                    .contains_key(&(o.id.clone(), "x".to_string()))
                {
                    x = resolved_tr.pos.x;
                }
                if !ctx
                    .sampled_channels
                    .contains_key(&(o.id.clone(), "y".to_string()))
                {
                    y = resolved_tr.pos.y;
                }
                resolved_tr.pos.x = x;
                resolved_tr.pos.y = y;
            }
            entities.insert(
                o.id.clone(),
                json!({
                    "kind": o.kind,
                    "x": x,
                    "y": y,
                    "pos": resolved_tr.pos.to_array(),
                    "scale": get_ch("scale", 1.0),
                    "rotationDeg": get_ch("rotationDeg", 0.0),
                    "opacity": get_ch("opacity", 1.0),
                    "blurPx": get_ch("blurPx", 0.0),
                    "glowIntensity": get_ch("glowIntensity", 0.0),
                    "drawProgress": get_ch("svg.drawProgress", 1.0),
                    "trackingPx": get_ch("text.trackingPx", 0.0),
                    "cornerRadius": get_ch("shape.cornerRadius", 0.0),
                    "progress": progress,
                    "activeAction": active_action,
                    "activeTimelineItems": active_items,
                }),
            );
        }
        Ok(DomainFrameOutput {
            domain: self.dom,
            entities,
        })
    }
}

pub struct UniversalMotionRuntime {
    pub registry: ChannelRegistry,
    evaluators: HashMap<UniversalDomain, Box<dyn DomainEvaluator>>,
}

impl Default for UniversalMotionRuntime {
    fn default() -> Self {
        Self::with_builtin_evaluators()
    }
}

impl UniversalMotionRuntime {
    pub fn with_builtin_evaluators() -> Self {
        let mut rt = Self {
            registry: ChannelRegistry::with_builtin_domains(),
            evaluators: HashMap::new(),
        };
        rt.register_evaluator(Box::new(ObjectDomainEvaluator));
        rt.register_evaluator(Box::new(CameraDomainEvaluator));
        rt.register_evaluator(Box::new(RigDomainEvaluator));
        for d in [
            UniversalDomain::Html2d,
            UniversalDomain::Svg,
            UniversalDomain::Text,
            UniversalDomain::Shape,
            UniversalDomain::Effects,
        ] {
            rt.register_evaluator(Box::new(Motion2dDomainEvaluator::new(d)));
        }
        rt
    }

    pub fn register_evaluator(&mut self, eval: Box<dyn DomainEvaluator>) {
        self.evaluators.insert(eval.domain(), eval);
    }

    /// Evaluates one synchronized multi-domain frame at `t_sec`.
    pub fn evaluate_frame(
        &self,
        doc: &UniversalMotionDoc,
        t_sec: f32,
    ) -> Result<UniversalFrameSnapshot, String> {
        let mut cache = EffectPrefixCache::default();
        self.evaluate_frame_with_cache(doc, t_sec, &mut cache)
    }

    /// Evaluates one synchronized multi-domain frame with 3-phase composable effects
    /// (`MovePivot`, `HoldEnd`, `ClipToPrevious`, `Deferred`) and prefix-checkpointed LRU caching.
    pub fn evaluate_frame_with_cache(
        &self,
        doc: &UniversalMotionDoc,
        t_sec: f32,
        cache: &mut EffectPrefixCache,
    ) -> Result<UniversalFrameSnapshot, String> {
        validate_universal_motion_doc_with_registry(doc, &self.registry)?;
        let mut active_reg = ChannelRegistry::with_builtin_domains();
        for cid in self.registry.all_ids() {
            if active_reg.get(cid).is_none() {
                if let Some(meta) = self.registry.get(cid) {
                    let _ = active_reg.register_channel(meta.clone());
                }
            }
        }
        for cb in &doc.custom_channels {
            active_reg.register_custom_bone_channel(cb.clone())?;
        }
        let active_ch_ids: Vec<String> = doc.channels.iter().map(|c| c.channel.clone()).collect();
        let _ = active_reg.topological_order_for(&active_ch_ids)?;

        let t = sample_time_clamped(t_sec, doc.duration);

        // 1. Sample all channels deterministically through unified registry & interpolator
        let mut sampled_channels: HashMap<(String, String), f32> = HashMap::new();
        for tr in &doc.channels {
            let keys: Vec<ScalarKeyframe> = tr
                .keys
                .iter()
                .map(|k| ScalarKeyframe {
                    t: k.t,
                    value: k.value,
                    ease: k.ease.clone(),
                    bezier: k.bezier,
                    handle_left: k.handle_left,
                    handle_right: k.handle_right,
                    handle_type: k.handle_type,
                    interpolation: k.interpolation,
                    easing_dir: k.easing_dir,
                    back_overshoot: k.back_overshoot,
                    elastic_amplitude: k.elastic_amplitude,
                    elastic_period: k.elastic_period,
                    keyframe_type: k.keyframe_type,
                    ..Default::default()
                })
                .collect();
            let norm_keys = normalize_keyframes(keys)?;
            let meta_opt = active_reg.get(&tr.channel);
            let def_v = meta_opt.map(|m| m.default).unwrap_or(0.0);
            let raw = if let Some(m) = meta_opt {
                if m.wrap {
                    interpolate_keyframes_wrapped_scalar(&norm_keys, t, def_v, m.min, m.max)
                } else {
                    interpolate_keyframes_scalar(&norm_keys, t, def_v)
                }
            } else {
                interpolate_keyframes_scalar(&norm_keys, t, def_v)
            };
            let clamped = active_reg.evaluate(&tr.channel, raw).unwrap_or(raw);
            sampled_channels.insert((tr.target_id.clone(), tr.channel.clone()), clamped);
        }

        // 2. Build unified time-varying local transforms, attachment DAG, and semantic interaction events
        let mut entity_ids: Vec<String> =
            Vec::with_capacity(doc.actors.len() + doc.objects.len() + doc.cameras.len());
        let mut custom_anchors = HashMap::new();
        let mut half_extents = HashMap::new();
        let mut graph = AttachmentGraph::default();
        for a in &doc.actors {
            entity_ids.push(a.id.clone());
            if let Some(bones_val) = a.metadata.get("anchors").and_then(Value::as_object) {
                let mut a_map = HashMap::new();
                for (k, v) in bones_val {
                    if let Some(arr) = v.as_array() {
                        if arr.len() == 3 {
                            a_map.insert(
                                k.clone(),
                                [
                                    arr[0].as_f64().unwrap_or(0.0) as f32,
                                    arr[1].as_f64().unwrap_or(0.0) as f32,
                                    arr[2].as_f64().unwrap_or(0.0) as f32,
                                ],
                            );
                        }
                    }
                }
                if !a_map.is_empty() {
                    custom_anchors.insert(a.id.clone(), a_map);
                }
            }
        }
        for o in &doc.objects {
            entity_ids.push(o.id.clone());
            if !o.anchors.is_empty() {
                custom_anchors.insert(o.id.clone(), o.anchors.clone());
            }
            if let Some(arr) = o.metadata.get("halfExtents").and_then(Value::as_array) {
                if arr.len() == 3 {
                    half_extents.insert(
                        o.id.clone(),
                        Vec3::new(
                            arr[0].as_f64().unwrap_or(0.1) as f32,
                            arr[1].as_f64().unwrap_or(0.1) as f32,
                            arr[2].as_f64().unwrap_or(0.1) as f32,
                        ),
                    );
                }
            }
            if let Some(att) = &o.attach {
                graph.add_edge(AttachmentEdge {
                    child_id: o.id.clone(),
                    parent_id: att.parent_id.clone(),
                    anchor: att.anchor.clone(),
                    offset: Vec3::from_array(att.offset),
                    from_t: att.from_t,
                    to_t: att.to_t,
                });
            }
        }
        for c in &doc.cameras {
            entity_ids.push(c.id.clone());
        }

        let sample_entity_local = |id: &str, tau: f32| -> Transform3D {
            let mut tr = if let Some(a) = doc.actors.iter().find(|x| x.id == id) {
                transform_from_spec(&a.transform)
            } else if let Some(o) = doc.objects.iter().find(|x| x.id == id) {
                let mut t3 = transform_from_spec(&o.transform);
                if (tau - t).abs() <= 1e-4 {
                    if let Some(&px) = sampled_channels.get(&(o.id.clone(), "object.posX".into())) {
                        t3.pos.x = px;
                    }
                    if let Some(&py) = sampled_channels.get(&(o.id.clone(), "object.posY".into())) {
                        t3.pos.y = py;
                    }
                    if let Some(&pz) = sampled_channels.get(&(o.id.clone(), "object.posZ".into())) {
                        t3.pos.z = pz;
                    }
                }
                t3
            } else if let Some(c) = doc.cameras.iter().find(|x| x.id == id) {
                transform_from_spec(&c.transform)
            } else {
                Transform3D::default()
            };

            // Evaluate chronological timeline transform / pathPoints up to `tau`
            let mut items: Vec<_> = doc
                .timeline
                .iter()
                .filter(|it| it.target_id == id)
                .collect();
            items.sort_by(|a, b| a.t[0].total_cmp(&b.t[0]));
            for it in items {
                let is_move_item = it.transform.is_some() || !it.path_points.is_empty();
                let is_place_or_push = it.action.as_ref().is_some_and(|a| {
                    matches!(
                        a.name.trim().to_ascii_lowercase().as_str(),
                        "place" | "push" | "grab" | "release" | "attach" | "detach"
                    )
                });
                if !is_move_item || is_place_or_push {
                    continue;
                }
                if tau < it.t[0] {
                    break;
                }
                let end_pos = it
                    .transform
                    .as_ref()
                    .and_then(|x| x.pos)
                    .or_else(|| it.path_points.last().copied())
                    .map(Vec3::from_array)
                    .unwrap_or(tr.pos);
                let span = (it.t[1] - it.t[0]).max(1e-5);
                let u = ((tau - it.t[0]) / span).clamp(0.0, 1.0);
                let w = eval_ease(it.ease.as_deref(), None, u);
                if !it.path_points.is_empty() {
                    let s = sample_arc_length_path(tr.pos, &it.path_points, end_pos, w);
                    tr.pos = s.pos;
                    let yaw_deg = tangent_to_yaw_deg(
                        s.tangent,
                        tr.rot.to_euler(EulerRot::YXZ).0.to_degrees(),
                    );
                    tr.rot = Quat::from_rotation_y(yaw_deg.to_radians());
                } else if let Some(tf) = &it.transform {
                    if tf.pos.is_some() {
                        tr.pos = tr.pos.lerp(end_pos, w);
                    }
                }
            }
            tr
        };

        let mut interactions = Vec::new();
        for item in &doc.timeline {
            if let Some(act) = &item.action {
                let kind_opt = match act.name.trim().to_ascii_lowercase().as_str() {
                    "grab" => Some(InteractionActionKind::Grab),
                    "release" => Some(InteractionActionKind::Release),
                    "attach" => Some(InteractionActionKind::Attach),
                    "detach" => Some(InteractionActionKind::Detach),
                    "push" => Some(InteractionActionKind::Push),
                    "place" => Some(InteractionActionKind::Place),
                    _ => None,
                };
                if let (Some(kind), Some(tgt)) = (kind_opt, &act.target) {
                    let hand_bone = act
                        .params
                        .get("handBone")
                        .or_else(|| act.params.get("hand_bone"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let push_delta = act
                        .params
                        .get("pushDelta")
                        .or_else(|| act.params.get("push_delta"))
                        .and_then(Value::as_array)
                        .and_then(|arr| {
                            if arr.len() == 3 {
                                Some([
                                    arr[0].as_f64()? as f32,
                                    arr[1].as_f64()? as f32,
                                    arr[2].as_f64()? as f32,
                                ])
                            } else {
                                None
                            }
                        })
                        .or_else(|| {
                            if kind == InteractionActionKind::Push {
                                item.transform.as_ref().and_then(|tr| tr.pos)
                            } else {
                                None
                            }
                        });
                    interactions.push(InteractionEvent {
                        id: item.id.clone(),
                        actor_id: item.target_id.clone(),
                        object_id: tgt.id.clone(),
                        action: kind,
                        anchor: tgt.anchor.clone(),
                        hand_bone,
                        from_t: item.t[0],
                        to_t: Some(item.t[1]),
                        target_pos: if kind == InteractionActionKind::Push {
                            None
                        } else {
                            item.transform.as_ref().and_then(|tr| tr.pos)
                        },
                        push_delta,
                    });
                }
            }
        }

        let resolved_transforms = graph.resolve_world_transforms_with_sampler(
            &entity_ids,
            &sample_entity_local,
            &custom_anchors,
            &half_extents,
            &interactions,
            t,
        )?;

        // 3. Evaluate domains in deterministic dependency schedule order (Rig -> Object -> Camera -> 2D/Effects)
        let schedule_order = [
            UniversalDomain::Rig,
            UniversalDomain::Object,
            UniversalDomain::Camera,
            UniversalDomain::Html2d,
            UniversalDomain::Svg,
            UniversalDomain::Text,
            UniversalDomain::Shape,
            UniversalDomain::Effects,
        ];
        let ctx = DomainEvalContext {
            t,
            doc,
            registry: &active_reg,
            resolved_transforms: &resolved_transforms,
            sampled_channels: &sampled_channels,
        };
        let mut domains = BTreeMap::new();
        for dom in schedule_order {
            if let Some(ev) = self.evaluators.get(&dom) {
                domains.insert(dom, ev.evaluate(&ctx)?);
            }
        }

        // 4. Evaluate composable effect stacks on objects + timeline items with real prefix-cache lookup & store
        let mut deferred_passes = Vec::new();
        let gen_id = cache.generation();
        for o in &doc.objects {
            let mut combined: Vec<EffectSpec> = o.effects.clone();
            for item in &doc.timeline {
                if item.target_id == o.id && t >= item.t[0] && t <= item.t[1] {
                    combined.extend(item.effects.clone());
                }
            }
            if combined.is_empty() {
                continue;
            }
            let mut hashes = hash_effects_prefix(&combined);
            let t_salt = ((t * 1000.0).round() as i64 as u64).wrapping_mul(0x9e3779b97f4a7c15);
            for h in &mut hashes {
                *h ^= t_salt;
            }
            let eval = if !combined.is_empty()
                && EffectPrefixCache::is_checkpoint_eligible(&combined)
            {
                if let Some((_ci, cached_bytes)) =
                    cache.resume_from(&o.id, combined.len(), &hashes, &combined)
                {
                    if let Ok(prev) = serde_json::from_slice::<EffectStackEvaluation>(&cached_bytes)
                    {
                        prev
                    } else {
                        evaluate_effect_stack(&o.id, &combined, t)
                    }
                } else {
                    evaluate_effect_stack(&o.id, &combined, t)
                }
            } else {
                evaluate_effect_stack(&o.id, &combined, t)
            };

            deferred_passes.extend(eval.deferred_passes.clone());
            if eval.checkpoint_eligible {
                for ci in 0..combined.len().saturating_sub(1) {
                    if EffectPrefixCache::is_safe_checkpoint(&combined, ci) {
                        let key = PrefixCacheKey {
                            target_id: o.id.clone(),
                            checkpoint_idx: ci,
                            prefix_hash: hashes[ci],
                        };
                        if let Ok(bytes) = serde_json::to_vec(&eval) {
                            let _ = cache.put(gen_id, key, bytes);
                        }
                    }
                }
            }
            if let Some(dom_out) = domains.get_mut(&o.domain) {
                if let Some(obj_val) = dom_out.entities.get_mut(&o.id) {
                    let visual_effects =
                        crate::core::visual_effects::evaluate_visual_effects(&combined, t);
                    crate::core::visual_effects::apply_transform_effects(obj_val, &visual_effects);
                    if let Some(map) = obj_val.as_object_mut() {
                        map.insert("effectMoves".into(), json!(eval.moves));
                        map.insert("effectSteps".into(), json!(eval.steps));
                        map.insert("visualEffects".into(), json!(visual_effects));
                    }
                }
            }
        }

        Ok(UniversalFrameSnapshot {
            t,
            domains,
            deferred_passes,
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contract::migrate_universal_motion_json;

    #[test]
    fn multi_domain_json_drives_rig_object_camera_text_shape_and_effects_in_one_timeline() {
        let raw = json!({
            "schema": "aetheria.universal-motion/v1",
            "schemaVersion": 1,
            "duration": 3.0,
            "fps": 30,
            "actors": [
                { "id": "hero", "domain": "rig", "preset": "aria", "transform": { "pos": [0.0, 0.0, 0.5] } }
            ],
            "objects": [
                { "id": "cup", "domain": "object", "kind": "prop", "transform": { "pos": [0.2, 0.9, 0.5] } },
                { "id": "headline", "domain": "text", "kind": "title" },
                { "id": "badge", "domain": "shape", "kind": "pill" },
                { "id": "glow_fx", "domain": "effects", "kind": "blur" }
            ],
            "cameras": [
                { "id": "main_cam", "mode": "track", "target": "hero", "fov": 36.0 }
            ],
            "timeline": [
                { "id": "t_walk", "t": [0.0, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "walk" } },
                { "id": "t_grab", "t": [1.0, 2.5], "targetId": "hero", "domain": "rig", "action": { "name": "grab", "target": { "id": "cup" } } },
                { "id": "t_title", "t": [0.0, 1.5], "targetId": "headline", "domain": "text", "ease": "in_out_cubic", "action": { "name": "enter" } }
            ],
            "channels": [
                { "targetId": "hero", "channel": "headYaw", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 1.5, "value": 30.0 }] },
                { "targetId": "headline", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 1.0, "value": 1.0 }] },
                { "targetId": "badge", "channel": "scale", "keys": [{ "t": 0.0, "value": 0.5 }, { "t": 1.0, "value": 1.2 }] },
                { "targetId": "glow_fx", "channel": "blurPx", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 1.5, "value": 8.0 }] },
                { "targetId": "main_cam", "channel": "camera.fov", "keys": [{ "t": 0.0, "value": 36.0 }, { "t": 1.5, "value": 42.0 }] }
            ]
        });

        let doc = migrate_universal_motion_json(raw).expect("valid multi-domain doc");
        let rt = UniversalMotionRuntime::with_builtin_evaluators();
        let f1 = rt.evaluate_frame(&doc, 1.5).expect("eval frame");
        let f2 = rt
            .evaluate_frame(&doc, 1.5)
            .expect("eval frame deterministic");
        assert_eq!(
            serde_json::to_string(&f1).unwrap(),
            serde_json::to_string(&f2).unwrap()
        );

        assert_eq!(
            f1.domains[&UniversalDomain::Rig].entities["hero"]["channels"]["headYaw"],
            json!(30.0)
        );
        assert_eq!(
            f1.domains[&UniversalDomain::Object].entities["cup"]["attachedTo"],
            json!("hero")
        );
        assert_eq!(
            f1.domains[&UniversalDomain::Camera].entities["main_cam"]["fov"],
            json!(42.0)
        );
        assert_eq!(
            f1.domains[&UniversalDomain::Text].entities["headline"]["opacity"],
            json!(1.0)
        );
        assert!(
            (f1.domains[&UniversalDomain::Shape].entities["badge"]["scale"]
                .as_f64()
                .unwrap()
                - 1.2)
                .abs()
                < 1e-4
        );
        assert_eq!(
            f1.domains[&UniversalDomain::Effects].entities["glow_fx"]["blurPx"],
            json!(8.0)
        );
    }
}
