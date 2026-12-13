//! LLM Compositor/VSE Director contract (`compositor_director`, K-CMP18).
//!
//! Lets the agent assemble and validate a branching compositor DAG,
//! a VSE `StripStack`, and production mastering settings, then attach
//! the DAG to a registered `UnifiedScene` (rendering then applies it
//! per frame through `render_video`'s `compositorDag`). Validation
//! is strict: malformed graphs/stacks/settings return `[CHECK]`
//! errors instead of partial application.

use serde::Deserialize;
use serde_json::{json, Value};

/// Arguments for the `compositor_director` tool (K-CMP18).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositorDirectorRequest {
    /// `"validate"` (check only) or `"attach_dag"` (persist to scene).
    pub action: String,
    pub scene_id: Option<String>,
    #[serde(default)]
    pub dag: Option<scene_core::compositor::CompositorDag>,
    #[serde(default)]
    pub strip_stack: Option<scene_core::sequencer::StripStack>,
    #[serde(default)]
    pub mastering: Option<scene_core::video_export::MasteringSettings>,
}

fn count_strips(stack: &scene_core::sequencer::StripStack) -> usize {
    fn walk(strips: &[scene_core::sequencer::Strip]) -> usize {
        strips.iter().map(|s| 1 + walk(&s.children)).sum()
    }
    walk(&stack.strips)
}

fn mastering_summary(m: &scene_core::video_export::MasteringSettings) -> Value {
    json!({
        "container": format!("{:?}", m.container).to_lowercase(),
        "codec": format!("{:?}", m.codec).to_lowercase(),
        "extension": m.extension(),
        "encoder": m.encoder_name(),
        "pixFmt": m.pix_fmt(),
        "crf": m.crf,
        "twoPass": m.two_pass,
    })
}

/// Executes the `compositor_director` tool (K-CMP18).
pub fn execute_compositor_director(arguments: &Value) -> Value {
    let req: CompositorDirectorRequest = match serde_json::from_value(arguments.clone()) {
        Ok(r) => r,
        Err(e) => {
            return json!({ "error": format!("[CHECK] compositor_director arguments: {e}") })
        }
    };
    // Validate every supplied part first (all actions).
    if let Some(dag) = &req.dag {
        if let Err(e) = dag.validate() {
            return json!({ "error": format!("CompositorDag invalid: {e}") });
        }
    }
    if let Some(stack) = &req.strip_stack {
        if let Err(e) = stack.validate() {
            return json!({ "error": format!("StripStack invalid: {e}") });
        }
    }
    if let Some(m) = &req.mastering {
        if let Err(e) = m.validate() {
            return json!({ "error": format!("Mastering invalid: {e}") });
        }
    }
    match req.action.as_str() {
        "validate" => json!({
            "success": true,
            "action": "validate",
            "dagNodes": req.dag.as_ref().map(|d| d.nodes.len()),
            "dagLinks": req.dag.as_ref().map(|d| d.links.len()),
            "stripCount": req.strip_stack.as_ref().map(count_strips),
            "mastering": req.mastering.as_ref().map(mastering_summary),
        }),
        "attach_dag" => {
            let Some(scene_id) = req.scene_id.as_deref().filter(|s| !s.trim().is_empty()) else {
                return json!({ "error": "[CHECK] 'sceneId' is required for attach_dag" });
            };
            let Some(dag) = req.dag.clone() else {
                return json!({ "error": "[CHECK] 'dag' is required for attach_dag" });
            };
            match scene_core::scene_registry::with_unified_scene_mut(scene_id, |scene| {
                scene.compositor_dag = Some(dag);
                Ok::<(), String>(())
            }) {
                Ok(()) => json!({
                    "success": true,
                    "action": "attach_dag",
                    "sceneId": scene_id,
                    "message": "Compositor DAG attached to the registered scene; render_video will apply it per frame.",
                }),
                Err(e) => json!({ "error": e }),
            }
        }
        other => json!({
            "error": format!("[CHECK] unknown compositor_director action '{other}' (use validate|attach_dag)")
        }),
    }
}

pub fn compositor_director_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "compositor_director",
            "description": "Compositor/VSE director contract (K-CMP18): validate a branching CompositorDag, a VSE StripStack, and/or mastering settings as pure JSON, or attach a validated DAG to a registered UnifiedScene (applied per frame by render_video). Use action=validate first for any agent-built graph/stack.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["validate", "attach_dag"], "description": "validate = checks only; attach_dag = persist dag onto sceneId." },
                    "scene_id": { "type": "string", "description": "Registered UnifiedScene ID (required for attach_dag)." },
                    "dag": { "type": "object", "description": "CompositorDag `{ nodes: [{id, kind}], links: [{fromNode, fromSocket, toNode, toSocket}] }`." },
                    "strip_stack": { "type": "object", "description": "StripStack `{ strips: [...], channels: [...], proxyScale }` (VSE timeline; validated here, rendered in-process)." },
                    "mastering": { "type": "object", "description": "MasteringSettings `{ container, codec, bitDepth, crf, preset, twoPass, colorSpace }` (see render_video)." }
                },
                "required": ["action"]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn director_validate_and_attach_errors() {
        // Validate a strip stack + mastering summary.
        let mut stack = scene_core::sequencer::StripStack::new();
        stack
            .add_strip(scene_core::sequencer::Strip::new(
                "s1",
                "Shot",
                scene_core::sequencer::StripKind::Image,
                1,
                0,
                24,
            ))
            .unwrap();
        let out = execute_compositor_director(&json!({
            "action": "validate",
            "stripStack": serde_json::to_value(&stack).unwrap(),
            "mastering": { "container": "mov", "codec": "pro_res4444", "bitDepth": "ten", "crf": null },
        }));
        assert_eq!(out["success"], true, "{out}");
        assert_eq!(out["stripCount"], 1);
        assert_eq!(out["mastering"]["extension"], "mov");
        assert_eq!(out["mastering"]["encoder"], "prores_ks");

        // Invalid mastering combination is a [CHECK] error.
        let out = execute_compositor_director(&json!({
            "action": "validate",
            "mastering": { "container": "mp4", "codec": "vp9" },
        }));
        assert!(out["error"].as_str().unwrap_or_default().contains("not valid"), "{out}");

        // Empty DAG validates; attach to a missing scene errors by name.
        let out = execute_compositor_director(&json!({
            "action": "attach_dag",
            "sceneId": "definitely-not-registered",
            "dag": { "nodes": [], "links": [] },
        }));
        let err = out["error"].as_str().unwrap_or_default();
        assert!(err.contains("definitely-not-registered") || err.contains("CompositorDag invalid"), "{out}");

        // Unknown action + missing fields are [CHECK]s.
        let out = execute_compositor_director(&json!({ "action": "explode" }));
        assert!(out["error"].as_str().unwrap_or_default().contains("unknown"), "{out}");
        let out = execute_compositor_director(&json!({ "action": "attach_dag" }));
        assert!(out["error"].as_str().unwrap_or_default().contains("sceneId"), "{out}");
    }
}
