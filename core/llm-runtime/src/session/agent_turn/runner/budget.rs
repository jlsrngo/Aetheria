//! Agent step-budget resolution and active-turn marking.
use serde_json::{json, Value};

pub(crate) fn resolve_agent_step_budget(
    cfg: &Value,
    session_agent_id: Option<&str>,
) -> (Option<usize>, usize) {
    let configured_steps = session_agent_id.and_then(|agent_id| {
        cfg.pointer(&format!("/agent/{}/steps", agent_id))
            .or_else(|| cfg.pointer(&format!("/agent/{}/maxSteps", agent_id)))
            .or_else(|| cfg.pointer(&format!("/agent/{}/max_steps", agent_id)))
            .and_then(|v| v.as_u64())
            .map(|n| n.max(1) as usize)
    });
    let max_loop_steps = configured_steps.unwrap_or(usize::MAX);
    (configured_steps, max_loop_steps)
}

pub(crate) fn mark_active_turn_and_resolve_steps(
    session_id: &str,
    workspace_dir: &str,
    started_ms: u64,
    cfg: &Value,
) -> (Option<usize>, usize) {
    let session_agent_id = crate::session::session::with_store(|s| {
        if let Some(sess) = s.sessions.get_mut(session_id) {
            sess["activeTurn"] = json!({
                "workspaceDir": workspace_dir,
                "startedAt": started_ms,
            });
            crate::session::session::save_store(s);
        }
        s.sessions
            .get(session_id)
            .and_then(|sess| sess.get("agent"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    });
    resolve_agent_step_budget(cfg, session_agent_id.as_deref())
}
