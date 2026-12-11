//! Turn step lifecycle events.
use crate::session::finish_reason::FinishReason;
use crate::session::message::emit_event;
use crate::session::session_error::emit_session_error;
use crate::session::usage::{cost_to_json, tokens_to_json, RecordedUsage};
use serde_json::json;

use super::state::TurnTarget;

pub(crate) fn emit_step_started_event(target: &TurnTarget<'_>, step: usize, is_greeting: bool) {
    emit_event(
        target.workspace_dir,
        "session.next.step.started",
        json!({
            "sessionID": target.session_id,
            "messageID": target.assistant_msg_id,
            "step": step + 1,
            "label": if is_greeting {
                "Replying...".to_string()
            } else if step == 0 {
                "Analyzing prompt & planning video architecture...".to_string()
            } else {
                format!("Planning next studio action (step {})...", step + 1)
            }
        }),
    );
}

pub(crate) fn emit_step_ended_event(
    target: &TurnTarget<'_>,
    finish: FinishReason,
    continuing: Option<bool>,
    step_usage: Option<&RecordedUsage>,
) {
    let mut payload = json!({
        "sessionID": target.session_id,
        "messageID": target.assistant_msg_id,
        "finish": finish.as_str(),
        "cost": cost_to_json(step_usage),
        "tokens": tokens_to_json(step_usage),
    });
    if let Some(cont) = continuing {
        payload["continuing"] = json!(cont);
    }
    emit_event(target.workspace_dir, "session.next.step.ended", payload);
}

pub(crate) async fn emit_unknown_finish_retry(
    target: &TurnTarget<'_>,
    unknown_finish_retries: usize,
) {
    emit_session_error(
        target.workspace_dir,
        target.session_id,
        target.assistant_msg_id,
        "provider.invalid-output",
        "The provider response ended with an unknown finish reason.",
        true,
        None,
    );
    emit_event(
        target.workspace_dir,
        "session.retry.scheduled",
        json!({
            "sessionID": target.session_id,
            "attempt": unknown_finish_retries + 1,
            "delayMs": 100,
            "reason": "unknown finish reason"
        }),
    );
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
}
