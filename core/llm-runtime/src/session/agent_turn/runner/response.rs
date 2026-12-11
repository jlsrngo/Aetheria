//! Inline `<think>` extraction and XML tool-call recovery.
use crate::paths::gen_id;
use crate::session::agent_turn::xml_tool_parser::extract_xml_tool_calls;
use crate::session::message::emit_event;
use serde_json::{json, Value};

use super::state::TurnTarget;

pub(crate) fn extract_inline_think_and_xml(
    target: &TurnTarget<'_>,
    mut msg: Value,
    mut msg_text: String,
    mut msg_reasoning: String,
    mut step_parts: Vec<Value>,
    mut tool_calls: Vec<Value>,
) -> (Value, String, Vec<Value>, Vec<Value>) {
    if msg_reasoning.is_empty() {
        if let Some(s_idx) = msg_text.find("<think>") {
            if let Some(e_rel) = msg_text[s_idx + 7..].find("</think>") {
                let e_idx = s_idx + 7 + e_rel;
                let inline_thought = msg_text[s_idx + 7..e_idx].trim();
                if !inline_thought.is_empty() {
                    msg_reasoning.push_str(inline_thought);
                    let r_part_id = gen_id("rsn");
                    emit_event(
                        target.workspace_dir,
                        "session.next.reasoning.ended",
                        json!({
                            "sessionID": target.session_id,
                            "messageID": target.assistant_msg_id,
                            "id": r_part_id,
                            "text": msg_reasoning,
                        }),
                    );
                    step_parts.insert(
                        0,
                        json!({
                            "type": "reasoning",
                            "id": r_part_id,
                            "text": msg_reasoning,
                        }),
                    );
                }
                msg_text = format!("{}{}", &msg_text[..s_idx], &msg_text[e_idx + 8..])
                    .trim()
                    .to_string();
                msg["content"] = Value::String(msg_text.clone());
            }
        }
    }

    if tool_calls.is_empty() && msg_text.contains("<invoke ") {
        tool_calls = extract_xml_tool_calls(&mut msg_text);
        msg["content"] = Value::String(msg_text.clone());
        if !tool_calls.is_empty() {
            msg["tool_calls"] = Value::Array(tool_calls.clone());
        }
    }

    (msg, msg_text, step_parts, tool_calls)
}
