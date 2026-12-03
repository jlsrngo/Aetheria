//! Content & Automation Tools module & Supervised Tool Dispatcher for Nexus.
//! All tool execution is strictly isolated to the active workspace folder.

pub mod apply_patch;
pub mod bash;
pub mod capability;
pub mod catalog;
pub mod codemode;
pub mod edit;
pub mod edit_matchers;
pub mod fetch_web_image;
pub mod film_audio;
pub mod film_feedback;
pub mod film_scaffold;
pub mod film_state;
pub mod glob;
pub mod grep;
pub mod json_repair;
pub mod json_syntax_helpers;
pub mod lsp;
pub mod mesh_process;
pub mod path_guard;
pub mod preview_film;
pub mod profiles;
pub mod project_context;
pub mod question;
pub mod read;
pub mod physics_intent_tool;
pub mod ref_extractor;
pub mod ref_filmstrip;
pub mod ref_probe;
pub mod reference_management;
pub mod reference_search;
pub mod render;
pub mod render_command;
pub mod generate_image;
pub mod image_to_3d;
pub mod rig_blueprint_cmds;
pub mod rig_pipeline_cmds;
pub mod rig_studio;
pub mod sfx;
pub mod skill_inspector;
pub mod skill_manager;
pub mod skill_registry;
pub mod skill_source;
pub mod snapshot;
pub mod step_formatter;
pub mod storyboard;
pub mod storyboard_planner;
pub mod tasks;
pub mod tasks_store;
pub mod todo;
pub mod tool_alias;
pub mod tool_input_repair;
pub mod truncator;
pub mod universal_motion_tool;
pub mod visual_search;
pub mod voicebox;
pub mod webfetch;
pub mod websearch;
pub mod write;

pub use catalog::{
    build_tool_definitions, is_greeting_prompt, register_style_tool_definition,
    should_attach_document_tools,
};
pub use path_guard::resolve_isolated_path;
pub(crate) use path_guard::{resolve_writable_isolated_path, validate_writable_runtime_path};

use serde_json::{json, Value};

