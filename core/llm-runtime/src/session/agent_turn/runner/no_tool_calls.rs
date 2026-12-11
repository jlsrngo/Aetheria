//! No-tool-call continuation policy (length, steers, verification gate).
use crate::session::agent_turn::turn_finalize::finalize_execution_failure;
use crate::session::agent_turn::vision::find_ffmpeg_bin;
use crate::session::finish_reason::{
    FinishReason, MAX_LENGTH_CONTINUATION_STREAK, OUTPUT_LIMIT_EXHAUSTED_MESSAGE,
};
use crate::session::usage::{RecordedUsage, TurnUsageAccumulator};
use serde_json::{json, Value};

use super::events::emit_step_ended_event;
use super::state::{NoToolCallAction, TurnTarget};
use super::steering::push_steer_items_to_chat;
use super::user_message::build_user_message_with_attachments;

pub(crate) fn is_premature_tool_announcement(msg_text: &str) -> bool {
    let trimmed = msg_text.trim();
    if trimmed.is_empty() || trimmed.len() > 600 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let ends_expecting_action = trimmed.ends_with(':') || trimmed.ends_with("...");
    let announces_parallel_or_write = [
        "secara paralel",
        "in parallel",
        "sekarang saya akan membuat",
        "saya akan membuat",
        "i will now create",
        "let me create",
        "creating the files",
        "membuat semua file",
    ]
    .iter()
    .any(|p| lower.contains(p));
    ends_expecting_action && announces_parallel_or_write
}

pub(crate) fn handle_no_tool_calls(
    target: &TurnTarget<'_>,
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    step_finish: FinishReason,
    step_usage: Option<&RecordedUsage>,
    msg_text: String,
    had_streamed_text: bool,
    msg: &Value,
    length_continuation_count: &mut usize,
    premature_announce_retries: &mut usize,
    verification_gate_retries: &mut usize,
    content_parts: &mut Vec<Value>,
    chat_messages: &mut Vec<Value>,
    usage_acc: &TurnUsageAccumulator,
) -> NoToolCallAction {
    if step_finish == FinishReason::Length {
        *length_continuation_count += 1;
        let exhausted = *length_continuation_count >= MAX_LENGTH_CONTINUATION_STREAK;
        emit_step_ended_event(target, step_finish, Some(!exhausted), step_usage);
        if exhausted {
            finalize_execution_failure(
                provider_id,
                model_id,
                target.session_id,
                target.workspace_dir,
                target.assistant_msg_id,
                target.started_ms,
                std::mem::take(content_parts),
                usage_acc,
                Some(FinishReason::Length),
                "output-limit",
                OUTPUT_LIMIT_EXHAUSTED_MESSAGE,
            );
            return NoToolCallAction::AlreadyFinalized;
        }
        chat_messages.push(msg.clone());
        chat_messages.push(json!({
            "role": "user",
            "content": crate::session::agent_turn::resilience::SYNTHETIC_OUTPUT_LIMIT_PROMPT
        }));
        return NoToolCallAction::Continue;
    }

    *length_continuation_count = 0;
    let pending_steers = crate::session::coordinator::drain_pending_steers(target.session_id);
    if !pending_steers.is_empty() {
        emit_step_ended_event(target, step_finish, Some(true), step_usage);
        chat_messages.push(msg.clone());
        push_steer_items_to_chat(
            target.session_id,
            target.workspace_dir,
            provider_id,
            model_id,
            cfg,
            pending_steers,
            chat_messages,
        );
        return NoToolCallAction::Continue;
    }

    if let Some(next_queued) = crate::session::coordinator::pop_next_queued_input(target.session_id)
    {
        emit_step_ended_event(target, step_finish, Some(true), step_usage);
        chat_messages.push(msg.clone());
        let files_val = next_queued.files.map(Value::Array);
        let ffmpeg_bin = find_ffmpeg_bin();
        let next_msg = build_user_message_with_attachments(
            target.workspace_dir,
            provider_id,
            model_id,
            cfg,
            &next_queued.text,
            files_val.as_ref(),
            ffmpeg_bin.as_deref(),
            Vec::new(),
            Vec::new(),
        );
        chat_messages.push(next_msg);
        return NoToolCallAction::Continue;
    }

    let has_pending_subagents =
        crate::session::agent_turn::kiro_standby::pending_subagent_count(target.session_id) > 0;

    if !has_pending_subagents
        && step_finish == FinishReason::Stop
        && *premature_announce_retries < 2
        && is_premature_tool_announcement(&msg_text)
    {
        *premature_announce_retries += 1;
        emit_step_ended_event(target, step_finish, Some(true), step_usage);
        chat_messages.push(msg.clone());
        chat_messages.push(json!({
            "role": "user",
            "content": "You stopped right after announcing your next action without emitting any tool calls. Emit the actual tool calls (`write`, `edit`, or `task`) right now to complete the files — or write the files one by one if output size is large."
        }));
        return NoToolCallAction::Continue;
    }

    let max_verify_retries = 1;
    if !has_pending_subagents
        && matches!(
            step_finish,
            FinishReason::Stop | FinishReason::ToolCalls | FinishReason::Unknown
        )
        && *verification_gate_retries < max_verify_retries
    {
        let blockers = crate::session::agent_turn::history::collect_turn_completion_blockers(
            content_parts,
            target.workspace_dir,
        );
        if !blockers.is_empty() {
            *verification_gate_retries += 1;
            emit_step_ended_event(target, step_finish, Some(true), step_usage);
            chat_messages.push(msg.clone());
            chat_messages.push(json!({
                "role": "user",
                "content": format!(
                    "COMPLETION BLOCKED BY VERIFICATION GATE (attempt {}/{}): This turn cannot finish cleanly yet because unresolved failure(s) remain: {}. Do NOT claim the scene or edits succeeded. Fix every reported issue (via `write`, `edit`, `lsp`, `rig_studio`, or `universal_motion`) — or state honestly what failed or remains unfinished.",
                    *verification_gate_retries,
                    max_verify_retries,
                    blockers.join("; ")
                )
            }));
            return NoToolCallAction::Continue;
        }
    }

    NoToolCallAction::Break {
        final_text: msg_text,
        final_text_streamed: had_streamed_text,
    }
}
