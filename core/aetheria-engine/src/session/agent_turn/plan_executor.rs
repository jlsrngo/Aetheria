//! Plan Execution State Machine, Recovery, Cancellation & Tasks View Sync (`Pilar 11` — Fase 3).

use crate::paths::now_ms;
use crate::session::agent_turn::plan::{is_node_write_tool, validate_task_plan, TaskPlan};
use crate::session::agent_turn::transaction::{AiTurnTransaction, CancelReport};
use crate::tool::capability::normalize_tool_result;
use crate::tool::tasks_store::save_tasks_and_notify;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanState {
    Analyzing,
    Planning,
    WaitingForClarification,
    Validating,
    Executing,
    Rendering,
    Evaluating,
    Correcting,
    Committing,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureInfo {
    pub node_id: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRevision {
    pub revision: u32,
    pub retry_node: Option<String>,
    pub affected_downstream: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStateError {
    pub from: PlanState,
    pub to: PlanState,
    pub message: String,
}

/// Enforces valid PlanState transitions so illegal transitions are explicit errors.
pub fn transition_plan_state(from: PlanState, to: PlanState) -> Result<PlanState, PlanStateError> {
    if matches!(to, PlanState::Failed | PlanState::Cancelled)
        && !matches!(
            from,
            PlanState::Completed | PlanState::Failed | PlanState::Cancelled
        )
    {
        return Ok(to);
    }
    let allowed = matches!(
        (from, to),
        (PlanState::Analyzing, PlanState::Planning)
            | (PlanState::Planning, PlanState::WaitingForClarification)
            | (PlanState::WaitingForClarification, PlanState::Planning)
            | (PlanState::Planning, PlanState::Validating)
            | (PlanState::Validating, PlanState::Executing)
            | (PlanState::Executing, PlanState::Rendering)
            | (PlanState::Executing, PlanState::Evaluating)
            | (PlanState::Executing, PlanState::Committing)
            | (PlanState::Rendering, PlanState::Evaluating)
            | (PlanState::Evaluating, PlanState::Correcting)
            | (PlanState::Correcting, PlanState::Rendering)
            | (PlanState::Correcting, PlanState::Evaluating)
            | (PlanState::Evaluating, PlanState::Committing)
            | (PlanState::Committing, PlanState::Completed)
    );
    if allowed {
        Ok(to)
    } else {
        Err(PlanStateError {
            from,
            to,
            message: format!("Invalid PlanState transition {:?} -> {:?}", from, to),
        })
    }
}

pub struct PlanExecutor {
    pub plan: TaskPlan,
    pub state: PlanState,
    pub completed: HashSet<String>,
    pub failed: HashMap<String, FailureInfo>,
    pub attempts: HashMap<String, u32>,
    pub outputs: HashMap<String, Value>,
    pub artifacts: HashMap<String, Vec<String>>,
    pub corrections_used: u32,
    pub started_at_ms: u64,
}

impl PlanExecutor {
    pub fn new(plan: TaskPlan) -> Self {
        Self {
            plan,
            state: PlanState::Analyzing,
            completed: HashSet::new(),
            failed: HashMap::new(),
            attempts: HashMap::new(),
            outputs: HashMap::new(),
            artifacts: HashMap::new(),
            corrections_used: 0,
            started_at_ms: now_ms(),
        }
    }

    pub fn transition(&mut self, to: PlanState) -> Result<PlanState, PlanStateError> {
        let next = transition_plan_state(self.state, to)?;
        self.state = next;
        Ok(next)
    }

    /// Transitions Analyzing -> Planning -> (WaitingForClarification | Validating -> Executing).
    pub fn prepare(&mut self) -> Result<Vec<Vec<String>>, String> {
        self.transition(PlanState::Planning)
            .map_err(|e| e.message)?;
        if self.plan.intent.ambiguities.iter().any(|a| a.blocking) {
            self.transition(PlanState::WaitingForClarification)
                .map_err(|e| e.message)?;
            return Err(
                "Blocking ambiguity requires user clarification before execution".to_string(),
            );
        }
        self.transition(PlanState::Validating)
            .map_err(|e| e.message)?;
        let waves = validate_task_plan(&self.plan).map_err(|e| {
            let _ = self.transition(PlanState::Failed);
            e.to_string()
        })?;
        self.transition(PlanState::Executing)
            .map_err(|e| e.message)?;
        Ok(waves)
    }

    /// Returns ready node IDs whose dependencies are all completed (skipping already completed nodes).
    pub fn next_ready_nodes(&self) -> Vec<String> {
        let mut ready = Vec::new();
        let mut has_write = false;
        for node in &self.plan.nodes {
            if self.completed.contains(&node.id) {
                continue;
            }
            if self.failed.contains_key(&node.id) {
                let tries = *self.attempts.get(&node.id).unwrap_or(&0);
                if !node.retryable || tries >= node.max_attempts {
                    continue;
                }
            }
            let deps_ok = node.depends_on.iter().all(|d| self.completed.contains(d));
            if deps_ok {
                let writes = is_node_write_tool(node.tool.as_deref());
                // Parallelism is allowed ONLY for non-mutating nodes; serialize write nodes safely.
                if writes && (has_write || !ready.is_empty()) {
                    continue;
                }
                if writes {
                    has_write = true;
                }
                ready.push(node.id.clone());
                if writes {
                    break;
                }
            }
        }
        ready
    }

    /// Synchronizes current node states to `.aetheria/tasks.json` as read-only display view.
    pub fn sync_tasks_view(&self, workspace_dir: &str) {
        if workspace_dir.trim().is_empty() || !std::path::Path::new(workspace_dir).is_dir() {
            return;
        }
        let items: Vec<Value> = self
            .plan
            .nodes
            .iter()
            .map(|n| {
                let status = if self.completed.contains(&n.id) {
                    "done"
                } else if self.failed.contains_key(&n.id) {
                    "failed"
                } else {
                    "pending"
                };
                json!({
                    "id": n.id,
                    "title": n.title,
                    "status": status,
                    "dependsOn": n.depends_on,
                    "planRevision": self.plan.revision,
                    "artifacts": self.artifacts.get(&n.id).cloned().unwrap_or_default(),
                })
            })
            .collect();
        save_tasks_and_notify(
            workspace_dir,
            &items,
            json!({ "planId": self.plan.id, "state": self.state }),
        );
    }

    /// Executes the next ready wave of nodes using real engine tools & optional transaction tracking.
    pub async fn step_wave(
        &mut self,
        session_id: &str,
        workspace_dir: &str,
        mut tx: Option<&mut AiTurnTransaction>,
    ) -> Result<Vec<String>, FailureInfo> {
        let total_attempts: u32 = self.attempts.values().sum();
        if total_attempts as usize >= self.plan.budget.max_steps
            || now_ms().saturating_sub(self.started_at_ms) > self.plan.budget.max_elapsed_ms
        {
            let _ = self.transition(PlanState::Failed);
            return Err(FailureInfo {
                node_id: "budget".to_string(),
                message: "Plan execution budget exhausted".to_string(),
                retryable: false,
            });
        }

        if matches!(
            self.state,
            PlanState::Completed | PlanState::Failed | PlanState::Cancelled
        ) {
            return Err(FailureInfo {
                node_id: "state".to_string(),
                message: format!(
                    "Plan is {:?}; refusing to execute further nodes",
                    self.state
                ),
                retryable: false,
            });
        }

        let ready = self.next_ready_nodes();
        if ready.is_empty() {
            return Ok(Vec::new());
        }

        let mut executed = Vec::new();
        for node_id in ready {
            let Some(node) = self.plan.nodes.iter().find(|n| n.id == node_id).cloned() else {
                continue;
            };
            let next_try = self.attempts.get(&node_id).copied().unwrap_or(0) + 1;
            self.attempts.insert(node_id.clone(), next_try);

            let out = if let Some(ref tool_name) = node.tool {
                crate::tool::execute_tool_call(
                    session_id,
                    "plan",
                    &node.id,
                    tool_name,
                    &node.args,
                    workspace_dir,
                )
                .await
            } else {
                json!({ "ok": true, "noop": true })
            };

            let rev = tx.as_ref().map(|t| t.last_internal_revision).unwrap_or(0);
            let norm =
                normalize_tool_result(node.tool.as_deref().unwrap_or("noop"), &node.id, &out, rev);
            let changed_paths: Vec<String> = norm.changed.iter().map(|c| c.path.clone()).collect();
            if let Some(ref mut t) = tx {
                t.record_operation(
                    node.tool.as_deref().unwrap_or("noop"),
                    changed_paths.clone(),
                    norm.ok,
                    node.reversible,
                );
            }

            if norm.ok {
                self.failed.remove(&node_id);
                self.completed.insert(node_id.clone());
                if !changed_paths.is_empty() {
                    self.artifacts.insert(node_id.clone(), changed_paths);
                }
                self.outputs.insert(node_id.clone(), out);
                executed.push(node_id);
            } else {
                let msg = norm
                    .error
                    .map(|e| e.message)
                    .unwrap_or_else(|| "Node execution returned ok=false".to_string());
                let f = FailureInfo {
                    node_id: node_id.clone(),
                    message: msg,
                    retryable: node.retryable && next_try < node.max_attempts,
                };
                self.failed.insert(node_id.clone(), f.clone());
                if !f.retryable {
                    let _ = self.transition(PlanState::Failed);
                }
                self.sync_tasks_view(workspace_dir);
                return Err(f);
            }
        }
        self.sync_tasks_view(workspace_dir);
        Ok(executed)
    }

    /// Computes affected downstream nodes for a failed node without clearing unrelated completed nodes.
    pub fn revise(&mut self, failed: &FailureInfo) -> PlanRevision {
        self.plan.revision += 1;
        let mut downstream = Vec::new();
        let mut queue = vec![failed.node_id.clone()];
        let mut seen = HashSet::new();
        while let Some(cur) = queue.pop() {
            for node in &self.plan.nodes {
                if node.depends_on.contains(&cur) && seen.insert(node.id.clone()) {
                    self.completed.remove(&node.id);
                    downstream.push(node.id.clone());
                    queue.push(node.id.clone());
                }
            }
        }
        PlanRevision {
            revision: self.plan.revision,
            retry_node: failed.retryable.then(|| failed.node_id.clone()),
            affected_downstream: downstream,
            reason: failed.message.clone(),
        }
    }

    pub fn cancel(
        &mut self,
        workspace_dir: &str,
        tx: Option<&mut AiTurnTransaction>,
    ) -> CancelReport {
        let _ = self.transition(PlanState::Cancelled);
        self.sync_tasks_view(workspace_dir);
        if let Some(t) = tx {
            t.cancel()
        } else {
            CancelReport {
                cancelled_at: crate::session::agent_turn::transaction::TxState::RolledBack,
                kept_checkpoints: Vec::new(),
                rolled_back: Vec::new(),
                final_revision: 0,
                project_state: "Plan cancelled without active transaction".to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::gen_id;
    use crate::session::agent_turn::plan::{
        build_deterministic_plan, synthesize_intent, AcceptanceCriterion, PlanBudget, TaskNode,
    };
    use crate::session::agent_turn::project_context::{
        build_project_context, retrieve_context, ContextQuery,
    };

    #[test]
    fn state_machine_allows_valid_and_rejects_invalid_transitions() {
        assert_eq!(
            transition_plan_state(PlanState::Analyzing, PlanState::Planning).unwrap(),
            PlanState::Planning
        );
        assert_eq!(
            transition_plan_state(PlanState::Evaluating, PlanState::Correcting).unwrap(),
            PlanState::Correcting
        );
        assert!(transition_plan_state(PlanState::Analyzing, PlanState::Completed).is_err());
        assert!(transition_plan_state(PlanState::Completed, PlanState::Executing).is_err());
    }

    #[tokio::test]
    async fn executor_runs_dag_recovers_downstream_without_repeating_successes_and_enforces_budget()
    {
        let ws = std::env::temp_dir().join(format!("plan_exec_{}", gen_id("pe")));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("film.json"),
            r#"{"title":"P","scenes":[{"id":"s1","script":"script/s1.js"}]}"#,
        )
        .unwrap();
        let ws_str = ws.to_string_lossy().to_string();

        let snap = build_project_context(&ws_str);
        let slice = retrieve_context(&snap, &ContextQuery::default());
        let intent = synthesize_intent("Inspect project workspace", &slice);
        let mut plan = build_deterministic_plan(intent, false);
        plan.nodes.push(TaskNode {
            id: "must_fail_read".into(),
            title: "Read missing file".into(),
            skill_id: None,
            tool: Some("read".into()),
            args: json!({"filePath": "does_not_exist.js"}),
            depends_on: vec!["inspect_context".into()],
            condition: None,
            retryable: true,
            max_attempts: 2,
            reversible: false,
        });
        plan.nodes.push(TaskNode {
            id: "downstream_after_fail".into(),
            title: "Downstream".into(),
            skill_id: None,
            tool: Some("get_project_context".into()),
            args: json!({}),
            depends_on: vec!["must_fail_read".into()],
            condition: None,
            retryable: false,
            max_attempts: 1,
            reversible: false,
        });

        let mut exec = PlanExecutor::new(plan);
        let _waves = exec.prepare().unwrap();

        // Step 1: inspect_context completes
        let done1 = exec.step_wave("s", &ws_str, None).await.unwrap();
        assert_eq!(done1, vec!["inspect_context".to_string()]);

        // Step 2: must_fail_read fails (attempt 1 of 2 -> retryable!)
        let err = exec.step_wave("s", &ws_str, None).await.unwrap_err();
        assert_eq!(err.node_id, "must_fail_read");
        assert!(err.retryable);
        let rev = exec.revise(&err);
        assert_eq!(
            rev.affected_downstream,
            vec!["downstream_after_fail".to_string()]
        );
        // Completed node `inspect_context` was NOT cleared!
        assert!(exec.completed.contains("inspect_context"));

        // Budget exhaustion test
        exec.plan.budget = PlanBudget {
            max_steps: 1,
            max_corrections: 0,
            max_elapsed_ms: 60_000,
        };
        let budget_err = exec.step_wave("s", &ws_str, None).await.unwrap_err();
        assert_eq!(budget_err.node_id, "budget");
        assert_eq!(exec.state, PlanState::Failed);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[tokio::test]
    async fn executor_records_artifacts_and_cancel_syncs_tasks_view() {
        let ws = std::env::temp_dir().join(format!("plan_artifacts_{}", gen_id("pa")));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("film.json"),
            r#"{"title":"P","scenes":[{"id":"s1","script":"script/s1.js"}]}"#,
        )
        .unwrap();
        let ws_str = ws.to_string_lossy().to_string();

        let snap = build_project_context(&ws_str);
        let slice = retrieve_context(&snap, &ContextQuery::default());
        let intent = synthesize_intent("Write a project note", &slice);
        let mut plan = build_deterministic_plan(intent, false);
        plan.nodes.push(TaskNode {
            id: "write_note".into(),
            title: "Write note".into(),
            skill_id: None,
            tool: Some("write".into()),
            args: json!({"filePath": "notes.txt", "content": "artifact"}),
            depends_on: vec!["inspect_context".into()],
            condition: None,
            retryable: false,
            max_attempts: 1,
            reversible: true,
        });

        let mut exec = PlanExecutor::new(plan);
        exec.prepare().unwrap();
        assert_eq!(
            exec.step_wave("s", &ws_str, None).await.unwrap(),
            vec!["inspect_context".to_string()]
        );
        assert_eq!(
            exec.step_wave("s", &ws_str, None).await.unwrap(),
            vec!["write_note".to_string()]
        );
        assert_eq!(
            exec.artifacts.get("write_note"),
            Some(&vec!["notes.txt".to_string()])
        );
        let tasks: Value = serde_json::from_str(
            &std::fs::read_to_string(ws.join(".aetheria/tasks.json")).unwrap(),
        )
        .unwrap();
        let note = tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["id"] == "write_note")
            .unwrap();
        assert_eq!(note["artifacts"][0], "notes.txt");

        exec.cancel(&ws_str, None);
        assert_eq!(exec.state, PlanState::Cancelled);
        let tasks: Value = serde_json::from_str(
            &std::fs::read_to_string(ws.join(".aetheria/tasks.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(tasks[0]["status"], "done");
        let err = exec.step_wave("s", &ws_str, None).await.unwrap_err();
        assert_eq!(err.node_id, "state");

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn missing_workspace_puts_plan_into_waiting_for_clarification() {
        let snap = build_project_context("Z:/missing_ws_for_clarification");
        let slice = retrieve_context(&snap, &ContextQuery::default());
        let intent = synthesize_intent("Buat film baru", &slice);
        let plan = build_deterministic_plan(intent, false);
        let mut exec = PlanExecutor::new(plan);
        assert!(exec.prepare().is_err());
        assert_eq!(exec.state, PlanState::WaitingForClarification);
        let _ = AcceptanceCriterion {
            id: "a".into(),
            description: "b".into(),
            requires_visual_eval: false,
        };
    }
}
