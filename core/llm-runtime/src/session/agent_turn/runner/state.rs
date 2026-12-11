//! Turn-scoped state: run guards, turn targets, and the deterministic plan executor.
use crate::session::agent_turn::plan_executor::PlanExecutor;
use crate::session::agent_turn::transaction::{AiTurnTransaction, TxState};

pub(crate) struct ActiveRunGuard<'a>(pub(crate) &'a str);
impl<'a> Drop for ActiveRunGuard<'a> {
    fn drop(&mut self) {
        crate::session::session::set_active_run(self.0, false);
    }
}

pub(crate) struct TurnTxGuard {
    pub(crate) tx: Option<AiTurnTransaction>,
    pub(crate) succeeded: bool,
}

impl TurnTxGuard {
    pub(crate) fn new(mut tx: Option<AiTurnTransaction>) -> Self {
        if let Some(ref mut t) = tx {
            // Mid-turn recoverable tool retries are handled by the agent loop;
            // turn-level failures or interrupts trigger `cancel()` on Drop.
            t.policy.rollback_on_failure = false;
        }
        Self {
            tx,
            succeeded: false,
        }
    }

    pub(crate) fn mark_succeeded(&mut self) {
        self.succeeded = true;
    }

    pub(crate) fn finish(&mut self) {
        if let Some(ref mut tx) = self.tx {
            if tx.state == TxState::Open {
                if self.succeeded {
                    tx.commit();
                } else {
                    tx.cancel();
                }
            } else {
                tx.release_lock();
            }
        }
    }
}

impl Drop for TurnTxGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

pub(crate) struct TurnTarget<'a> {
    pub(crate) session_id: &'a str,
    pub(crate) workspace_dir: &'a str,
    pub(crate) assistant_msg_id: &'a str,
    pub(crate) started_ms: u64,
}

pub(crate) struct TurnEndpoint<'a> {
    pub(crate) client: &'a reqwest::Client,
    pub(crate) base_url: &'a str,
    pub(crate) api_key: &'a str,
    pub(crate) provider_id: &'a str,
    pub(crate) model_id: &'a str,
}

#[derive(Clone, Copy)]
pub(crate) struct CompactionPolicy {
    pub(crate) auto_enabled: bool,
    pub(crate) background_enabled: bool,
    pub(crate) ceiling: usize,
    pub(crate) context_limit: usize,
}

pub(crate) enum NoToolCallAction {
    Continue,
    Break {
        final_text: String,
        final_text_streamed: bool,
    },
    AlreadyFinalized,
}

pub(crate) fn build_turn_plan_executor(
    workspace_dir: &str,
    prompt_text: &str,
    is_greeting: bool,
    has_document_tools: bool,
) -> Option<PlanExecutor> {
    if is_greeting || !has_document_tools || workspace_dir.trim().is_empty() {
        return None;
    }
    let snap = crate::session::agent_turn::project_context::build_project_context(workspace_dir);
    let slice = crate::session::agent_turn::project_context::retrieve_context(
        &snap,
        &crate::session::agent_turn::project_context::ContextQuery {
            domains: Vec::new(),
            entity_ids: Vec::new(),
            prompt_keywords: prompt_text.split_whitespace().map(str::to_string).collect(),
            max_tokens: Some(800),
        },
    );
    let intent = crate::session::agent_turn::plan::synthesize_intent(prompt_text, &slice);
    let plan = crate::session::agent_turn::plan::build_deterministic_plan(intent, true);
    let mut exec = PlanExecutor::new(plan);
    let _ = exec.prepare();
    Some(exec)
}
