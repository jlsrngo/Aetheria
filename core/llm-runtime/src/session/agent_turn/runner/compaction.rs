//! In-turn compaction policy and background precompute orchestration.
use crate::session::agent_turn::turn_finalize::{finalize_failed_turn, finalize_interrupted_turn};
use crate::session::compaction_budget::{
    measure_in_turn_tokens, should_trigger_background_precompute, total_tokens_from_recorded,
};
use crate::session::compaction_summary::{
    compact_with_budget_ladder, spawn_background_precompute, CompactionOutcome,
};
use crate::session::usage::{RecordedUsage, TurnUsageAccumulator};
use serde_json::Value;

use super::state::{CompactionPolicy, TurnEndpoint, TurnTarget};

pub(crate) async fn run_auto_compaction_or_finalize(
    target: &TurnTarget<'_>,
    ep: &TurnEndpoint<'_>,
    content_parts: &mut Vec<Value>,
    usage_acc: &TurnUsageAccumulator,
    chat_messages: &mut Vec<Value>,
) -> bool {
    match compact_with_budget_ladder(
        ep.client,
        ep.base_url,
        ep.api_key,
        ep.model_id,
        target.session_id,
        target.workspace_dir,
        "auto",
        chat_messages,
    )
    .await
    {
        CompactionOutcome::Succeeded => true,
        CompactionOutcome::Interrupted => {
            finalize_interrupted_turn(
                ep.provider_id,
                ep.model_id,
                target.session_id,
                target.workspace_dir,
                target.assistant_msg_id,
                target.started_ms,
                std::mem::take(content_parts),
                usage_acc,
                "user",
            );
            false
        }
        CompactionOutcome::Failed(err) => {
            finalize_failed_turn(
                ep.provider_id,
                ep.model_id,
                target.session_id,
                target.workspace_dir,
                target.assistant_msg_id,
                target.started_ms,
                std::mem::take(content_parts),
                usage_acc,
                None,
                "compaction",
                &err,
                false,
                None,
            );
            false
        }
    }
}

pub(crate) async fn maybe_compact_in_turn(
    step: usize,
    policy: CompactionPolicy,
    target: &TurnTarget<'_>,
    ep: &TurnEndpoint<'_>,
    content_parts: &mut Vec<Value>,
    usage_acc: &TurnUsageAccumulator,
    chat_messages: &mut Vec<Value>,
    last_usage_slot: &mut Option<RecordedUsage>,
    cycle_start_tokens: &mut usize,
) -> bool {
    let est_tokens = crate::session::compaction::total_history_tokens(chat_messages);
    if step > 0
        && policy.auto_enabled
        && policy.ceiling != usize::MAX
        && measure_in_turn_tokens(last_usage_slot.as_ref(), chat_messages) >= policy.ceiling
    {
        if !run_auto_compaction_or_finalize(target, ep, content_parts, usage_acc, chat_messages)
            .await
        {
            return false;
        }
        *last_usage_slot = None;
        *cycle_start_tokens = 0;
    } else if policy.context_limit > 0
        && (est_tokens > policy.context_limit.saturating_mul(95) / 100
            || (!policy.auto_enabled
                && crate::session::compaction::should_compact(chat_messages, policy.context_limit)))
    {
        *chat_messages = crate::session::compaction::emergency_compact_messages(chat_messages);
    }
    true
}

pub(crate) fn maybe_spawn_background_precompute(
    policy: CompactionPolicy,
    step_usage: Option<&RecordedUsage>,
    cycle_start_tokens: usize,
    target: &TurnTarget<'_>,
    ep: &TurnEndpoint<'_>,
    chat_messages: &[Value],
    msg: &Value,
) {
    if !(policy.background_enabled && policy.auto_enabled) {
        return;
    }
    if let Some(total_step_tokens) = step_usage.and_then(total_tokens_from_recorded) {
        if should_trigger_background_precompute(
            total_step_tokens,
            cycle_start_tokens,
            policy.ceiling,
        ) {
            let mut bg_msgs = chat_messages.to_vec();
            bg_msgs.push(msg.clone());
            spawn_background_precompute(
                ep.client.clone(),
                ep.base_url.to_string(),
                ep.api_key.to_string(),
                ep.model_id.to_string(),
                target.session_id.to_string(),
                bg_msgs,
            );
        }
    }
}
