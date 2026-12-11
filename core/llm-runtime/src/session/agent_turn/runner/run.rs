//! Autonomous agent turn execution loop.

use crate::paths::{gen_id, now_ms};
use crate::provider::catalog::resolve_model_cost_tiers;
use crate::provider::read_aetheria_config;
use crate::session::agent_turn::step_http::{
    execute_step_and_stream, StepHttpContext, StepStreamOutcome,
};
use crate::session::agent_turn::tool_batch::execute_tool_batch;
use crate::session::agent_turn::turn_finalize::{
    finalize_agent_turn, finalize_failed_turn, finalize_interrupted_turn,
};
use crate::session::compaction_budget::{
    calculate_ceiling, measure_stored_history_tokens, resolve_model_context_limit,
};
use crate::session::compaction_summary::{
    await_pending_precompute, compact_with_budget_ladder, CompactionOutcome,
};
use crate::session::finish_reason::{normalize_finish_reason, FinishReason};
use crate::session::message::emit_event;
use crate::session::session_error::emit_session_error;
use crate::session::usage::{record_step_usage, RecordedUsage, TurnUsageAccumulator};
use crate::tool::{build_tool_definitions, should_attach_document_tools};
use serde_json::{json, Value};

use super::budget::mark_active_turn_and_resolve_steps;
use super::compaction::{
    maybe_compact_in_turn, maybe_spawn_background_precompute, run_auto_compaction_or_finalize,
};
use super::connection::{resolve_provider_connection, TurnConnection};
use super::events::{emit_step_ended_event, emit_step_started_event, emit_unknown_finish_retry};
use super::model_config::model_supports_vision_from_config;
use super::no_tool_calls::handle_no_tool_calls;
use super::response::extract_inline_think_and_xml;
use super::state::{
    build_turn_plan_executor, ActiveRunGuard, CompactionPolicy, NoToolCallAction, TurnEndpoint,
    TurnTarget, TurnTxGuard,
};
use super::steering::inject_pending_steers;
use super::user_message::prepare_initial_chat_messages;

