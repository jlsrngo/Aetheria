//! Formal Motion Grammar, Parser, Semantic Validator, and Motion IR (`motion_ir.rs`).
//!
//! Compiles existing `UniversalMotionDoc` JSON (100% backward-compatible with LLM output)
//! into a validated, dependency-ordered `MotionIrProgram` ready for execution by the
//! `MotionKernel` and `PhysicsWorld` inside `SimulationWorld`.

use crate::core::action::ActionClip;
use crate::core::anim_data::AnimData;
use crate::core::contract::{
    validate_universal_motion_doc, FcurveChannelSpec, TransformSpec, UniversalMotionDoc,
};
use crate::core::dope_ops::TimelineMarker;
use crate::core::timeline::driver_eval::SceneDriverSpec;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Formal Motion Grammar specification (canonical operation names & rules).
pub const MOTION_GRAMMAR_SPEC: &str = r#"Aetheria Motion Grammar v1 (compiled from Universal Motion JSON):
Ops: move | rotate | scale | follow_path | look_at | align | orbit | bounce | spring | oscillate | deform | attach | detach | blend | retime | constrain
Compositional (K-MOT13): action | nla_strip | nla_transition | fcurve | fmod | stagger | marker | driver | retime_range | simplify | camera_cut
Pipeline: Input(UniversalMotionDoc) -> Validate -> Parse -> MotionIrProgram -> SemanticAnalysis(DAG) -> ExecutionPlan -> MotionKernel + PhysicsKernel -> WorldSnapshot"#;

/// Canonical set of 16 kernel-native motion operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionOpKind {
    Move,
    Rotate,
    Scale,
    FollowPath,
    LookAt,
    Align,
    Orbit,
    Bounce,
    Spring,
    Oscillate,
    Deform,
    Attach,
    Detach,
    Blend,
    Retime,
    Constrain,
}

impl MotionOpKind {
    pub const ALL: &'static [MotionOpKind] = &[
        Self::Move,
        Self::Rotate,
        Self::Scale,
        Self::FollowPath,
        Self::LookAt,
        Self::Align,
        Self::Orbit,
        Self::Bounce,
        Self::Spring,
        Self::Oscillate,
        Self::Deform,
        Self::Attach,
        Self::Detach,
        Self::Blend,
        Self::Retime,
        Self::Constrain,
    ];

    pub fn parse_action_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "move" | "translate" | "move_to" | "walk" | "run" | "walk_to" | "slide" => {
                Some(Self::Move)
            }
            "rotate" | "turn" | "spin" | "yaw" => Some(Self::Rotate),
            "scale" | "pulse" | "grow" | "shrink" => Some(Self::Scale),
            "follow_path" | "path" | "spline" | "fly_path" => Some(Self::FollowPath),
            "look_at" | "aim" | "track" => Some(Self::LookAt),
            "align" | "orient" => Some(Self::Align),
            "orbit" | "revolve" => Some(Self::Orbit),
            "bounce" | "jump" | "hop" => Some(Self::Bounce),
            "spring" | "jiggle" | "secondary_spring" => Some(Self::Spring),
            "oscillate" | "wave" | "hover" | "bob" | "idle" => Some(Self::Oscillate),
            "deform" | "squash" | "stretch" | "bend" => Some(Self::Deform),
            "attach" | "grab" | "carry" | "hold" => Some(Self::Attach),
            "detach" | "release" | "drop" => Some(Self::Detach),
            "blend" | "crossfade" | "layer" => Some(Self::Blend),
            "retime" | "speed" | "time_warp" => Some(Self::Retime),
            "constrain" | "ik" | "pin" | "limit" => Some(Self::Constrain),
            _ => None,
        }
    }
}

/// Entity declaration inside Motion IR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionEntityIr {
    pub id: String,
    pub parent: Option<String>,
    pub initial_pos: Vec3,
    pub initial_rot: Quat,
    pub initial_scale: Vec3,
    pub dynamic_physics: bool,
    pub mass: f32,
}

/// A single scheduled motion operation instruction inside Motion IR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionOpIr {
    pub id: String,
    pub target: String,
    pub op: MotionOpKind,
    pub t_start: f32,
    pub t_end: f32,
    pub ease: String,
    pub weight: f32,
    pub vec_param: Vec3,
    pub secondary_target: Option<String>,
    pub path_points: Vec<Vec3>,
    pub scalar_params: BTreeMap<String, f32>,
}

/// Solver & simulation configuration compiled into the IR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolverConfigIr {
    pub fixed_dt: f32,
    pub substeps: u32,
    pub solver_iterations: u32,
    pub gravity: Vec3,
}

