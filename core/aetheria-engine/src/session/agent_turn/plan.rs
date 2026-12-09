//! Intent Representation, Deterministic Task Plan Decomposition & DAG Validator (`Pilar 11` — Fase 3).

use crate::paths::gen_id;
use crate::session::agent_turn::project_context::ProjectContextSlice;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Component, Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IntentDomain {
    Character,
    Object,
    Camera,
    MotionGraphics,
    Vfx,
    Composition,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EntityRef {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ambiguity {
    pub question: String,
    pub options: Vec<String>,
    pub blocking: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Intent {
    pub goal: String,
    pub domains: Vec<IntentDomain>,
    pub entities: Vec<EntityRef>,
    pub visual_requirements: Vec<String>,
    pub constraints: Vec<String>,
    pub ambiguities: Vec<Ambiguity>,
    pub missing_info: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanCondition {
    pub requires_context_open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceCriterion {
    pub id: String,
    pub description: String,
    pub requires_visual_eval: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanBudget {
    pub max_steps: usize,
    pub max_corrections: u32,
    pub max_elapsed_ms: u64,
}

impl Default for PlanBudget {
    fn default() -> Self {
        Self {
            max_steps: 24,
            max_corrections: 3,
            max_elapsed_ms: 180_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskNode {
    pub id: String,
    pub title: String,
    pub skill_id: Option<String>,
    pub tool: Option<String>,
    pub args: Value,
    pub depends_on: Vec<String>,
    pub condition: Option<PlanCondition>,
    pub retryable: bool,
    pub max_attempts: u32,
    pub reversible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    pub id: String,
    pub intent: Intent,
    pub nodes: Vec<TaskNode>,
    pub acceptance: Vec<AcceptanceCriterion>,
    pub budget: PlanBudget,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanValidationError {
    EmptyPlan,
    DuplicateNodeId(String),
    MissingDependency {
        node: String,
        missing: String,
    },
    CyclicDependency(Vec<String>),
    VisualEvalMissingRenderDep(String),
    InvalidArtifactPath {
        node: String,
        field: String,
        path: String,
    },
}

impl std::fmt::Display for PlanValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPlan => write!(f, "TaskPlan cannot have zero nodes"),
            Self::DuplicateNodeId(id) => write!(f, "Duplicate TaskNode id '{}'", id),
            Self::MissingDependency { node, missing } => {
                write!(f, "Node '{}' depends on unknown node '{}'", node, missing)
            }
            Self::CyclicDependency(cycle) => {
                write!(
                    f,
                    "TaskPlan contains cyclic dependency: {}",
                    cycle.join(" -> ")
                )
            }
            Self::VisualEvalMissingRenderDep(node) => write!(
                f,
                "Evaluation node '{}' must depend on a capture/render node",
                node
            ),
            Self::InvalidArtifactPath { node, field, path } => write!(
                f,
                "Node '{}' has non-workspace-relative artifact path in '{}': '{}'",
                node, field, path
            ),
        }
    }
}

pub fn synthesize_intent(goal: &str, context: &ProjectContextSlice) -> Intent {
    let lower = goal.to_ascii_lowercase();
    let mut domains = Vec::new();
    if ["character", "karakter", "rig", "walk", "run", "pose"]
        .iter()
        .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::Character);
    }
    if ["object", "objek", "prop", "grab", "attach"]
        .iter()
        .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::Object);
    }
    if ["camera", "kamera", "zoom", "pan", "frame"]
        .iter()
        .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::Camera);
    }
    if ["vfx", "effect", "efek", "glow", "outline", "shader"]
        .iter()
        .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::Vfx);
    }
    if [
        "style",
        "referensi",
        "reference",
        "komposisi",
        "composition",
        "lighting",
        "contrast",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::Composition);
    }
    if domains.is_empty()
        || ["scene", "video", "motion", "html", "intro", "animasi"]
            .iter()
            .any(|k| lower.contains(k))
    {
        domains.push(IntentDomain::MotionGraphics);
    }

    let mut entities = Vec::new();
    if let Some(scenes) = &context.scenes {
        for s in scenes {
            entities.push(EntityRef {
                kind: "scene".to_string(),
                id: s.id.clone(),
            });
        }
    }
    if let Some(rigs) = &context.rigs {
        for r in rigs {
            entities.push(EntityRef {
                kind: "rig".to_string(),
                id: r.id.clone(),
            });
        }
    }

    let mut missing_info = Vec::new();
    let mut ambiguities = Vec::new();
    if !context.open {
        missing_info.push("active_workspace".to_string());
        ambiguities.push(Ambiguity {
            question: "No project workspace is currently open. Where should changes be saved?"
                .to_string(),
            options: vec![
                "Select active project folder".to_string(),
                "Create new project".to_string(),
            ],
            blocking: true,
        });
    }

    Intent {
        goal: goal.trim().to_string(),
        domains,
        entities,
        visual_requirements: Vec::new(),
        constraints: vec![
            "Preserve user edits outside active transaction.".to_string(),
            "Verify visual output before reporting completion.".to_string(),
        ],
        ambiguities,
        missing_info,
    }
}

