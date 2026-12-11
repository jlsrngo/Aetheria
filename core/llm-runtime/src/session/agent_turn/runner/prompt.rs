//! System-prompt resolution and standalone stage attachment detection.
use crate::session::agent_turn::context::{
    assemble_static_system_prompt_for_turn, render_turn_context_and_skills_blocks,
};
use serde_json::{json, Value};

pub(crate) fn resolve_session_system_prompt(
    session_id: &str,
    workspace_dir: &str,
    prompt_text: &str,
    model_id: &str,
    is_greeting: bool,
) -> String {
    let frozen_hit = if !is_greeting && !workspace_dir.trim().is_empty() {
        crate::session::session::with_store(|store| {
            let sess = store.sessions.get(session_id)?;
            let matches_ws =
                sess.get("frozenSystemWorkspace").and_then(Value::as_str) == Some(workspace_dir);
            let matches_model =
                sess.get("frozenSystemModel").and_then(Value::as_str) == Some(model_id);
            if matches_ws && matches_model {
                sess.get("frozenSystemPrompt")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            } else {
                None
            }
        })
    } else {
        None
    };
    let mut base_prompt = if let Some(cached) = frozen_hit {
        cached
    } else {
        let computed = crate::session::agent_turn::context::optimize_system_prompt_for_model(
            assemble_static_system_prompt_for_turn(workspace_dir, prompt_text),
            model_id,
        );
        if !is_greeting && !workspace_dir.trim().is_empty() {
            crate::session::session::with_store(|store| {
                if let Some(sess) = store.sessions.get_mut(session_id) {
                    sess["frozenSystemPrompt"] = json!(computed);
                    sess["frozenSystemWorkspace"] = json!(workspace_dir);
                    sess["frozenSystemModel"] = json!(model_id);
                }
            });
        }
        computed
    };
    let fresh_blocks = render_turn_context_and_skills_blocks(workspace_dir, prompt_text);
    if !fresh_blocks.is_empty() {
        base_prompt.push_str("\n\n");
        base_prompt.push_str(&fresh_blocks);
    }
    base_prompt
}

pub(crate) fn first_html_or_svg_attachment_name(files: Option<&Value>) -> Option<String> {
    let arr = files?.as_array()?;
    for item in arr {
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let uri = item
            .get("uri")
            .or_else(|| item.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mime = item.get("mime").and_then(|v| v.as_str()).unwrap_or("");
        if crate::session::agent_turn::vision::is_standalone_html_or_svg_attachment(name, uri, mime)
        {
            if !name.trim().is_empty() {
                return Some(name.trim().to_string());
            }
            return Some("uploaded-stage.html".to_string());
        }
    }
    None
}
