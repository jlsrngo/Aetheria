//! Fase 2E — Unified Object Interaction, Semantic Anchors & Attachment Dependency Graph.
//!
//! Computes a single `ResolvedWorldTransform` per entity (shared by renderer, camera,
//! `focusTarget`, and `reachTarget`), resolves semantic anchors (`center`, `top`, `bottom`,
//! `handle`, custom), supports `grab`/`release`/`attach`/`detach`/`push`/`place`, and rejects
//! cyclic attachment graphs with `[PERIKSA]`.

use crate::interpolation::Transform3D;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorKind {
    Center,
    Top,
    Bottom,
    Handle,
    Custom(String),
}

impl AnchorKind {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or("center")
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "center" => Self::Center,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "handle" => Self::Handle,
            other => Self::Custom(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionActionKind {
    Grab,
    Release,
    Attach,
    Detach,
    Push,
    Place,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionEvent {
    pub id: String,
    pub actor_id: String,
    pub object_id: String,
    pub action: InteractionActionKind,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub hand_bone: Option<String>,
    pub from_t: f32,
    #[serde(default)]
    pub to_t: Option<f32>,
    #[serde(default)]
    pub target_pos: Option<[f32; 3]>,
    #[serde(default)]
    pub push_delta: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentEdge {
    pub child_id: String,
    pub parent_id: String,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub offset: Vec3,
    #[serde(default)]
    pub from_t: Option<f32>,
    #[serde(default)]
    pub to_t: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct ResolvedWorldTransform {
    pub entity_id: String,
    pub world: Transform3D,
    pub anchors_world: HashMap<String, Vec3>,
    pub attached_to: Option<String>,
}

impl ResolvedWorldTransform {
    pub fn anchor_world_pos(&self, name: Option<&str>) -> Vec3 {
        let key = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("center");
        self.anchors_world
            .get(key)
            .copied()
            .unwrap_or(self.world.pos)
    }
}

pub fn resolve_local_anchor(
    kind: &AnchorKind,
    custom_anchors: &HashMap<String, [f32; 3]>,
    half_extents: Vec3,
) -> Vec3 {
    match kind {
        AnchorKind::Center => Vec3::ZERO,
        AnchorKind::Top => Vec3::new(0.0, half_extents.y, 0.0),
        AnchorKind::Bottom => Vec3::new(0.0, -half_extents.y, 0.0),
        AnchorKind::Handle => custom_anchors
            .get("handle")
            .copied()
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(0.0, half_extents.y * 0.5, 0.0)),
        AnchorKind::Custom(name) => custom_anchors
            .get(name)
            .copied()
            .map(Vec3::from_array)
            .unwrap_or(Vec3::ZERO),
    }
}

#[derive(Debug, Clone, Default)]
pub struct AttachmentGraph {
    pub edges: Vec<AttachmentEdge>,
}

impl AttachmentGraph {
    pub fn add_edge(&mut self, edge: AttachmentEdge) {
        self.edges.push(edge);
    }

    /// Validates that attachment links form a DAG (zero cycles) and returns topological evaluation order.
    pub fn validate_acyclic(&self, all_entities: &[String]) -> Result<Vec<String>, String> {
        let mut parents_of: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &self.edges {
            if e.child_id == e.parent_id {
                return Err(format!(
                    "[PERIKSA] Siklus attachment mandiri pada '{}'",
                    e.child_id
                ));
            }
            let list = parents_of.entry(e.child_id.as_str()).or_default();
            if !list.contains(&e.parent_id.as_str()) {
                list.push(e.parent_id.as_str());
            }
        }

        let mut visiting: HashSet<&str> = HashSet::new();
        let mut visited: HashSet<&str> = HashSet::new();
        let mut order: Vec<String> = Vec::with_capacity(all_entities.len());

        fn visit<'a>(
            node: &'a str,
            parents_of: &HashMap<&'a str, Vec<&'a str>>,
            visiting: &mut HashSet<&'a str>,
            visited: &mut HashSet<&'a str>,
            order: &mut Vec<String>,
        ) -> Result<(), String> {
            if visited.contains(node) {
                return Ok(());
            }
            if !visiting.insert(node) {
                return Err(format!(
                    "[PERIKSA] Siklus attachment terdeteksi melibatkan '{}'",
                    node
                ));
            }
            if let Some(parents) = parents_of.get(node) {
                for &parent in parents {
                    visit(parent, parents_of, visiting, visited, order)?;
                }
            }
            visiting.remove(node);
            visited.insert(node);
            order.push(node.to_string());
            Ok(())
        }

        for id in all_entities {
            visit(
                id.as_str(),
                &parents_of,
                &mut visiting,
                &mut visited,
                &mut order,
            )?;
        }
        Ok(order)
    }

    /// Resolves unified world transforms + semantic anchors for all entities at time `t`
    /// using static `local_transforms`.
    pub fn resolve_world_transforms(
        &self,
        local_transforms: &HashMap<String, Transform3D>,
        custom_anchors: &HashMap<String, HashMap<String, [f32; 3]>>,
        half_extents: &HashMap<String, Vec3>,
        interactions: &[InteractionEvent],
        t: f32,
    ) -> Result<HashMap<String, ResolvedWorldTransform>, String> {
        let mut entity_ids: Vec<String> = local_transforms.keys().cloned().collect();
        entity_ids.sort();
        self.resolve_world_transforms_with_sampler(
            &entity_ids,
            &|id, _| local_transforms.get(id).copied().unwrap_or_default(),
            custom_anchors,
            half_extents,
            interactions,
            t,
        )
    }

    /// Resolves unified world transforms + semantic anchors using a dynamic per-time sampler `sample_local(id, t)`,
    /// guaranteeing carried objects align by semantic anchor (`handle`) and remain at their carried end pose on `Release`.
    pub fn resolve_world_transforms_with_sampler<F>(
        &self,
        entity_ids: &[String],
        sample_local: &F,
        custom_anchors: &HashMap<String, HashMap<String, [f32; 3]>>,
        half_extents: &HashMap<String, Vec3>,
        interactions: &[InteractionEvent],
        t: f32,
    ) -> Result<HashMap<String, ResolvedWorldTransform>, String>
    where
        F: Fn(&str, f32) -> Transform3D,
    {
        self.resolve_world_transforms_inner(
            entity_ids,
            sample_local,
            custom_anchors,
            half_extents,
            interactions,
            t,
            0,
        )
    }

    fn resolve_world_transforms_inner<F>(
        &self,
        entity_ids: &[String],
        sample_local: &F,
        custom_anchors: &HashMap<String, HashMap<String, [f32; 3]>>,
        half_extents: &HashMap<String, Vec3>,
        interactions: &[InteractionEvent],
        t: f32,
        depth: u8,
    ) -> Result<HashMap<String, ResolvedWorldTransform>, String>
    where
        F: Fn(&str, f32) -> Transform3D,
    {
        let mut sorted_ids = entity_ids.to_vec();
        sorted_ids.sort();
        let mut eff_graph = self.clone();
        for ev in interactions {
            if matches!(
                ev.action,
                InteractionActionKind::Grab | InteractionActionKind::Attach
            ) && t >= ev.from_t
                && ev.to_t.is_none_or(|to| t <= to)
            {
                eff_graph.add_edge(AttachmentEdge {
                    child_id: ev.object_id.clone(),
                    parent_id: ev.actor_id.clone(),
                    anchor: ev.hand_bone.clone(),
                    offset: Vec3::ZERO,
                    from_t: Some(ev.from_t),
                    to_t: ev.to_t,
                });
            }
        }
        let order = eff_graph.validate_acyclic(&sorted_ids)?;

        let mut resolved: HashMap<String, ResolvedWorldTransform> =
            HashMap::with_capacity(order.len());
        let empty_map = HashMap::new();

        for id in &order {
            let mut tr = sample_local(id, t);
            let mut attached_to: Option<String> = None;
            let obj_c_anchors = custom_anchors.get(id).unwrap_or(&empty_map);
            let obj_ext = half_extents.get(id).copied().unwrap_or(Vec3::splat(0.1));

            // 1. Apply active static attachment edge if within [from_t, to_t], or preserve release end pose if > to_t
            if let Some(edge) = self
                .edges
                .iter()
                .find(|e| e.child_id == *id && e.from_t.is_none_or(|f| t >= f))
            {
                let in_win = edge.to_t.is_none_or(|to| t <= to);
                if in_win {
                    if let Some(parent_res) = resolved.get(&edge.parent_id) {
                        let parent_anchor = parent_res.anchor_world_pos(edge.anchor.as_deref());
                        tr.pos = parent_anchor + parent_res.world.rot * edge.offset;
                        tr.rot = (parent_res.world.rot * tr.rot).normalize();
                        attached_to = Some(edge.parent_id.clone());
                    }
                } else if depth < 2 {
                    if let Some(end_t) = edge.to_t {
                        let snap_end = self.resolve_world_transforms_inner(
                            &sorted_ids,
                            sample_local,
                            custom_anchors,
                            half_extents,
                            interactions,
                            end_t,
                            depth + 1,
                        )?;
                        if let Some(prev_obj) = snap_end.get(id) {
                            tr = prev_obj.world;
                        }
                    }
                }
            }

            // 2. Apply semantic interaction events in chronological order
            let mut evs: Vec<&InteractionEvent> = interactions
                .iter()
                .filter(|ev| ev.object_id == *id && t >= ev.from_t)
                .collect();
            evs.sort_by(|a, b| a.from_t.total_cmp(&b.from_t));

            for ev in evs {
                let in_window = ev.to_t.is_none_or(|to| t <= to);
                let obj_local_anchor = if ev.anchor.is_some() {
                    let kind = AnchorKind::parse(ev.anchor.as_deref());
                    resolve_local_anchor(&kind, obj_c_anchors, obj_ext) * tr.scale
                } else {
                    Vec3::ZERO
                };

                match ev.action {
                    InteractionActionKind::Grab | InteractionActionKind::Attach => {
                        if in_window {
                            if let Some(actor_res) = resolved.get(&ev.actor_id) {
                                let hand_pos = actor_res
                                    .anchor_world_pos(ev.hand_bone.as_deref().or(Some("top")));
                                tr.rot = actor_res.world.rot;
                                tr.pos = hand_pos - tr.rot * obj_local_anchor;
                                attached_to = Some(ev.actor_id.clone());
                            }
                        } else if depth < 2 {
                            // Persist carried world pose after `to_t` so Release/expiry stays at final resting spot
                            if let Some(end_t) = ev.to_t {
                                let snap_end = self.resolve_world_transforms_inner(
                                    &sorted_ids,
                                    sample_local,
                                    custom_anchors,
                                    half_extents,
                                    interactions,
                                    end_t,
                                    depth + 1,
                                )?;
                                if let Some(prev_obj) = snap_end.get(id) {
                                    tr.pos = prev_obj.world.pos;
                                    tr.rot = prev_obj.world.rot;
                                    attached_to = None;
                                }
                            }
                        }
                    }
                    InteractionActionKind::Release | InteractionActionKind::Detach => {
                        attached_to = None;
                        if let Some(tp) = ev.target_pos {
                            tr.pos = Vec3::from_array(tp);
                        }
                    }
                    InteractionActionKind::Place => {
                        attached_to = None;
                        if let Some(tp) = ev.target_pos {
                            tr.pos = Vec3::from_array(tp);
                            tr.rot = Quat::IDENTITY;
                        }
                    }
                    InteractionActionKind::Push => {
                        if let Some(delta) = ev.push_delta {
                            let end_t = ev.to_t.unwrap_or(ev.from_t + 0.5).max(ev.from_t + 1e-4);
                            let u = ((t - ev.from_t) / (end_t - ev.from_t)).clamp(0.0, 1.0);
                            tr.pos += Vec3::from_array(delta) * u;
                        }
                    }
                }
            }

            let mut anchors_world = HashMap::new();
            for (k, kind) in [
                ("center", AnchorKind::Center),
                ("top", AnchorKind::Top),
                ("bottom", AnchorKind::Bottom),
                ("handle", AnchorKind::Handle),
            ] {
                let local_a = resolve_local_anchor(&kind, obj_c_anchors, obj_ext);
                anchors_world.insert(k.to_string(), tr.pos + tr.rot * (local_a * tr.scale));
            }
            for (k, &v) in obj_c_anchors {
                let local_a = Vec3::from_array(v);
                anchors_world.insert(k.clone(), tr.pos + tr.rot * (local_a * tr.scale));
            }

            resolved.insert(
                id.clone(),
                ResolvedWorldTransform {
                    entity_id: id.clone(),
                    world: tr,
                    anchors_world,
                    attached_to,
                },
            );
        }

        Ok(resolved)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffPhase {
    Approach,
    Exchange,
    Settled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartnerHandoffSpec {
    pub id: String,
    pub giver_actor_id: String,
    pub receiver_actor_id: String,
    pub object_id: String,
    pub exchange_t: f32,
    #[serde(default = "default_handoff_window")]
    pub window_sec: f32,
    #[serde(default = "default_max_contact_gap")]
    pub max_contact_gap_m: f32,
}

fn default_handoff_window() -> f32 {
    0.25
}
fn default_max_contact_gap() -> f32 {
    0.18
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartnerHandoffState {
    pub phase: HandoffPhase,
    pub owner_actor_id: String,
    pub contact_gap_m: f32,
    pub within_tolerance: bool,
}

/// Evaluates synchronized two-character prop transfer / handshake phase, hand contact gap,
/// and atomic ownership transfer (`gerak/FASE-5`). Rejects self-transfer or missing actors.
pub fn evaluate_partner_handoff(
    spec: &PartnerHandoffSpec,
    giver_hand_pos: Vec3,
    receiver_hand_pos: Vec3,
    t: f32,
) -> Result<PartnerHandoffState, String> {
    if spec.giver_actor_id.trim().is_empty()
        || spec.receiver_actor_id.trim().is_empty()
        || spec.giver_actor_id.trim() == spec.receiver_actor_id.trim()
    {
        return Err("[PERIKSA] PartnerHandoffSpec membutuhkan dua aktor berbeda".into());
    }
    if !t.is_finite()
        || !spec.exchange_t.is_finite()
        || !spec.window_sec.is_finite()
        || spec.window_sec <= 0.0
        || !spec.max_contact_gap_m.is_finite()
        || spec.max_contact_gap_m <= 0.0
    {
        return Err(
            "[PERIKSA] PartnerHandoffSpec memiliki parameter waktu/jarak tidak valid".into(),
        );
    }
    let gap = giver_hand_pos.distance(receiver_hand_pos);
    let half_w = spec.window_sec * 0.5;
    let phase = if t < spec.exchange_t - half_w {
        HandoffPhase::Approach
    } else if t <= spec.exchange_t + half_w {
        HandoffPhase::Exchange
    } else {
        HandoffPhase::Settled
    };
    let owner_actor_id = if t < spec.exchange_t {
        spec.giver_actor_id.clone()
    } else {
        spec.receiver_actor_id.clone()
    };
    let within_tolerance = match phase {
        HandoffPhase::Exchange => gap <= spec.max_contact_gap_m,
        _ => true,
    };
    Ok(PartnerHandoffState {
        phase,
        owner_actor_id,
        contact_gap_m: gap,
        within_tolerance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_grab_carry_place_release_anchors_and_rejects_cycles() {
        let mut locals = HashMap::new();
        locals.insert(
            "hero".into(),
            Transform3D {
                pos: Vec3::new(1.0, 0.0, 0.5),
                ..Default::default()
            },
        );
        locals.insert(
            "cup".into(),
            Transform3D {
                pos: Vec3::new(0.2, 0.8, 0.4),
                ..Default::default()
            },
        );

        let mut custom = HashMap::new();
        let mut hero_anchors = HashMap::new();
        hero_anchors.insert("HandR".into(), [0.25, 1.0, 0.2]);
        custom.insert("hero".into(), hero_anchors);
        let mut cup_anchors = HashMap::new();
        cup_anchors.insert("handle".into(), [0.06, 0.05, 0.0]);
        custom.insert("cup".into(), cup_anchors);

        let interactions = vec![
            InteractionEvent {
                id: "ev1".into(),
                actor_id: "hero".into(),
                object_id: "cup".into(),
                action: InteractionActionKind::Grab,
                anchor: Some("handle".into()),
                hand_bone: Some("HandR".into()),
                from_t: 1.0,
                to_t: Some(2.5),
                target_pos: None,
                push_delta: None,
            },
            InteractionEvent {
                id: "ev2".into(),
                actor_id: "hero".into(),
                object_id: "cup".into(),
                action: InteractionActionKind::Place,
                anchor: None,
                hand_bone: None,
                from_t: 2.5,
                to_t: None,
                target_pos: Some([1.5, 0.85, 0.8]),
                push_delta: None,
            },
        ];

        let graph = AttachmentGraph::default();
        // Before grab (t=0.5): cup stays at rest pos
        let r0 = graph
            .resolve_world_transforms(&locals, &custom, &HashMap::new(), &interactions, 0.5)
            .unwrap();
        assert!((r0["cup"].world.pos - Vec3::new(0.2, 0.8, 0.4)).length() < 1e-5);
        assert!(r0["cup"].attached_to.is_none());

        // During grab (t=1.5): cup's "handle" anchor aligns onto hero HandR world anchor
        let r1 = graph
            .resolve_world_transforms(&locals, &custom, &HashMap::new(), &interactions, 1.5)
            .unwrap();
        assert_eq!(r1["cup"].attached_to.as_deref(), Some("hero"));
        assert!(
            (r1["cup"].anchor_world_pos(Some("handle")) - Vec3::new(1.25, 1.0, 0.7)).length()
                < 1e-5
        );

        // Release without target_pos MUST keep object at its final carried pose (not snap back to t=0 rest pose!)
        let moving_interactions = vec![
            InteractionEvent {
                id: "g".into(),
                actor_id: "hero".into(),
                object_id: "cup".into(),
                action: InteractionActionKind::Grab,
                anchor: Some("handle".into()),
                hand_bone: Some("HandR".into()),
                from_t: 0.5,
                to_t: Some(1.5),
                target_pos: None,
                push_delta: None,
            },
            InteractionEvent {
                id: "rel".into(),
                actor_id: "hero".into(),
                object_id: "cup".into(),
                action: InteractionActionKind::Release,
                anchor: None,
                hand_bone: None,
                from_t: 1.5,
                to_t: None,
                target_pos: None,
                push_delta: None,
            },
        ];
        let ids: Vec<String> = vec!["hero".into(), "cup".into()];
        let sampler = |id: &str, tau: f32| -> Transform3D {
            if id == "hero" {
                Transform3D {
                    pos: Vec3::new(tau * 2.0, 0.0, 0.5),
                    ..Default::default()
                }
            } else {
                Transform3D {
                    pos: Vec3::new(0.2, 0.8, 0.4),
                    ..Default::default()
                }
            }
        };
        let r_rel = graph
            .resolve_world_transforms_with_sampler(
                &ids,
                &sampler,
                &custom,
                &HashMap::new(),
                &moving_interactions,
                2.5,
            )
            .unwrap();
        assert!(r_rel["cup"].attached_to.is_none());
        // Hero moved to x=3.0 at t=1.5 release, plus HandR(0.25) - cup handle(0.06) = 3.19
        assert!((r_rel["cup"].anchor_world_pos(Some("handle")).x - 3.25).abs() < 1e-4);
        assert!(r_rel["cup"].world.pos.x > 3.0);

        // After place (t=3.0): cup sits at target_pos detached
        let r2 = graph
            .resolve_world_transforms(&locals, &custom, &HashMap::new(), &interactions, 3.0)
            .unwrap();
        assert!(r2["cup"].attached_to.is_none());
        assert!((r2["cup"].world.pos - Vec3::new(1.5, 0.85, 0.8)).length() < 1e-5);

        // Cycle detection rejects A -> B -> A with [PERIKSA]
        let mut cyclic = AttachmentGraph::default();
        cyclic.add_edge(AttachmentEdge {
            child_id: "a".into(),
            parent_id: "b".into(),
            anchor: None,
            offset: Vec3::ZERO,
            from_t: None,
            to_t: None,
        });
        cyclic.add_edge(AttachmentEdge {
            child_id: "b".into(),
            parent_id: "a".into(),
            anchor: None,
            offset: Vec3::ZERO,
            from_t: None,
            to_t: None,
        });
        let err = cyclic
            .validate_acyclic(&["a".into(), "b".into()])
            .unwrap_err();
        assert!(err.contains("[PERIKSA]") && err.contains("Siklus"));

        // Partner handoff synchronizes phase, contact distance, and atomic ownership transfer
        let handoff = PartnerHandoffSpec {
            id: "pass_cup".into(),
            giver_actor_id: "aria".into(),
            receiver_actor_id: "kai".into(),
            object_id: "cup".into(),
            exchange_t: 2.0,
            window_sec: 0.4,
            max_contact_gap_m: 0.15,
        };
        let s_before =
            evaluate_partner_handoff(&handoff, Vec3::ZERO, Vec3::new(0.4, 0.0, 0.0), 1.0).unwrap();
        assert_eq!(s_before.phase, HandoffPhase::Approach);
        assert_eq!(s_before.owner_actor_id, "aria");

        let s_ex = evaluate_partner_handoff(
            &handoff,
            Vec3::new(0.5, 1.0, 0.0),
            Vec3::new(0.58, 1.0, 0.0),
            2.0,
        )
        .unwrap();
        assert_eq!(s_ex.phase, HandoffPhase::Exchange);
        assert_eq!(s_ex.owner_actor_id, "kai");
        assert!(s_ex.within_tolerance);

        let s_far =
            evaluate_partner_handoff(&handoff, Vec3::ZERO, Vec3::new(1.5, 0.0, 0.0), 2.0).unwrap();
        assert!(!s_far.within_tolerance);
    }
}
