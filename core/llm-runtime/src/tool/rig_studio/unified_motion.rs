//! `unified_set_motion` action and Universal Motion doc parsing.
use serde_json::{json, Value};

use super::args::forma_str_arg;

pub(crate) fn extract_motion_doc_arg(
    args: &Value,
) -> Result<Option<(String, Option<f32>)>, String> {
    let Some(raw) = args.get("motionDoc") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let val: Value = match raw {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            serde_json::from_str(trimmed)
                .map_err(|e| format!("Invalid `motionDoc` JSON string: {e}"))?
        }
        Value::Object(_) => raw.clone(),
        _ => return Err("`motionDoc` must be a JSON object or JSON string".to_string()),
    };
    let migrated = motion::migrate_universal_motion_json(val)?;
    let dur = Some(migrated.duration);
    let normalized = serde_json::to_string(&migrated)
        .map_err(|e| format!("Failed to serialize normalized `motionDoc`: {e}"))?;
    Ok(Some((normalized, dur)))
}

pub(crate) fn execute_unified_set_motion_action(args: &Value) -> Value {
    let Some(scene_id) = forma_str_arg(args, "sceneId") else {
        return json!({ "ok": false, "error": "[CHECK] `unified_set_motion` requires `sceneId`" });
    };
    let (motion_json, doc_dur) = match extract_motion_doc_arg(args) {
        Ok(Some(v)) => v,
        Ok(None) => {
            return json!({ "ok": false, "error": "[CHECK] `unified_set_motion` requires `motionDoc`" });
        }
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let bake_dur = args
        .get("duration")
        .and_then(Value::as_f64)
        .map(|d| d as f32)
        .or(doc_dur)
        .unwrap_or(2.0)
        .max(0.1);
    match scene_core::scene_registry::with_unified_scene_mut(scene_id, |scene| {
        scene.set_motion_doc(&motion_json, bake_dur)
    }) {
        Ok(frames) => json!({
            "ok": true,
            "sceneId": scene_id,
            "durationSec": bake_dur,
            "motionFrames": frames,
            "output": format!("Applied Universal Motion doc to UnifiedScene '{}' ({} frames, {:.2}s).", scene_id, frames, bake_dur)
        }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}
