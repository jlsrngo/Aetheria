//! ConstructionIr `universal_build` action.
use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};
use serde_json::{json, Value};

use super::args::{forma_str_arg, forma_write_workspace_file};

pub(crate) fn execute_universal_build_action(workspace_dir: &str, args: &Value) -> Value {
    let Some(raw_ir) = args.get("constructionIr") else {
        return json!({
            "ok": false,
            "errorCode": "MISSING_CONSTRUCTION_IR",
            "error": "`universal_build` requires `constructionIr` JSON object."
        });
    };
    let ir: crate::engine::universal_construction::ConstructionIr =
        match serde_json::from_value(raw_ir.clone()) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_CONSTRUCTION_IR",
                    "error": format!("[CHECK] Invalid ConstructionIr JSON: {e}")
                });
            }
        };

    let (build, session) = match crate::engine::universal_construction::plan_and_build(&ir) {
        Ok(pair) => pair,
        Err(e) => {
            return json!({
                "ok": false,
                "errorCode": "UNIVERSAL_BUILD_ERROR",
                "error": e
            });
        }
    };

    let auto_rig = args
        .get("autoRig")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut exported_path: Option<String> = None;
    let mut exported_bytes: usize = 0;

    if let Some(rel_out) = forma_str_arg(args, "outputPath") {
        let out_abs = match resolve_writable_isolated_path(workspace_dir, rel_out) {
            Ok(p) => p,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "PATH_ISOLATION_ERROR",
                    "error": e
                });
            }
        };
        let bytes_res: Result<Vec<u8>, String> = if auto_rig {
            // Route `universal_build(autoRig=true)` through the mature `UnifiedScene` + `rig-core`/`BoneDry`
            // arbitrary compositional rig kernel + Material Core PBR baker (free of 22-bone humanoid lock-in).
            let inline_mat_doc = forma_str_arg(args, "materialDoc")
                .map(ToString::to_string)
                .or_else(|| {
                    forma_str_arg(args, "materialPath").and_then(|rel| {
                        resolve_isolated_path(workspace_dir, rel)
                            .ok()
                            .and_then(|p| std::fs::read_to_string(p).ok())
                    })
                });
            crate::engine::unified_scene::UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
                &ir,
                inline_mat_doc.as_deref(),
            )
            .and_then(|mut unified| {
                let _ = unified.bake_materials()?;
                unified.export_glb_bytes()
            })
        } else {
            let ext = out_abs
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("glb")
                .to_ascii_lowercase();
            session
                .scene
                .export_scene_bytes(&ext)
                .map_err(|e| format!("[CHECK] {e}"))
        };
        match bytes_res {
            Ok(bytes) => {
                if let Err(e) = forma_write_workspace_file(&out_abs, &bytes) {
                    return json!({
                        "ok": false,
                        "errorCode": "EXPORT_WRITE_ERROR",
                        "error": e
                    });
                }
                exported_bytes = bytes.len();
                exported_path = Some(rel_out.to_string());
            }
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "EXPORT_ERROR",
                    "error": e
                });
            }
        }
    }

    json!({
        "ok": build.overall_passed,
        "build": build,
        "outputPath": exported_path,
        "outputBytes": exported_bytes,
        "autoRig": auto_rig
    })
}