impl Default for SolverConfigIr {
    fn default() -> Self {
        Self {
            fixed_dt: 1.0 / 60.0,
            substeps: 2,
            solver_iterations: 8,
            gravity: Vec3::new(0.0, -9.81, 0.0),
        }
    }
}

/// Validated, dependency-ordered Motion Intermediate Representation (Motion IR).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionIrProgram {
    pub duration: f32,
    pub fps: f32,
    pub entities: BTreeMap<String, MotionEntityIr>,
    /// Topologically sorted entity evaluation order (parents strictly before children).
    pub eval_order: Vec<String>,
    pub ops: Vec<MotionOpIr>,
    pub solver: SolverConfigIr,
    /// K-MOT13: reusable action clips by id (v2 documents; empty for v1).
    #[serde(default)]
    pub actions: BTreeMap<String, ActionClip>,
    /// K-MOT13: per-entity AnimData compiled from `nlaTracks` (+ drivers).
    #[serde(default)]
    pub anim_data: BTreeMap<String, AnimData>,
    /// K-MOT13: standalone F-Curve channels with modifier specs.
    #[serde(default)]
    pub fcurves: Vec<FcurveChannelSpec>,
    /// K-MOT13: scene drivers.
    #[serde(default)]
    pub drivers: Vec<SceneDriverSpec>,
    /// K-MOT13: timeline markers (word-sync / camera cuts / events).
    #[serde(default)]
    pub markers: Vec<TimelineMarker>,
}

fn transform_to_quat(t: &TransformSpec) -> Quat {
    if let Some(q) = t.rot_quat {
        return Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    }
    let e = t.rot_euler_deg.unwrap_or([0.0; 3]);
    Quat::from_euler(
        glam::EulerRot::YXZ,
        e[1].to_radians(),
        e[0].to_radians(),
        e[2].to_radians(),
    )
}

