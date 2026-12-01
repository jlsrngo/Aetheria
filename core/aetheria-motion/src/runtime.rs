//! Fase 3F — Cross-Domain `UniversalMotionRuntime` & `DomainEvaluator` trait.
//!
//! Orchestrates Parse -> Validate -> Sample Channels -> Resolve AttachmentGraph -> Schedule
//! domain evaluators (`Object -> Camera -> Rig -> Html2d -> Svg -> Text -> Shape -> Effects`)
//! so one Universal Motion JSON controls every animation domain in one synchronized timeline.

use crate::contract::{
    validate_universal_motion_doc, TransformSpec, UniversalDomain, UniversalMotionDoc,
};
use crate::effects::{
    evaluate_effect_stack, hash_effects_prefix, DeferredPassSpec, EffectPrefixCache, EffectSpec,
    PrefixCacheKey,
};
use crate::interaction::{
    AttachmentEdge, AttachmentGraph, InteractionActionKind, InteractionEvent,
    ResolvedWorldTransform,
};
use crate::interpolation::{
    eval_ease, interpolate_keyframes_scalar, normalize_keyframes, sample_time_clamped,
    ScalarKeyframe, Transform3D,
};
use crate::overlay::{evaluate_character_layer_stack, BlendMode, LayerStage, MotionLayer, RootMotionState};
use crate::registry::ChannelRegistry;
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
            let rot = tr.map(|r| r.world.rot.to_array()).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let attached_to = tr.and_then(|r| r.attached_to.clone());
            entities.insert(
                o.id.clone(),
                json!({ "kind": o.kind, "pos": pos, "rotQuat": rot, "attachedTo": attached_to }),
            );
        }
        Ok(DomainFrameOutput { domain: self.domain(), entities })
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
        Ok(DomainFrameOutput { domain: self.domain(), entities })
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
            let base_tr = ctx.resolved_transforms.get(&a.id).map(|r| r.world).unwrap_or_default();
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
            for item in &ctx.doc.timeline {
                if item.target_id == a.id && item.domain == UniversalDomain::Rig && ctx.t >= item.t[0] && ctx.t <= item.t[1] {
                    if let Some(act) = &item.action {
                        active_actions.push(act.name.clone());
                    }
                }
            }
            let mut ch_map = HashMap::new();
            for ((tid, ch), &v) in ctx.sampled_channels {
                if tid == &a.id {
                    ch_map.insert(ch.clone(), v);
                }
            }
            if !ch_map.is_empty() {
                layers.push(MotionLayer {
                    id: format!("{}_channels", a.id),
                    stage: LayerStage::Overlay,
                    weight: 1.0,
                    blend_mode: BlendMode::Override,
                    channels: ch_map,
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
                    "activeActions": active_actions,
                }),
            );
        }
        Ok(DomainFrameOutput { domain: self.domain(), entities })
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
            for item in &ctx.doc.timeline {
                if item.target_id == o.id && item.domain == self.dom && ctx.t >= item.t[0] && ctx.t <= item.t[1] {
                    let span = (item.t[1] - item.t[0]).max(1e-5);
                    progress = eval_ease(item.ease.as_deref(), None, ((ctx.t - item.t[0]) / span).clamp(0.0, 1.0));
                    active_action = item.action.as_ref().map(|a| a.name.clone());
                }
            }
            entities.insert(
                o.id.clone(),
                json!({
                    "kind": o.kind,
                    "x": get_ch("x", 0.0),
                    "y": get_ch("y", 0.0),
                    "scale": get_ch("scale", 1.0),
                    "rotationDeg": get_ch("rotationDeg", 0.0),
                    "opacity": get_ch("opacity", 1.0),
                    "blurPx": get_ch("blurPx", 0.0),
                    "progress": progress,
                    "activeAction": active_action,
                }),
            );
        }
        Ok(DomainFrameOutput { domain: self.dom, entities })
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
        validate_universal_motion_doc(doc)?;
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
                })
                .collect();
            let norm_keys = normalize_keyframes(keys)?;
            let def_v = self.registry.get(&tr.channel).map(|m| m.default).unwrap_or(0.0);
            let raw = interpolate_keyframes_scalar(&norm_keys, t, def_v);
            let clamped = self
                .registry
                .evaluate(&tr.channel, raw)
                .unwrap_or(raw);
            sampled_channels.insert((tr.target_id.clone(), tr.channel.clone()), clamped);
        }

        // 2. Build unified local transforms, attachment DAG, and semantic interaction events
        let mut local_transforms = HashMap::new();
        let mut custom_anchors = HashMap::new();
        let mut graph = AttachmentGraph::default();
        for a in &doc.actors {
            local_transforms.insert(a.id.clone(), transform_from_spec(&a.transform));
        }
        for o in &doc.objects {
            let mut tr = transform_from_spec(&o.transform);
            if let Some(&px) = sampled_channels.get(&(o.id.clone(), "object.posX".into())) { tr.pos.x = px; }
            if let Some(&py) = sampled_channels.get(&(o.id.clone(), "object.posY".into())) { tr.pos.y = py; }
            if let Some(&pz) = sampled_channels.get(&(o.id.clone(), "object.posZ".into())) { tr.pos.z = pz; }
            local_transforms.insert(o.id.clone(), tr);
            if !o.anchors.is_empty() {
                custom_anchors.insert(o.id.clone(), o.anchors.clone());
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
            local_transforms.insert(c.id.clone(), transform_from_spec(&c.transform));
        }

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
                    interactions.push(InteractionEvent {
                        id: item.id.clone(),
                        actor_id: item.target_id.clone(),
                        object_id: tgt.id.clone(),
                        action: kind,
                        anchor: tgt.anchor.clone(),
                        hand_bone: None,
                        from_t: item.t[0],
                        to_t: Some(item.t[1]),
                        target_pos: item.transform.as_ref().and_then(|tr| tr.pos),
                        push_delta: None,
                    });
                }
            }
        }

        let resolved_transforms = graph.resolve_world_transforms(
            &local_transforms,
            &custom_anchors,
            &HashMap::new(),
            &interactions,
            t,
        )?;

        // 3. Evaluate domains in deterministic dependency schedule order
        let schedule_order = [
            UniversalDomain::Object,
            UniversalDomain::Camera,
            UniversalDomain::Rig,
            UniversalDomain::Html2d,
            UniversalDomain::Svg,
            UniversalDomain::Text,
            UniversalDomain::Shape,
            UniversalDomain::Effects,
        ];
        let ctx = DomainEvalContext {
            t,
            doc,
            registry: &self.registry,
            resolved_transforms: &resolved_transforms,
            sampled_channels: &sampled_channels,
        };
        let mut domains = BTreeMap::new();
        for dom in schedule_order {
            if let Some(ev) = self.evaluators.get(&dom) {
                domains.insert(dom, ev.evaluate(&ctx)?);
            }
        }

        // 4. Evaluate composable effect stacks on objects + timeline items and record prefix checkpoints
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
            let eval = evaluate_effect_stack(&o.id, &combined, t);
            deferred_passes.extend(eval.deferred_passes.clone());
            if eval.checkpoint_eligible {
                let hashes = hash_effects_prefix(&combined);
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
                    if let Some(map) = obj_val.as_object_mut() {
                        map.insert("effectMoves".into(), json!(eval.moves));
                        map.insert("effectSteps".into(), json!(eval.steps));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::migrate_universal_motion_json;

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
        let f2 = rt.evaluate_frame(&doc, 1.5).expect("eval frame deterministic");
        assert_eq!(serde_json::to_string(&f1).unwrap(), serde_json::to_string(&f2).unwrap());

        assert_eq!(f1.domains[&UniversalDomain::Rig].entities["hero"]["channels"]["headYaw"], json!(30.0));
        assert_eq!(f1.domains[&UniversalDomain::Object].entities["cup"]["attachedTo"], json!("hero"));
        assert_eq!(f1.domains[&UniversalDomain::Camera].entities["main_cam"]["fov"], json!(42.0));
        assert_eq!(f1.domains[&UniversalDomain::Text].entities["headline"]["opacity"], json!(1.0));
        assert!((f1.domains[&UniversalDomain::Shape].entities["badge"]["scale"].as_f64().unwrap() - 1.2).abs() < 1e-4);
        assert_eq!(f1.domains[&UniversalDomain::Effects].entities["glow_fx"]["blurPx"], json!(8.0));
    }
}
