//! Mid-turn user steer injection and queued-input persistence.
use crate::session::agent_turn::vision::find_ffmpeg_bin;
use serde_json::{json, Value};

use super::user_message::build_user_message_with_attachments;

pub(crate) fn push_steer_items_to_chat(
    session_id: &str,
    workspace_dir: &str,
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    steers: Vec<crate::session::coordinator::InboxItem>,
    chat_messages: &mut Vec<Value>,
) {
    let ffmpeg_bin = find_ffmpeg_bin();
    for steer in steers {
        crate::session::agent_turn::subagent_store::persist_synthetic_subagent_notice_in_store(
            session_id,
            &steer.text,
        );
        if steer.text.contains("<subagent-notification ") && steer.files.is_none() {
            chat_messages.push(json!({
                "role": "user",
                "content": steer.text
            }));
            continue;
        }
        let formatted_text = if steer.text.contains("<subagent-notification ") {
            steer.text
        } else {
            format!("[Mid-Turn User Steer]: {}", steer.text)
        };
        let files_val = steer.files.map(Value::Array);
        let msg = build_user_message_with_attachments(
            workspace_dir,
            provider_id,
            model_id,
            cfg,
            &formatted_text,
            files_val.as_ref(),
            ffmpeg_bin.as_deref(),
            Vec::new(),
            Vec::new(),
        );
        chat_messages.push(msg);
    }
}

pub(crate) fn inject_pending_steers(
    session_id: &str,
    workspace_dir: &str,
    provider_id: &str,
    model_id: &str,
    cfg: &Value,
    chat_messages: &mut Vec<Value>,
) {
    let steers = crate::session::coordinator::drain_pending_steers(session_id);
    if !steers.is_empty() {
        push_steer_items_to_chat(
            session_id,
            workspace_dir,
            provider_id,
            model_id,
            cfg,
            steers,
            chat_messages,
        );
    }
}