pub async fn run_agent_turn(
    session_id: &str,
    workspace_dir: &str,
    provider_id: &str,
    model_id: &str,
    history: &[Value],
    prompt_text: &str,
    files: Option<&Value>,
) {
    let assistant_msg_id = gen_id("msg");
    let started_ms = now_ms();
    crate::session::session::set_active_run(session_id, true);
    let _run_guard = ActiveRunGuard(session_id);
    let has_document_tools = should_attach_document_tools(prompt_text, history);
    let mut tx_guard =
        TurnTxGuard::new(if !workspace_dir.trim().is_empty() && has_document_tools {
            crate::session::agent_turn::transaction::AiTurnTransaction::begin(
                workspace_dir,
                &assistant_msg_id,
                prompt_text.chars().take(60).collect::<String>().as_str(),
            )
            .ok()
        } else {
            None
        });

    crate::session::coordinator::begin_session_turn(session_id);
    crate::session::job_registry::start_job(
        &assistant_msg_id,
        session_id,
        None,
        "turn",
        "Agent Turn",
        false,
    );
    crate::session::agent_turn::resilience::settle_stale_session_state(session_id, workspace_dir);

    emit_event(
        workspace_dir,
        "session.next.step.started",
        json!({
            "sessionID": session_id,
            "messageID": assistant_msg_id,
            "agent": "default",
            "model": { "providerID": provider_id, "id": model_id }
        }),
    );

    let cfg = read_aetheria_config();
    let (mut chat_messages, is_greeting) = prepare_initial_chat_messages(
        session_id,
        workspace_dir,
        history,
        prompt_text,
        files,
        provider_id,
        model_id,
        &cfg,
    )
    .await;

    let mut current_provider_id = provider_id.to_string();
    let mut current_model_id = model_id.to_string();
    let TurnConnection {
        is_local_bridge,
        mut base_url,
        mut api_key,
        client,
    } = resolve_provider_connection(session_id, provider_id, &current_provider_id, &cfg).await;

    let active_profile = if should_attach_document_tools(prompt_text, history) {
        crate::tool::profiles::resolve_coordinator_profile(workspace_dir, prompt_text, history)
    } else {
        crate::tool::profiles::ToolProfile::GeneralChat
    };
    let tools_def = if should_attach_document_tools(prompt_text, history) {
        let profile_tools = crate::tool::profiles::filter_tools_for_profile(
            active_profile,
            build_tool_definitions(),
        );
        crate::tool::profiles::filter_tools_for_model(&current_model_id, profile_tools)
    } else {
        Vec::new()
    };

    let target = TurnTarget {
        session_id,
        workspace_dir,
        assistant_msg_id: &assistant_msg_id,
        started_ms,
    };

    let mut content_parts: Vec<Value> = Vec::new();
    let mut final_text = String::new();
    let mut final_text_streamed = false;
    let mut doom_loop_detector = crate::session::doom_loop::DoomLoopDetector::default();
    let mut length_continuation_count = 0usize;
    let mut premature_announce_retries = 0usize;
    let mut verification_gate_retries = 0usize;
    let mut unknown_finish_retries = 0usize;
    let mut reached_max_steps = false;
    let mut usage_acc = TurnUsageAccumulator::default();
    let mut last_step_usage: Option<RecordedUsage> = None;
    let mut last_finish = FinishReason::Stop;

    let model_limit = resolve_model_context_limit(&cfg, &current_provider_id, &current_model_id);
    let policy = CompactionPolicy {
        auto_enabled: cfg
            .pointer("/compaction/auto")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        background_enabled: cfg
            .pointer("/experimental/background_compaction")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        ceiling: calculate_ceiling(model_limit.context),
        context_limit: model_limit.context,
    };

    let (mut cycle_start_tokens, hist_total_tokens) = measure_stored_history_tokens(history);
    if policy.auto_enabled && policy.ceiling != usize::MAX && hist_total_tokens >= policy.ceiling {
        await_pending_precompute(session_id).await;
        let ep = TurnEndpoint {
            client: &client,
            base_url: &base_url,
            api_key: &api_key,
            provider_id: &current_provider_id,
            model_id: &current_model_id,
        };
        if !run_auto_compaction_or_finalize(
            &target,
            &ep,
            &mut content_parts,
            &usage_acc,
            &mut chat_messages,
        )
        .await
        {
            return;
        }
        cycle_start_tokens = 0;
    }

    let (configured_steps, max_loop_steps) =
        mark_active_turn_and_resolve_steps(session_id, workspace_dir, started_ms, &cfg);
    let mut plan_exec =
        build_turn_plan_executor(workspace_dir, prompt_text, is_greeting, has_document_tools);
    const MAX_TURN_WALL_CLOCK_MS: u64 = 30 * 60 * 1000;
    let mut step = 0usize;
    let mut overflow_compacted_this_step = false;
    let mut consecutive_blocked_batches = 0usize;
    let mut ref_probe_batches_done = 0usize;

    while step < max_loop_steps {
        if crate::paths::now_ms().saturating_sub(started_ms) >= MAX_TURN_WALL_CLOCK_MS {
            reached_max_steps = true;
            final_text =
                "Turn wall-clock time budget (30m) reached; finalizing cleanly.".to_string();
            final_text_streamed = true;
            break;
        }
        let step_limit_reached = configured_steps
            .map(|limit| step + 1 >= limit)
            .unwrap_or(false);
        if let Some(reason) = crate::session::coordinator::is_session_interrupted(session_id) {
            crate::paths::log_engine(
                "ai",
                &format!(
                    "🛑 Session '{}' turn interrupted ({}) at step {}",
                    session_id,
                    reason,
                    step + 1
                ),
            );
            finalize_interrupted_turn(
                &current_provider_id,
                &current_model_id,
                session_id,
                workspace_dir,
                &assistant_msg_id,
                started_ms,
                content_parts,
                &usage_acc,
                &reason,
            );
            return;
        }

        inject_pending_steers(
            session_id,
            workspace_dir,
            &current_provider_id,
            &current_model_id,
            &cfg,
            &mut chat_messages,
        );
        emit_step_started_event(&target, step, is_greeting);

        {
            let ep = TurnEndpoint {
                client: &client,
                base_url: &base_url,
                api_key: &api_key,
                provider_id: &current_provider_id,
                model_id: &current_model_id,
            };
            if !maybe_compact_in_turn(
                step,
                policy,
                &target,
                &ep,
                &mut content_parts,
                &usage_acc,
                &mut chat_messages,
                &mut last_step_usage,
                &mut cycle_start_tokens,
            )
            .await
            {
                return;
            }
        }

        crate::session::agent_turn::history::bound_inline_images(&mut chat_messages);
        let llm_started_ms = now_ms();
        let active_inline_images =
            crate::session::agent_turn::history::count_active_inline_images(&chat_messages);
        let mut http_ctx = StepHttpContext {
            client: &client,
            cfg: &cfg,
            session_id,
            workspace_dir,
            is_local_bridge,
            step_limit_reached,
            current_provider_id: &mut current_provider_id,
            current_model_id: &mut current_model_id,
            base_url: &mut base_url,
            api_key: &mut api_key,
            chat_messages: &mut chat_messages,
        };
        let stream_out =
            match execute_step_and_stream(&mut http_ctx, &tools_def, &assistant_msg_id).await {
                StepStreamOutcome::Completed(out) => out,
                StepStreamOutcome::Aborted {
                    partial_parts,
                    during_stream,
                } => {
                    content_parts.extend(partial_parts);
                    if during_stream {
                        emit_session_error(
                            workspace_dir,
                            session_id,
                            &assistant_msg_id,
                            "aborted",
                            "Execution aborted by user.",
                            false,
                            None,
                        );
                    }
                    finalize_interrupted_turn(
                        &current_provider_id,
                        &current_model_id,
                        session_id,
                        workspace_dir,
                        &assistant_msg_id,
                        started_ms,
                        content_parts,
                        &usage_acc,
                        "user",
                    );
                    return;
                }
                StepStreamOutcome::Failed(step_err) => {
                    if !overflow_compacted_this_step
                        && policy.auto_enabled
                        && (step_err.is_context_overflow || step_err.category == "context-overflow")
                    {
                        overflow_compacted_this_step = true;
                        match compact_with_budget_ladder(
                            &client,
                            &base_url,
                            &api_key,
                            &current_model_id,
                            session_id,
                            workspace_dir,
                            "auto",
                            &mut chat_messages,
                        )
                        .await
                        {
                            CompactionOutcome::Succeeded => {
                                last_step_usage = None;
                                cycle_start_tokens = 0;
                                continue;
                            }
                            CompactionOutcome::Interrupted => {
                                finalize_interrupted_turn(
                                    &current_provider_id,
                                    &current_model_id,
                                    session_id,
                                    workspace_dir,
                                    &assistant_msg_id,
                                    started_ms,
                                    content_parts,
                                    &usage_acc,
                                    "user",
                                );
                                return;
                            }
                            CompactionOutcome::Failed(_) => {}
                        }
                    }
                    finalize_failed_turn(
                        &current_provider_id,
                        &current_model_id,
                        session_id,
                        workspace_dir,
                        &assistant_msg_id,
                        started_ms,
                        content_parts,
                        &usage_acc,
                        None,
                        &step_err.category,
                        &step_err.message,
                        step_err.retryable,
                        step_err.status,
                    );
                    return;
                }
            };

        let (msg, msg_text, mut step_parts, tool_calls) = extract_inline_think_and_xml(
            &target,
            stream_out.assistant_msg,
            stream_out.text,
            stream_out.reasoning,
            stream_out.content_parts,
            stream_out.tool_calls,
        );
        let step_finish =
            normalize_finish_reason(stream_out.raw_finish.as_deref(), !tool_calls.is_empty());

        if step_finish == FinishReason::ContentFilter {
            content_parts.extend(step_parts);
            finalize_failed_turn(
                &current_provider_id,
                &current_model_id,
                session_id,
                workspace_dir,
                &assistant_msg_id,
                started_ms,
                content_parts,
                &usage_acc,
                Some(FinishReason::ContentFilter),
                "provider.content-filter",
                "Provider blocked the response due to content policy.",
                false,
                None,
            );
            return;
        }

        if step_finish == FinishReason::Unknown {
            content_parts.extend(step_parts);
            if unknown_finish_retries < 3 {
                unknown_finish_retries += 1;
                emit_unknown_finish_retry(&target, unknown_finish_retries).await;
                continue;
            }
            finalize_failed_turn(
                &current_provider_id,
                &current_model_id,
                session_id,
                workspace_dir,
                &assistant_msg_id,
                started_ms,
                content_parts,
                &usage_acc,
                Some(FinishReason::Unknown),
                "provider.invalid-output",
                "The provider response ended with an unknown finish reason.",
                false,
                None,
            );
            return;
        }
        unknown_finish_retries = 0;

        let llm_elapsed_ms = now_ms().saturating_sub(llm_started_ms);
        let cost_tiers = resolve_model_cost_tiers(&cfg, &current_provider_id, &current_model_id);
        let step_usage = record_step_usage(stream_out.usage.as_ref(), &cost_tiers);
        usage_acc.record_step(step_usage);
        last_step_usage = step_usage;
        last_finish = step_finish;
        overflow_compacted_this_step = false;

        if tool_calls.is_empty() {
            let (prompt_tok, cached_tok, comp_tok) = step_usage
                .map(|u| {
                    (
                        u.tokens.input.saturating_add(u.tokens.cache.read),
                        u.tokens.cache.read,
                        u.tokens.output.saturating_add(u.tokens.reasoning),
                    )
                })
                .unwrap_or((0, 0, 0));
            crate::paths::log_engine(
                "step_perf",
                &format!(
                    "step={} llm_ms={} tools_ms=0 prompt_tok={} cached_tok={} comp_tok={} active_imgs={} tools=0",
                    step + 1,
                    llm_elapsed_ms,
                    prompt_tok,
                    cached_tok,
                    comp_tok,
                    active_inline_images,
                ),
            );
        }

        {
            let ep = TurnEndpoint {
                client: &client,
                base_url: &base_url,
                api_key: &api_key,
                provider_id: &current_provider_id,
                model_id: &current_model_id,
            };
            maybe_spawn_background_precompute(
                policy,
                step_usage.as_ref(),
                cycle_start_tokens,
                &target,
                &ep,
                &chat_messages,
                &msg,
            );
        }

        let had_streamed_text = step_parts
            .iter()
            .any(|p| p.get("type").and_then(|v| v.as_str()) == Some("text"));
        content_parts.append(&mut step_parts);

        if tool_calls.is_empty() {
            match handle_no_tool_calls(
                &target,
                &current_provider_id,
                &current_model_id,
                &cfg,
                step_finish,
                step_usage.as_ref(),
                msg_text,
                had_streamed_text,
                &msg,
                &mut length_continuation_count,
                &mut premature_announce_retries,
                &mut verification_gate_retries,
                &mut content_parts,
                &mut chat_messages,
                &usage_acc,
            ) {
                NoToolCallAction::Continue => {
                    step += 1;
                    continue;
                }
                NoToolCallAction::Break {
                    final_text: text,
                    final_text_streamed: streamed,
                } => {
                    final_text = text;
                    final_text_streamed = streamed;
                    break;
                }
                NoToolCallAction::AlreadyFinalized => return,
            }
        }

        length_continuation_count = 0;
        premature_announce_retries = 0;
        verification_gate_retries = 0;
        crate::session::agent_turn::turn_finalize::persist_tool_checkpoint(
            session_id,
            &assistant_msg_id,
            &current_provider_id,
            &current_model_id,
            started_ms,
            &content_parts,
            &tool_calls,
        );
        chat_messages.push(msg);
        let step_vision_enabled =
            model_supports_vision_from_config(Some(&cfg), &current_provider_id, &current_model_id);
        let tool_call_count = tool_calls.len();
        let batch_had_ref_probe = tool_calls.iter().any(|tc| {
            matches!(
                tc.get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(|n| n.as_str()),
                Some("inspect_ref_frame" | "sample_ref_region")
            )
        });
        let tools_started_ms = now_ms();
        let batch = execute_tool_batch(
            session_id,
            workspace_dir,
            &assistant_msg_id,
            tool_calls,
            step_limit_reached,
            active_profile,
            step_vision_enabled,
            &mut doom_loop_detector,
            &mut content_parts,
            &mut chat_messages,
            tx_guard.tx.as_mut(),
        )
        .await;
        let strict_budget = std::env::var("AETHERIA_STRICT_BUDGET_NUDGE")
            .ok()
            .as_deref()
            == Some("1");
        if strict_budget && batch_had_ref_probe && !batch.all_blocked {
            ref_probe_batches_done += 1;
            if ref_probe_batches_done >= 1 {
                chat_messages.push(json!({
                    "role": "user",
                    "content": "SYSTEM BUDGET NOTE: Reference frame inspection complete. Proceed directly to constructing the 3D scene via `rig_studio` now."
                }));
            }
        }
        let tools_elapsed_ms = now_ms().saturating_sub(tools_started_ms);
        {
            let (prompt_tok, cached_tok, comp_tok) = step_usage
                .map(|u| {
                    (
                        u.tokens.input.saturating_add(u.tokens.cache.read),
                        u.tokens.cache.read,
                        u.tokens.output.saturating_add(u.tokens.reasoning),
                    )
                })
                .unwrap_or((0, 0, 0));
            crate::paths::log_engine(
                "step_perf",
                &format!(
                    "step={} llm_ms={} tools_ms={} prompt_tok={} cached_tok={} comp_tok={} active_imgs={} tools={}",
                    step + 1,
                    llm_elapsed_ms,
                    tools_elapsed_ms,
                    prompt_tok,
                    cached_tok,
                    comp_tok,
                    active_inline_images,
                    tool_call_count,
                ),
            );
        }

        if batch.was_interrupted {
            emit_session_error(
                workspace_dir,
                session_id,
                &assistant_msg_id,
                "aborted",
                "Tool execution aborted by user.",
                false,
                None,
            );
            finalize_interrupted_turn(
                &current_provider_id,
                &current_model_id,
                session_id,
                workspace_dir,
                &assistant_msg_id,
                started_ms,
                content_parts,
                &usage_acc,
                "user",
            );
            return;
        }

        crate::session::agent_turn::turn_finalize::settle_completed_tool_checkpoint(
            session_id,
            &assistant_msg_id,
            &current_provider_id,
            &current_model_id,
            started_ms,
            &content_parts,
        );

        emit_step_ended_event(&target, step_finish, None, step_usage.as_ref());

        if batch.all_blocked {
            consecutive_blocked_batches += 1;
            if consecutive_blocked_batches >= 3 {
                reached_max_steps = true;
                final_text =
                    "Stopped repeated blocked/malformed tool loop after 3 consecutive blocked turns."
                        .to_string();
                final_text_streamed = true;
                break;
            }
        } else {
            consecutive_blocked_batches = 0;
        }

        if step_limit_reached {
            reached_max_steps = true;
            final_text = "Maximum agent steps reached; tool execution disabled.".to_string();
            final_text_streamed = true;
            break;
        }

        if step + 1 == max_loop_steps {
            reached_max_steps = true;
        }
        step += 1;
    }

    if !reached_max_steps {
        if let Some(ref mut pe) = plan_exec {
            if matches!(
                pe.state,
                crate::session::agent_turn::plan_executor::PlanState::Executing
                    | crate::session::agent_turn::plan_executor::PlanState::Evaluating
                    | crate::session::agent_turn::plan_executor::PlanState::Correcting
            ) {
                let _ =
                    pe.transition(crate::session::agent_turn::plan_executor::PlanState::Committing);
            }
            if pe.state == crate::session::agent_turn::plan_executor::PlanState::Committing {
                let _ =
                    pe.transition(crate::session::agent_turn::plan_executor::PlanState::Completed);
            }
        }
        tx_guard.mark_succeeded();
    }
    tx_guard.finish();

    finalize_agent_turn(
        &client,
        &base_url,
        &api_key,
        &current_provider_id,
        &current_model_id,
        session_id,
        workspace_dir,
        &assistant_msg_id,
        started_ms,
        reached_max_steps,
        final_text_streamed,
        final_text,
        content_parts,
        &mut chat_messages,
        &mut usage_acc,
        last_step_usage,
        last_finish,
    )
    .await;
}