fn is_path_like_arg_key(key: &str) -> bool {
    key == "path" || key == "filePath" || key.ends_with("Path") || key.ends_with("Dir")
}

fn is_workspace_relative_artifact_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() || path.has_root() {
        return false;
    }
    !path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
}

/// Validates node uniqueness, dependency existence, acyclicity, and eval->render dependency,
/// returning execution waves (nodes in same wave may run concurrently only when non-mutating).
pub fn validate_task_plan(plan: &TaskPlan) -> Result<Vec<Vec<String>>, PlanValidationError> {
    if plan.nodes.is_empty() {
        return Err(PlanValidationError::EmptyPlan);
    }

    let mut by_id = HashMap::<&str, &TaskNode>::new();
    for node in &plan.nodes {
        if by_id.insert(node.id.as_str(), node).is_some() {
            return Err(PlanValidationError::DuplicateNodeId(node.id.clone()));
        }
    }

    let mut in_deg = BTreeMap::<String, usize>::new();
    let mut dependents = HashMap::<String, Vec<String>>::new();
    for node in &plan.nodes {
        in_deg.insert(node.id.clone(), node.depends_on.len());
        for dep in &node.depends_on {
            if !by_id.contains_key(dep.as_str()) {
                return Err(PlanValidationError::MissingDependency {
                    node: node.id.clone(),
                    missing: dep.clone(),
                });
            }
            dependents
                .entry(dep.clone())
                .or_default()
                .push(node.id.clone());
        }
        if let Some(obj) = node.args.as_object() {
            for (key, value) in obj {
                if !is_path_like_arg_key(key) {
                    continue;
                }
                if let Some(raw) = value.as_str() {
                    if !is_workspace_relative_artifact_path(raw) {
                        return Err(PlanValidationError::InvalidArtifactPath {
                            node: node.id.clone(),
                            field: key.clone(),
                            path: raw.to_string(),
                        });
                    }
                }
            }
        }
        let is_eval = node.tool.as_deref() == Some("evaluate_visual");
        if is_eval {
            let has_render_dep = node.depends_on.iter().any(|d| {
                by_id
                    .get(d.as_str())
                    .and_then(|dn| dn.tool.as_deref())
                    .map(|t| matches!(t, "capture_film_preview" | "render_video" | "rig_studio"))
                    .unwrap_or(false)
            });
            if !has_render_dep {
                return Err(PlanValidationError::VisualEvalMissingRenderDep(
                    node.id.clone(),
                ));
            }
        }
    }

    let mut q = VecDeque::new();
    for (id, deg) in &in_deg {
        if *deg == 0 {
            q.push_back(id.clone());
        }
    }

    let mut waves = Vec::new();
    let mut visited = BTreeSet::new();
    while !q.is_empty() {
        let wave_len = q.len();
        let mut wave = Vec::with_capacity(wave_len);
        for _ in 0..wave_len {
            let cur = q.pop_front().unwrap();
            visited.insert(cur.clone());
            wave.push(cur.clone());
            if let Some(children) = dependents.get(&cur) {
                for child in children {
                    if let Some(d) = in_deg.get_mut(child) {
                        *d -= 1;
                        if *d == 0 {
                            q.push_back(child.clone());
                        }
                    }
                }
            }
        }
        wave.sort();
        waves.push(wave);
    }

    if visited.len() != plan.nodes.len() {
        let cyclic: Vec<String> = plan
            .nodes
            .iter()
            .filter(|n| !visited.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        return Err(PlanValidationError::CyclicDependency(cyclic));
    }

    Ok(waves)
}

pub fn is_node_write_tool(tool: Option<&str>) -> bool {
    matches!(
        tool,
        Some(
            "write"
                | "edit"
                | "apply_patch"
                | "film_audio"
                | "universal_motion"
                | "rig_studio"
                | "generate_image"
                | "voicebox_speak"
                | "generate_smart_sfx"
        )
    )
}

/// Builds a deterministic baseline plan from `Intent` (inspect -> author -> capture).
pub fn build_deterministic_plan(intent: Intent, need_visual_capture: bool) -> TaskPlan {
    let mut nodes = vec![TaskNode {
        id: "inspect_context".to_string(),
        title: "Verify project context snapshot".to_string(),
        skill_id: None,
        tool: Some("get_project_context".to_string()),
        args: json!({}),
        depends_on: Vec::new(),
        condition: None,
        retryable: true,
        max_attempts: 2,
        reversible: false,
    }];

    if intent.domains.contains(&IntentDomain::Composition) {
        nodes.push(TaskNode {
            id: "check_style_rules".to_string(),
            title: "Inspect active 3D lookdev style packs".to_string(),
            skill_id: Some("scene-composition/lighting-stage".to_string()),
            tool: Some("rig_studio".to_string()),
            args: json!({ "action": "describe", "topic": "styles" }),
            depends_on: vec!["inspect_context".to_string()],
            condition: None,
            retryable: true,
            max_attempts: 1,
            reversible: false,
        });
    }

    if need_visual_capture {
        nodes.push(TaskNode {
            id: "verify_3d_pipeline".to_string(),
            title: "Verify 3D production capabilities and scene output".to_string(),
            skill_id: Some("camera-cinematography/framing".to_string()),
            tool: Some("rig_studio".to_string()),
            args: json!({ "action": "describe", "topic": "capabilities" }),
            depends_on: nodes.iter().map(|n| n.id.clone()).collect(),
            condition: Some(PlanCondition {
                requires_context_open: true,
            }),
            retryable: true,
            max_attempts: 2,
            reversible: false,
        });
    }

    TaskPlan {
        id: gen_id("plan"),
        intent,
        nodes,
        acceptance: vec![AcceptanceCriterion {
            id: "acc_context".to_string(),
            description: "Project state inspected with zero untracked corruption".to_string(),
            requires_visual_eval: need_visual_capture,
        }],
        budget: PlanBudget::default(),
        revision: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::agent_turn::project_context::{
        build_project_context, retrieve_context, ContextQuery,
    };

    #[test]
    fn cyclic_and_missing_dependency_plans_are_rejected() {
        let ctx = retrieve_context(
            &build_project_context("Z:/no_such_ws_plan"),
            &ContextQuery::default(),
        );
        let intent = synthesize_intent("Animate walk", &ctx);

        let missing_plan = TaskPlan {
            id: "p1".into(),
            intent: intent.clone(),
            nodes: vec![TaskNode {
                id: "n1".into(),
                title: "t".into(),
                skill_id: None,
                tool: Some("get_project_context".into()),
                args: json!({}),
                depends_on: vec!["ghost".into()],
                condition: None,
                retryable: false,
                max_attempts: 1,
                reversible: false,
            }],
            acceptance: vec![],
            budget: PlanBudget::default(),
            revision: 1,
        };
        assert!(matches!(
            validate_task_plan(&missing_plan),
            Err(PlanValidationError::MissingDependency { .. })
        ));

        let escape_plan = TaskPlan {
            id: "p_escape".into(),
            intent: intent.clone(),
            nodes: vec![TaskNode {
                id: "escape".into(),
                title: "t".into(),
                skill_id: None,
                tool: Some("write".into()),
                args: json!({"filePath": "../escape.js", "content": "x"}),
                depends_on: vec![],
                condition: None,
                retryable: false,
                max_attempts: 1,
                reversible: false,
            }],
            acceptance: vec![],
            budget: PlanBudget::default(),
            revision: 1,
        };
        assert!(matches!(
            validate_task_plan(&escape_plan),
            Err(PlanValidationError::InvalidArtifactPath { field, .. }) if field == "filePath"
        ));

        let cyclic_plan = TaskPlan {
            id: "p2".into(),
            intent,
            nodes: vec![
                TaskNode {
                    id: "a".into(),
                    title: "a".into(),
                    skill_id: None,
                    tool: Some("get_project_context".into()),
                    args: json!({}),
                    depends_on: vec!["b".into()],
                    condition: None,
                    retryable: false,
                    max_attempts: 1,
                    reversible: false,
                },
                TaskNode {
                    id: "b".into(),
                    title: "b".into(),
                    skill_id: None,
                    tool: Some("get_project_context".into()),
                    args: json!({}),
                    depends_on: vec!["a".into()],
                    condition: None,
                    retryable: false,
                    max_attempts: 1,
                    reversible: false,
                },
            ],
            acceptance: vec![],
            budget: PlanBudget::default(),
            revision: 1,
        };
        assert!(matches!(
            validate_task_plan(&cyclic_plan),
            Err(PlanValidationError::CyclicDependency(_))
        ));
    }
}
