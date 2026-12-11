//! Initial chat-history assembly and user-message construction.
use crate::session::agent_turn::context::{
    resolve_mentioned_files, resolve_reference_report_for_prompt, resolve_voice_preset_command,
};
use crate::session::agent_turn::vision::{
    find_ffmpeg_bin, process_attached_files, process_attached_files_and_blueprints,
};
use crate::session::compaction_budget::resolve_model_context_limit;
use crate::session::message::emit_event;
use crate::tool::is_greeting_prompt;
use serde_json::{json, Value};

use super::model_config::model_supports_vision_from_config;
use super::prompt::{first_html_or_svg_attachment_name, resolve_session_system_prompt};

pub(crate) async fn prepare_initial_chat_messages(
    session_id: &str,
    workspace_dir: &str,
    history: &[Value],
    prompt_text: &str,
    files: Option<&Value>,
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
) -> (Vec<Value>, bool) {
    if !workspace_dir.trim().is_empty() {
        let ws_path = std::path::Path::new(workspace_dir);
        let is_first_session_turn = !history
            .iter()
            .any(|m| m.get("type").and_then(|v| v.as_str()) == Some("assistant"));
        if crate::film::project_registry::has_active_project_selection(ws_path)
            || crate::film::project_registry::is_new_video_creation_prompt(prompt_text)
        {
            if let Some(html_name) = first_html_or_svg_attachment_name(files) {
                let _ = crate::film::project_registry::ensure_project_for_uploaded_file(
                    ws_path, &html_name,
                );
            } else if is_first_session_turn
                && !is_greeting_prompt(prompt_text)
                && !crate::film::project_registry::is_revision_or_style_adjustment_prompt(
                    prompt_text,
                )
            {
                let _ =
                    crate::film::project_registry::ensure_project_for_prompt(ws_path, prompt_text);
            }
        }
    }
    let is_greeting = is_greeting_prompt(prompt_text);
    let sys_prompt = resolve_session_system_prompt(
        session_id,
        workspace_dir,
        prompt_text,
        model_id,
        is_greeting,
    );
    let initial_limit = resolve_model_context_limit(cfg, provider_id, model_id);
    let (effective_history, was_compacted) =
        crate::session::compaction::compact_session_history(history, initial_limit.context);
    if was_compacted {
        crate::paths::log_engine(
            "session",
            &format!(
                "📦 Session context compacted: {} turns summarized to preserve context window",
                history.len()
            ),
        );
        emit_event(
            workspace_dir,
            "session.compacted",
            json!({
                "sessionID": session_id,
                "originalTurns": history.len(),
                "compactedTurns": effective_history.len()
            }),
        );
    }

    let history_supports_vision =
        model_supports_vision_from_config(Some(cfg), provider_id, model_id);
    let mut chat_messages = crate::session::agent_turn::history::build_chat_messages_with_options(
        &effective_history,
        &sys_prompt,
        history_supports_vision,
    );
    let ffmpeg_bin = find_ffmpeg_bin();
    let (mut extra_context, attached_images) =
        process_attached_files_and_blueprints(workspace_dir, files, ffmpeg_bin.as_deref()).await;

    let lower_prompt = prompt_text.trim().to_lowercase();
    if !is_greeting {
        extra_context.extend(resolve_mentioned_files(workspace_dir, prompt_text));
        if let Some(audio_ctx) = resolve_voice_preset_command(prompt_text) {
            extra_context.push(audio_ctx);
        }
        let has_media_attachments = files.and_then(|f| f.as_array()).is_some_and(|arr| {
            arr.iter().any(|item| {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let uri = item
                    .get("uri")
                    .or_else(|| item.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let mime = item.get("mime").and_then(|v| v.as_str()).unwrap_or("");
                !crate::session::agent_turn::vision::is_text_or_code_attachment(name, uri, mime)
            })
        });
        let wants_reference = lower_prompt.contains("/ref")
            || lower_prompt.contains("reference")
            || lower_prompt.contains("referensi")
            || lower_prompt.contains("clone")
            || lower_prompt.contains("mirip")
            || lower_prompt.contains("samakan")
            || lower_prompt.contains("tiru")
            || lower_prompt.contains("ikuti")
            || lower_prompt.contains("blueprint")
            || lower_prompt.contains("video preset")
            || has_media_attachments
            || !attached_images.is_empty();
        let already_injected_ref_report = chat_messages.iter().any(|m| match m.get("content") {
            Some(Value::String(s)) => {
                s.contains("[Active Video Reference Blueprint")
                    || s.contains("[Active Video Reference Analysis")
            }
            Some(Value::Array(arr)) => arr.iter().any(|item| {
                item.get("text").and_then(|v| v.as_str()).is_some_and(|t| {
                    t.contains("[Active Video Reference Blueprint")
                        || t.contains("[Active Video Reference Analysis")
                })
            }),
            _ => false,
        });
        if wants_reference && !already_injected_ref_report {
            if let Some(ref_report) =
                resolve_reference_report_for_prompt(workspace_dir, prompt_text)
            {
                extra_context.push(ref_report);
            }
        }
    }

    let user_msg = build_user_message_from_preextracted_with_vision_fallback(
        provider_id,
        model_id,
        cfg,
        prompt_text,
        extra_context,
        attached_images,
    )
    .await;
    chat_messages.push(user_msg);
    crate::session::agent_turn::history::bound_inline_images(&mut chat_messages);

    (chat_messages, is_greeting)
}

fn assemble_user_message_from_parts(
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    prompt_text: &str,
    mut context_additions: Vec<String>,
    image_urls: Vec<String>,
    has_auto_vision_caption: bool,
) -> Value {
    let model_supports_vision = model_supports_vision_from_config(Some(cfg), provider_id, model_id);

    if !image_urls.is_empty() && !model_supports_vision {
        if has_auto_vision_caption {
            context_additions.push(format!(
                "[TEXT-ONLY MODEL NOTICE: Active model '{model_id}' did NOT receive raw reference image frames directly — rely only on the auto vision breakdown and extracted blueprint metadata above. Explicitly state any unverified visual/OCR details rather than guessing.]"
            ));
        } else {
            context_additions.push(format!(
                "[SYSTEM NOTICE: Active model '{model_id}' is text-only and CANNOT receive raw image attachments directly. \
                 Instead of giving up or guessing, inspect extracted `style.json`/`ref_report.md` and use `codemode` to numerically inspect the saved reference image(s) in `ref/` \
                 (extract dimensions, 5 dominant hex colors, and average brightness/contrast). Report measured limitations honestly if visual/OCR inspection is incomplete, and inform the user they can switch to a vision-capable model \
                 (e.g. Gemini, Claude, GPT-4o/5, GLM-4.6V, Kimi, Qwen-VL, or Kiro Auto) for full semantic visual inspection.]"
            ));
        }
    }

    let enriched_user_text = if context_additions.is_empty() {
        prompt_text.to_string()
    } else {
        format!("{}\n\n{}", prompt_text, context_additions.join("\n\n"))
    };

    if !image_urls.is_empty() && model_supports_vision {
        let mut user_parts = vec![json!({ "type": "text", "text": enriched_user_text })];
        for img_url in &image_urls {
            user_parts.push(json!({ "type": "image_url", "image_url": { "url": img_url } }));
        }
        json!({ "role": "user", "content": user_parts })
    } else {
        json!({ "role": "user", "content": enriched_user_text })
    }
}

pub(crate) fn build_user_message_with_attachments(
    workspace_dir: &str,
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    prompt_text: &str,
    files: Option<&Value>,
    ffmpeg_bin: Option<&std::path::Path>,
    extra_context: Vec<String>,
    extra_image_urls: Vec<String>,
) -> Value {
    let (file_transcriptions, mut image_urls) =
        process_attached_files(workspace_dir, files, ffmpeg_bin);
    image_urls.extend(extra_image_urls);
    let mut context_additions = file_transcriptions;
    context_additions.extend(extra_context);
    assemble_user_message_from_parts(
        provider_id,
        model_id,
        cfg,
        prompt_text,
        context_additions,
        image_urls,
        false,
    )
}

async fn build_user_message_from_preextracted_with_vision_fallback(
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    prompt_text: &str,
    mut context_additions: Vec<String>,
    image_urls: Vec<String>,
) -> Value {
    let mut has_caption = false;
    if !image_urls.is_empty()
        && !model_supports_vision_from_config(Some(cfg), provider_id, model_id)
    {
        if let Some((vision_model, caption)) =
            crate::session::agent_turn::vision_caption::describe_images_with_available_vision_model(
                &image_urls,
            )
            .await
        {
            has_caption = true;
            context_additions.push(format!(
                "[AUTO VISION INSPECTION (model: {vision_model}) — Use this exact visual breakdown of the attached reference image(s) to build the requested subject/shapes accurately rather than guessing from colors alone]:\n{caption}"
            ));
        }
    }

    assemble_user_message_from_parts(
        provider_id,
        model_id,
        cfg,
        prompt_text,
        context_additions,
        image_urls,
        has_caption,
    )
}