fn check_session_tool_permission(session_id: &str, canonical_tool: &str) -> Option<String> {
    let (sess_perms, agent_name) = crate::session::session::with_store(|store| {
        let sess = store.sessions.get(session_id);
        let perms = sess.and_then(|s| s.get("permissions")).cloned();
        let agent = sess
            .and_then(|s| s.get("agent"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        (perms, agent)
    });

    if let Some(rules) = sess_perms.as_ref().and_then(|v| v.as_array()) {
        let mut decision: Option<&str> = None;
        for rule in rules {
            let action = rule.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let matches = action == "*"
                || action == canonical_tool
                || (action == "edit" && matches!(canonical_tool, "edit" | "patch" | "multiedit"))
                || (action == "write" && matches!(canonical_tool, "write" | "write_file" | "create_file"));
            if matches {
                if let Some(eff) = rule.get("effect").and_then(|v| v.as_str()) {
                    decision = Some(eff);
                }
            }
        }
        if decision == Some("deny") {
            return Some(format!(
                "Permission denied: tool '{}' is blocked by session permissions.",
                canonical_tool
            ));
        }
    } else if let Some(obj) = sess_perms.as_ref().and_then(|v| v.as_object()) {
        let eff = obj
            .get(canonical_tool)
            .or_else(|| obj.get("*"))
            .and_then(|v| v.as_str());
        if eff == Some("deny") {
            return Some(format!(
                "Permission denied: tool '{}' is blocked by session permissions.",
                canonical_tool
            ));
        }
    }

    if let Some(agent_id) = agent_name {
        let cfg = crate::provider::read_aetheria_config();
        if let Some(perm_obj) = cfg
            .pointer(&format!("/agent/{}/permission", agent_id))
            .and_then(|v| v.as_object())
        {
            let eff = perm_obj
                .get(canonical_tool)
                .or_else(|| perm_obj.get("*"))
                .and_then(|v| v.as_str());
            if eff == Some("deny") {
                return Some(format!(
                    "Permission denied: tool '{}' is blocked for agent '{}'.",
                    canonical_tool, agent_id
                ));
            }
        }
    }

    None
}

/// Supervised tool execution harness — mirrors OpenCode's `SessionStep.attempt` fiber supervision:
/// 1. Checks cooperative session interruption before launching.
/// 2. Catches any internal Rust panic (`catch_unwind`) so a defective tool never crashes the engine.
/// 3. Enforces per-tool timeout supervision so a hung tool never stalls the turn indefinitely.
pub async fn execute_tool_call(
    session_id: &str,
    assistant_msg_id: &str,
    call_id: &str,
    name: &str,
    arguments: &Value,
    workspace_dir: &str,
) -> Value {
    if let Some(reason) = crate::session::coordinator::is_session_interrupted(session_id) {
        return json!({
            "ok": false,
            "error": format!("Tool execution interrupted ({})", reason),
            "type": "aborted"
        });
    }

    let canonical = json_repair::canonicalize_tool_name(name);
    if let Some(deny_reason) = check_session_tool_permission(session_id, canonical) {
        return json!({
            "ok": false,
            "denied": true,
            "error": deny_reason
        });
    }
    let timeout_secs = match canonical {
        "render_video" | "produce_video" | "film_audio" | "rig_studio" | "task" | "question" => 600,
        _ => 180,
    };

    let started_ms = crate::paths::now_ms();
    let rev_before = crate::session::agent_turn::project_context::compute_workspace_revision(workspace_dir);
    let scope_label = if session_id == "mcp" { "mcp" } else { "session" };

    let fut = execute_tool_call_inner(
        session_id,
        assistant_msg_id,
        call_id,
        canonical,
        arguments,
        workspace_dir,
    );

    let unwind_safe_fut =
        futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(fut));

    let result = match tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        unwind_safe_fut,
    )
    .await
    {
        Ok(Ok(val)) => val,
        Ok(Err(panic_payload)) => {
            let panic_msg = if let Some(s) = panic_payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = panic_payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_string()
            };
            crate::paths::log_engine(
                "tool",
                &format!(
                    "🛑 Caught internal panic in tool '{}': {}",
                    canonical, panic_msg
                ),
            );
            json!({
                "ok": false,
                "error": format!("Tool '{}' encountered an internal error and was safely recovered: {}", canonical, panic_msg),
                "type": "tool.defect"
            })
        }
        Err(_) => {
            crate::paths::log_engine(
                "tool",
                &format!(
                    "⏱️ Tool '{}' timed out after {}s; returning structured error to agent",
                    canonical, timeout_secs
                ),
            );
            json!({
                "ok": false,
                "error": format!("Tool '{}' timed out after {} seconds. Try a lighter operation or smaller batch.", canonical, timeout_secs),
                "type": "tool.timeout"
            })
        }
    };

    capability::record_tool_execution_audit(
        workspace_dir,
        assistant_msg_id,
        canonical,
        scope_label,
        started_ms,
        rev_before,
        &result,
    );
    result
}

