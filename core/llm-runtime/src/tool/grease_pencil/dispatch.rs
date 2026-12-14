//! Action dispatch for the `grease_pencil` tool.
use serde_json::{json, Value};

use crate::tool::path_guard;
use scene_core::grease_pencil::{
    GpLayer, GpPoint, GpStroke, GreasePencilDatablock,
};

fn err(msg: impl Into<String>) -> Value {
    json!({ "ok": false, "error": msg.into() })
}

fn load_datablock(workspace_dir: &str, args: &Value) -> Result<GreasePencilDatablock, String> {
    if let Some(db) = args.get("datablock") {
        return serde_json::from_value(db.clone())
            .map_err(|e| format!("invalid datablock JSON: {e}"));
    }
    let path = args
        .get("inputPath")
        .and_then(Value::as_str)
        .ok_or("[CHECK] inputPath or datablock is required")?;
    let resolved = path_guard::resolve_isolated_path(workspace_dir, path)?;
    let text = std::fs::read_to_string(&resolved)
        .map_err(|e| format!("read {}: {e}", resolved.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("invalid datablock JSON: {e}"))
}

fn write_output(
    workspace_dir: &str,
    args: &Value,
    required_ext: &str,
    bytes: &[u8],
) -> Result<String, String> {
    let path = args
        .get("outputPath")
        .and_then(Value::as_str)
        .ok_or("[CHECK] outputPath is required")?;
    if !path.to_ascii_lowercase().ends_with(required_ext) {
        return Err(format!("[CHECK] outputPath must end with {required_ext}"));
    }
    let resolved = path_guard::resolve_writable_isolated_path(workspace_dir, path)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    std::fs::write(&resolved, bytes)
        .map_err(|e| format!("write {}: {e}", resolved.display()))?;
    Ok(path.to_string())
}

pub fn execute_grease_pencil(workspace_dir: &str, args: &Value) -> Value {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe")
        .trim()
        .to_ascii_lowercase();
    let frame = args.get("frame").and_then(Value::as_i64).unwrap_or(0) as i32;
    match action.as_str() {
        "describe" => json!({
            "ok": true,
            "topic": "capabilities",
            "kernels": [
                "K-GP1 screen-space stroke expansion (miter/caps/hardness)",
                "K-GP2 dots & squares",
                "K-GP3 GP 3D lighting pool",
                "K-GP4 depth merge (2D layers vs 3D location)",
                "K-GP5 multi-curve fills with holes + flood fill",
                "K-GP6 layer blend modes & masks",
                "K-GP7 holdout revealage",
                "K-GP8/K-GP18 inbetweening & trace",
                "K-GP9 canvas placement (View/Front/Side/Top/Cursor/Surface/Stroke)",
                "K-GP10 sculpt brushes & vertex paint",
                "K-GP11-K-GP13 modifier stack alignment (noise/outline/build/time/envelope/smooth/dash/simplify/shrinkwrap/weights)",
                "K-GP14 line art projection",
                "K-GP15 multi-bone armature + layer bone parenting",
                "K-GP16 9 shader FX (blur/colorize/flip/glow/pixelize/rim/shadow/swirl/wave)",
                "K-GP17 onion skinning",
                "K-GP19 curve evaluation (Poly/Bezier/CatmullRom/NURBS)",
                "K-GP20 stroke/point attributes",
                "K-GP21 stroke boolean & carver",
                "K-GP22 trim/reorder/reproject/edit ops",
                "K-GP23 bake 3D->GP & mesh conversion",
                "K-GP24 layer/material/parameter F-Curve overrides",
                "K-GP25 multi-frame ops + GP AOV & motion blur",
                "K-GP26 SVG/PDF/GLB IO",
                "K-GP27 drawing guides",
                "K-GP28 perceptual supersample accumulation"
            ]
        }),
        "create" => match load_datablock(workspace_dir, args) {
            Ok(db) => {
                if db.name.trim().is_empty() {
                    return err("[CHECK] datablock name is required");
                }
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "layers": db.layers.len(),
                    "totalStrokes": db.total_strokes(),
                });
                if args.get("outputPath").is_some() {
                    match serde_json::to_vec_pretty(&db) {
                        Ok(bytes) => match write_output(workspace_dir, args, ".gp.json", &bytes) {
                            Ok(path) => {
                                let mut s = summary;
                                s["path"] = json!(path);
                                s
                            }
                            Err(e) => err(e),
                        },
                        Err(e) => err(format!("serialize datablock: {e}")),
                    }
                } else {
                    summary
                }
            }
            Err(e) => err(e),
        },
        "evaluate" => match load_datablock(workspace_dir, args) {
            Ok(db) => {
                let params = geometry::grease_pencil::GpInterpolateParams::default();
                let mut strokes: Vec<Value> = Vec::new();
                let mut out = Vec::new();
                let mut fill_count = 0usize;
                let mapped_frame = db.modifier_stack.mapped_frame(frame);
                let mut bone_names = db.bone_names.clone();
                for (li, layer) in db.layers.iter().enumerate() {
                    if layer.hide {
                        continue;
                    }
                    let props = layer.layer_props_at(mapped_frame);
                    let raw = layer.strokes_at_interpolated(mapped_frame, &params);
                    let mut modded: Vec<_> = Vec::new();
                    for mut s in raw {
                        s.points = s.evaluated_points(4);
                        modded.extend(db.modifier_stack.apply(&s, mapped_frame, &layer.name, &mut bone_names));
                    }
                    let fxed = scene_core::grease_pencil::fx::gp_apply_shader_fx(modded, &db.shader_fx);
                    for stroke in fxed {
                        if stroke.cyclic && stroke.fill_opacity > 0.0 && stroke.points.len() >= 3 {
                            fill_count += 1;
                        }
                        out.push((li, props.opacity, stroke));
                    }
                }
                for (li, opacity, stroke) in &out {
                    strokes.push(json!({
                        "layer": db.layers[*li].name,
                        "layerIndex": li,
                        "layerOpacity": opacity,
                        "cyclic": stroke.cyclic,
                        "materialIndex": stroke.material_index,
                        "points": stroke.points.iter().map(|p| [p.co[0], p.co[1], p.co[2]]).collect::<Vec<_>>(),
                    }));
                }
                json!({ "ok": true, "name": db.name, "frame": frame, "fillCount": fill_count, "strokes": strokes })
            }
            Err(e) => err(e),
        },
        "export_svg" | "export_pdf" | "export_glb" => {
            match load_datablock(workspace_dir, args) {
                Ok(db) => {
                    let (bytes, ext): (Vec<u8>, &str) = match action.as_str() {
                        "export_svg" => (
                            scene_core::grease_pencil::io::gp_export_svg(&db, frame).into_bytes(),
                            ".svg",
                        ),
                        "export_pdf" => {
                            (scene_core::grease_pencil::io::gp_export_pdf(&db, frame), ".pdf")
                        }
                        _ => (scene_core::grease_pencil::io::gp_export_glb(&db, frame), ".glb"),
                    };
                    match write_output(workspace_dir, args, ext, &bytes) {
                        Ok(path) => json!({ "ok": true, "path": path, "bytes": bytes.len() }),
                        Err(e) => err(e),
                    }
                }
                Err(e) => err(e),
            }
        }
        "import_svg" => {
            let svg_text: Result<String, String> = match args.get("svg").and_then(Value::as_str) {
                Some(s) => Ok(s.to_string()),
                None => match args.get("inputPath").and_then(Value::as_str) {
                    Some(path) => {
                        let resolved = match path_guard::resolve_isolated_path(workspace_dir, path) {
                            Ok(p) => p,
                            Err(e) => return err(e),
                        };
                        std::fs::read_to_string(&resolved)
                            .map_err(|e| format!("read {}: {e}", resolved.display()))
                    }
                    None => Err("[CHECK] svg or inputPath is required".to_string()),
                },
            };
            let svg_text = match svg_text {
                Ok(t) => t,
                Err(e) => return err(e),
            };
            let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
            let strokes = scene_core::grease_pencil::io::gp_import_svg(&svg_text, &template);
            if strokes.is_empty() {
                return err("[CHECK] no paths found in SVG");
            }
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("imported")
                .to_string();
            let mut db = GreasePencilDatablock::new(name.clone());
            let mut layer = GpLayer::new("ink");
            for s in strokes {
                layer.add_stroke(0, s);
            }
            db.add_layer(layer);
            let mut result = json!({
                "ok": true,
                "name": name,
                "totalStrokes": db.total_strokes(),
            });
            if args.get("outputPath").is_some() {
                match serde_json::to_vec_pretty(&db) {
                    Ok(bytes) => match write_output(workspace_dir, args, ".gp.json", &bytes) {
                        Ok(path) => {
                            result["path"] = json!(path);
                        }
                        Err(e) => return err(e),
                    },
                    Err(e) => return err(format!("serialize datablock: {e}")),
                }
            } else {
                result["datablock"] = serde_json::to_value(&db).unwrap_or(Value::Null);
            }
            result
        }
        other => err(format!(
            "[CHECK] unknown grease_pencil action '{other}' (expected describe/create/evaluate/export_svg/export_pdf/export_glb/import_svg)"
        )),
    }
}