/// Parses & semantically validates a `UniversalMotionDoc` into a dependency-ordered `MotionIrProgram`.
pub fn parse_universal_doc_to_ir(doc: &UniversalMotionDoc) -> Result<MotionIrProgram, String> {
    validate_universal_motion_doc(doc)?;

    let mut entities: BTreeMap<String, MotionEntityIr> = BTreeMap::new();

    for a in &doc.actors {
        let dynamic = a
            .metadata
            .get("physicsMode")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("dynamic"));
        let mass = a
            .metadata
            .get("mass")
            .and_then(|v| v.as_f64())
            .map(|m| m as f32)
            .unwrap_or(60.0)
            .max(0.01);
        entities.insert(
            a.id.clone(),
            MotionEntityIr {
                id: a.id.clone(),
                parent: None,
                initial_pos: Vec3::from_array(a.transform.pos.unwrap_or([0.0; 3])),
                initial_rot: transform_to_quat(&a.transform),
                initial_scale: Vec3::from_array(a.transform.scale.unwrap_or([1.0; 3])),
                dynamic_physics: dynamic,
                mass,
            },
        );
    }

    for o in &doc.objects {
        let dynamic = o
            .metadata
            .get("physicsMode")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("dynamic"));
        let mass = o
            .metadata
            .get("mass")
            .and_then(|v| v.as_f64())
            .map(|m| m as f32)
            .unwrap_or(1.0)
            .max(0.01);
        entities.insert(
            o.id.clone(),
            MotionEntityIr {
                id: o.id.clone(),
                parent: o.attach.as_ref().map(|at| at.parent_id.clone()),
                initial_pos: Vec3::from_array(o.transform.pos.unwrap_or([0.0; 3])),
                initial_rot: transform_to_quat(&o.transform),
                initial_scale: Vec3::from_array(o.transform.scale.unwrap_or([1.0; 3])),
                dynamic_physics: dynamic,
                mass,
            },
        );
    }

    for c in &doc.cameras {
        entities.insert(
            c.id.clone(),
            MotionEntityIr {
                id: c.id.clone(),
                parent: None,
                initial_pos: Vec3::from_array(c.transform.pos.unwrap_or([0.0; 3])),
                initial_rot: transform_to_quat(&c.transform),
                initial_scale: Vec3::ONE,
                dynamic_physics: false,
                mass: 1.0,
            },
        );
    }

    // Topological sort of parent -> child hierarchy (detects cycles!)
    let eval_order = topo_sort_entities(&entities)?;

    // Parse timeline items into canonical MotionOpIr instructions
    let mut ops = Vec::with_capacity(doc.timeline.len());
    for (idx, item) in doc.timeline.iter().enumerate() {
        let tid = item.target_id.clone();
        if !entities.contains_key(&tid) {
            entities.insert(
                tid.clone(),
                MotionEntityIr {
                    id: tid.clone(),
                    parent: None,
                    initial_pos: Vec3::ZERO,
                    initial_rot: Quat::IDENTITY,
                    initial_scale: Vec3::ONE,
                    dynamic_physics: false,
                    mass: 1.0,
                },
            );
        }

        let op_kind = if !item.path_points.is_empty() {
            MotionOpKind::FollowPath
        } else if let Some(ref act) = item.action {
            MotionOpKind::parse_action_name(&act.name).unwrap_or(MotionOpKind::Oscillate)
        } else if item.transform.is_some() {
            MotionOpKind::Move
        } else {
            MotionOpKind::Oscillate
        };

        let mut vec_param = item
            .transform
            .as_ref()
            .and_then(|tr| tr.pos)
            .map(Vec3::from_array)
            .unwrap_or(Vec3::ZERO);
        let mut secondary_target = item
            .action
            .as_ref()
            .and_then(|a| a.target.as_ref())
            .map(|t| t.id.clone());
        let path_points: Vec<Vec3> = item
            .path_points
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect();
        let mut scalar_params = BTreeMap::new();

        if let Some(ref act) = item.action {
            for (k, v) in &act.params {
                if let Some(n) = v.as_f64() {
                    if n.is_finite() {
                        scalar_params.insert(k.clone(), n as f32);
                    }
                } else if let Some(s) = v.as_str() {
                    if (k == "target" || k == "parent") && secondary_target.is_none() {
                        secondary_target = Some(s.to_string());
                    }
                } else if let Some(arr) = v.as_array() {
                    if arr.len() == 3 && (k == "to" || k == "vec" || k == "axis" || k == "dir") {
                        vec_param = Vec3::new(
                            arr[0].as_f64().unwrap_or(0.0) as f32,
                            arr[1].as_f64().unwrap_or(0.0) as f32,
                            arr[2].as_f64().unwrap_or(0.0) as f32,
                        );
                    }
                }
            }
        }

        ops.push(MotionOpIr {
            id: if item.id.trim().is_empty() {
                format!("op_{idx}")
            } else {
                item.id.clone()
            },
            target: tid,
            op: op_kind,
            t_start: item.t[0],
            t_end: item.t[1],
            ease: item.ease.clone().unwrap_or_else(|| "smoothstep".into()),
            weight: item.weight.clamp(0.0, 1.0),
            vec_param,
            secondary_target,
            path_points,
            scalar_params,
        });
    }

    let final_order = if eval_order.len() == entities.len() {
        eval_order
    } else {
        topo_sort_entities(&entities)?
    };

    Ok(MotionIrProgram {
        duration: doc.duration,
        fps: (doc.fps as f32).max(1.0),
        entities,
        eval_order: final_order,
        ops,
        solver: SolverConfigIr::default(),
        actions: doc
            .actions
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect(),
        anim_data: doc
            .nla_tracks
            .iter()
            .map(|(entity, stack)| {
                (
                    entity.clone(),
                    AnimData {
                        nla: stack.clone(),
                        drivers: doc.drivers.clone(),
                        ..Default::default()
                    },
                )
            })
            .collect(),
        fcurves: doc.fcurve_channels.clone(),
        drivers: doc.drivers.clone(),
        markers: doc.markers.clone(),
    })
}

/// Kahn's topological sort for entity transform hierarchy; rejects cyclic parenting deterministically.
pub fn topo_sort_entities(
    entities: &BTreeMap<String, MotionEntityIr>,
) -> Result<Vec<String>, String> {
    let mut in_deg: BTreeMap<String, usize> = BTreeMap::new();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in entities.keys() {
        in_deg.insert(id.clone(), 0);
    }
    for (id, ent) in entities {
        if let Some(ref p) = ent.parent {
            if !entities.contains_key(p) {
                return Err(format!(
                    "MotionIR semantic error: entity '{id}' references unknown parent '{p}'"
                ));
            }
            *in_deg.entry(id.clone()).or_insert(0) += 1;
            children.entry(p.clone()).or_default().push(id.clone());
        }
    }
    let mut q: VecDeque<String> = in_deg
        .iter()
        .filter_map(|(id, &deg)| (deg == 0).then(|| id.clone()))
        .collect();
    let mut order = Vec::with_capacity(entities.len());
    let mut visited = BTreeSet::new();
    while let Some(u) = q.pop_front() {
        if !visited.insert(u.clone()) {
            continue;
        }
        order.push(u.clone());
        if let Some(ch) = children.get(&u) {
            for c in ch {
                if let Some(d) = in_deg.get_mut(c) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        q.push_back(c.clone());
                    }
                }
            }
        }
    }
    if order.len() != entities.len() {
        return Err(
            "MotionIR semantic error: cyclic parent-child transform hierarchy detected".into(),
        );
    }
    Ok(order)
}