async fn execute_tool_call_inner(
    session_id: &str,
    assistant_msg_id: &str,
    call_id: &str,
    name: &str,
    arguments: &Value,
    workspace_dir: &str,
) -> Value {
    match name {
        "film_audio" => film_audio::execute_film_audio(session_id, workspace_dir, arguments).await,
        "get_project_context" | "project_context" | "get_document" => {
            project_context::execute_get_project_context(workspace_dir, arguments)
        }
        "film_scaffold" | "scaffold_film" | "init_film" => {
            film_scaffold::execute_film_scaffold(session_id, workspace_dir, arguments)
        }
        "produce_video" | "storyboard_video" | "build_storyboard_video" => {
            storyboard::execute_produce_video(
                session_id,
                assistant_msg_id,
                call_id,
                workspace_dir,
                arguments,
            )
            .await
        }
        "render_video" | "remotion_render" | "export_video" | "render_nexus_video" => {
            render::execute_render_video_with_progress(
                session_id,
                assistant_msg_id,
                call_id,
                workspace_dir,
                arguments,
            )
            .await
        }
        "capture_film_preview" | "preview_film" | "screenshot_film" => {
            preview_film::execute_capture_film_preview(workspace_dir, arguments).await
        }
        "rig_studio" | "rig_preview" | "rig_qa" | "rig_render" => {
            rig_studio::execute_rig_studio(workspace_dir, arguments).await
        }
        "mesh_process" => mesh_process::execute_mesh_process(workspace_dir, arguments).await,
        "universal_motion" => universal_motion_tool::execute_universal_motion(workspace_dir, arguments),
        "physics_intent" => physics_intent_tool::execute_physics_intent(workspace_dir, arguments),
        "generate_image" => generate_image::execute_generate_image(workspace_dir, arguments).await,
        "image_to_3d" => image_to_3d::execute_image_to_3d(workspace_dir, arguments).await,
        "voicebox_speak" | "voicebox" | "generate_speech" | "tts" => {
            voicebox::execute_voicebox(workspace_dir, arguments).await
        }
        "generate_smart_sfx" | "smart_sfx" | "sfx_cues" | "sfx" => {
            sfx::execute_smart_sfx(workspace_dir, arguments).await
        }
        "extract_video_reference" | "extract_reference" | "ref_extract" => {
            ref_extractor::execute_ref_extractor(workspace_dir, arguments).await
        }
        "read_filmstrip" => ref_filmstrip::execute_read_filmstrip(workspace_dir, arguments),
        "inspect_ref_frame" | "probe_ref_frame" => {
            ref_probe::execute_inspect_ref_frame(workspace_dir, arguments).await
        }
        "sample_ref_region" | "sample_ref_pixels" => {
            ref_probe::execute_sample_ref_region(workspace_dir, arguments).await
        }
        "visual_search" | "search_visual" | "find_visual_reference" => {
            visual_search::execute_visual_search(workspace_dir, arguments)
        }
        "add_reference" | "get_reference" | "set_reference_info" | "get_style_rules" => {
            reference_management::execute(workspace_dir, name, arguments)
        }
        "search_references" => reference_search::execute_search_references(workspace_dir, arguments),
        "plugin_install" | "install_agent_skill" | "install_skill" | "install_plugin" => {
            skill_manager::execute_install_plugin(workspace_dir, arguments).await
        }
        "plugin_list" | "list_agent_skills" | "list_skills" | "list_plugins" => {
            skill_manager::execute_list_plugins(workspace_dir)
        }
        "plugin_toggle" | "toggle_plugin" => {
            skill_manager::execute_toggle_plugin(workspace_dir, arguments)
        }
        "plugin_update" | "update_plugin" => {
            skill_manager::execute_update_plugin(workspace_dir, arguments).await
        }
        "plugin_uninstall" | "remove_plugin" | "uninstall_plugin" => {
            skill_manager::execute_uninstall_plugin(workspace_dir, arguments).await
        }
        "read" | "read_file" => read::execute_read(workspace_dir, arguments),
        "write" | "write_file" | "create_file" => {
            write::execute_write(session_id, workspace_dir, arguments)
        }
        "edit" | "edit_file" => edit::execute_edit(session_id, workspace_dir, arguments),
        "apply_patch" | "patch" => {
            apply_patch::execute_apply_patch(session_id, workspace_dir, arguments)
        }
        "webfetch" | "fetch_url" => webfetch::execute_webfetch(arguments).await,
        "lsp" | "diagnostics" => lsp::execute_lsp(workspace_dir, arguments),
        "snapshot" | "rollback" => snapshot::execute_snapshot(workspace_dir, arguments),
        "codemode" | "run_script" => {
            codemode::execute_codemode(session_id, workspace_dir, arguments).await
        }
        "glob" | "list_files" | "list_directory" => glob::execute_glob(workspace_dir, arguments),
        "grep" | "search" | "search_files" => grep::execute_grep(workspace_dir, arguments),
        "todowrite" | "todo" => todo::execute_todowrite(session_id, workspace_dir, arguments),
        "websearch" => websearch::execute_websearch(arguments).await,
        "fetch_web_image" | "download_image" | "search_image" => {
            fetch_web_image::execute_fetch_web_image(workspace_dir, arguments).await
        }
        "question" => {
            question::execute_question(
                session_id,
                assistant_msg_id,
                call_id,
                workspace_dir,
                arguments,
            )
            .await
        }
        "manage_operational_tasks" | "manage_tasks" | "update_task_status" | "complete_subtask" => {
            tasks::execute_manage_tasks(session_id, workspace_dir, arguments)
        }
        "bash" | "shell" | "terminal" => bash::execute_bash(session_id, workspace_dir, arguments).await,
        "task" | "Task" | "spawn_subagent" | "delegate_task" | "delegate_subagent" | "run_subagent" => {
            let fut: std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + '_>> =
                Box::pin(crate::session::agent_turn::subagent::execute_subagent(
                    session_id,
                    workspace_dir,
                    arguments,
                ));
            fut.await
        }
        "register_motion_style" | "register_style" | "add_style" | "add_skill" => {
            let name = arguments.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let raw_file_path = arguments
                .get("file_path")
                .or_else(|| arguments.get("filePath"))
                .and_then(|v| v.as_str());
            let raw_draft_dir = arguments
                .get("draft_dir")
                .or_else(|| arguments.get("draftDir"))
                .and_then(|v| v.as_str());
            let desc = arguments.get("description").and_then(|v| v.as_str());
            let content = arguments.get("content").and_then(|v| v.as_str());
            let origin = arguments.get("origin").and_then(|v| v.as_str());
            let source_video = arguments
                .get("source_video")
                .or_else(|| arguments.get("sourceVideo"))
                .and_then(|v| v.as_str());
            let files: Option<Vec<crate::studio::styles::SkillPackageFile>> = arguments
                .get("files")
                .and_then(|v| serde_json::from_value(v.clone()).ok());

            let resolved_draft_dir = match raw_draft_dir {
                Some(raw) if !raw.trim().is_empty() => {
                    match path_guard::resolve_isolated_path(workspace_dir, raw) {
                        Ok(p) => Some(p.to_string_lossy().to_string()),
                        Err(e) => return json!({ "success": false, "error": e }),
                    }
                }
                _ => None,
            };
            let resolved_file_path = match raw_file_path {
                Some(raw) if !raw.trim().is_empty() => {
                    match path_guard::resolve_isolated_path(workspace_dir, raw) {
                        Ok(p) => Some(p.to_string_lossy().to_string()),
                        Err(e) => return json!({ "success": false, "error": e }),
                    }
                }
                _ => None,
            };

            match crate::studio::styles::register_skill_package_with_meta(
                name,
                resolved_file_path.as_deref(),
                resolved_draft_dir.as_deref(),
                content,
                desc,
                origin,
                source_video,
                files.as_deref(),
            ) {
                Ok(style) => json!({
                    "success": true,
                    "skill": style.clone(),
                    "style": style.clone(),
                    "command": style.command,
                    "message": format!("Skill '{}' successfully registered to .aetheria/skills/! Available as {}", style.name, style.command)
                }),
                Err(e) => json!({ "success": false, "error": e }),
            }
        }
        "delete_motion_style" | "delete_style" | "delete_skill" | "remove_skill" => {
            let name = arguments
                .get("name")
                .or_else(|| arguments.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match crate::studio::styles::delete_skill_internal(name) {
                Ok(slug) => json!({
                    "success": true,
                    "deletedId": slug,
                    "message": format!("Custom skill '/{}' deleted from .aetheria/skills/.", slug)
                }),
                Err(err) => json!({
                    "success": false,
                    "error": err.message()
                }),
            }
        }
        _ => json!({
            "ok": false,
            "error": format!(
                "Unknown tool '{}'. Use one of: read, edit, write, apply_patch, glob, grep, bash, codemode, film_scaffold, film_audio, preview_film, render_video, task.",
                name
            )
        }),
    }
}
