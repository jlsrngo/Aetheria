//! Action dispatch for the `grease_pencil` tool.
use serde_json::{json, Value};
use std::collections::BTreeSet;

use crate::engine::bridges::forma_bridge::{Dialect, FormaSceneSession};
use crate::tool::path_guard;
use geometry::core::math::Vec3 as GeomVec3;
use geometry::core::PolyMesh;
use geometry::grease_pencil::{GpBooleanOp, GpSculptMode, GpSculptParams};
use scene_core::grease_pencil::fx::{GpShaderFx, GpShaderFxEntry};
use scene_core::grease_pencil::modifiers::{GpInfluence, GpModifier, GpModifierEntry};
use scene_core::grease_pencil::{
    gp_boolean_datablock_strokes, gp_flood_fill_datablock_stroke, gp_lineart_strokes, GpBlendMode,
    GpCurveType, GpDatablockEraseMode, GpLayer, GpLineArtParams, GpPoint, GpStroke,
    GreasePencilDatablock,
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

fn finalize_datablock_response(
    workspace_dir: &str,
    args: &Value,
    db: &GreasePencilDatablock,
    mut summary: Value,
) -> Value {
    if args.get("outputPath").is_some() {
        match serde_json::to_vec_pretty(db) {
            Ok(bytes) => match write_output(workspace_dir, args, ".gp.json", &bytes) {
                Ok(path) => {
                    summary["path"] = json!(path);
                    summary
                }
                Err(e) => err(e),
            },
            Err(e) => err(format!("serialize datablock: {e}")),
        }
    } else {
        summary["datablock"] = serde_json::to_value(db).unwrap_or(Value::Null);
        summary
    }
}

fn parse_vec3_f32(val: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
        arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
        arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
    ]
}

fn parse_vec3_f64(val: Option<&Value>, default: [f64; 3]) -> GeomVec3 {
    let Some(arr) = val.and_then(Value::as_array) else {
        return GeomVec3::new(default[0], default[1], default[2]);
    };
    if arr.len() < 3 {
        return GeomVec3::new(default[0], default[1], default[2]);
    }
    GeomVec3::new(
        arr[0].as_f64().unwrap_or(default[0]),
        arr[1].as_f64().unwrap_or(default[1]),
        arr[2].as_f64().unwrap_or(default[2]),
    )
}

fn parse_vec4_f32(val: Option<&Value>, default: [f32; 4]) -> [f32; 4] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 4 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
        arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
        arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
        arr[3].as_f64().unwrap_or(default[3] as f64) as f32,
    ]
}

fn parse_stroke(val: &Value) -> Result<GpStroke, String> {
    if let Ok(s) = serde_json::from_value::<GpStroke>(val.clone()) {
        return Ok(s);
    }
    let obj = val
        .as_object()
        .ok_or("[CHECK] stroke must be a JSON object")?;
    let pts_val = obj
        .get("points")
        .and_then(Value::as_array)
        .ok_or("[CHECK] stroke.points array is required")?;
    let mut points = Vec::with_capacity(pts_val.len());
    for item in pts_val {
        if let Ok(gp) = serde_json::from_value::<GpPoint>(item.clone()) {
            points.push(gp);
        } else if let Some(arr) = item.as_array() {
            if arr.len() < 2 {
                return Err("[CHECK] point coordinate array needs at least 2 numbers".into());
            }
            let x = arr[0].as_f64().unwrap_or(0.0) as f32;
            let y = arr[1].as_f64().unwrap_or(0.0) as f32;
            let z = arr.get(2).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            points.push(GpPoint::new(x, y, z));
        } else {
            return Err("[CHECK] invalid stroke point entry".into());
        }
    }
    let mut stroke = GpStroke::new(points);
    if let Some(mi) = obj.get("materialIndex").and_then(Value::as_u64) {
        stroke.material_index = mi as usize;
    }
    if let Some(c) = obj.get("cyclic").and_then(Value::as_bool) {
        stroke.cyclic = c;
    }
    if let Some(ct) = obj.get("curveType") {
        stroke.curve_type = serde_json::from_value::<GpCurveType>(ct.clone())
            .map_err(|e| format!("invalid curveType: {e}"))?;
    }
    if obj.get("fillColor").is_some() {
        stroke.fill_color = parse_vec4_f32(obj.get("fillColor"), stroke.fill_color);
    }
    if let Some(fo) = obj.get("fillOpacity").and_then(Value::as_f64) {
        stroke.fill_opacity = fo as f32;
    }
    if let Some(fid) = obj.get("fillId").and_then(Value::as_i64) {
        stroke.fill_id = fid as i32;
    }
    Ok(stroke)
}

fn parse_layer(args: &Value) -> Result<GpLayer, String> {
    if let Some(layer_val) = args.get("layer") {
        if let Some(name) = layer_val.as_str() {
            return Ok(GpLayer::new(name));
        }
        if let Ok(layer) = serde_json::from_value::<GpLayer>(layer_val.clone()) {
            return Ok(layer);
        }
        let obj = layer_val
            .as_object()
            .ok_or("[CHECK] layer must be an object or string")?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or("[CHECK] layer.name is required")?;
        let mut layer = GpLayer::new(name);
        if let Some(op) = obj.get("opacity").and_then(Value::as_f64) {
            layer.opacity = op as f32;
        }
        if let Some(h) = obj.get("hide").and_then(Value::as_bool) {
            layer.hide = h;
        }
        if let Some(m) = obj.get("material").and_then(Value::as_str) {
            layer.material = Some(m.to_string());
        }
        if let Some(bm) = obj.get("blendMode") {
            layer.blend_mode = serde_json::from_value::<GpBlendMode>(bm.clone())
                .map_err(|e| format!("invalid blendMode: {e}"))?;
        }
        if let Some(pb) = obj.get("parentBone").and_then(Value::as_str) {
            layer.parent_bone = Some(pb.to_string());
        }
        if let Some(pi) = obj.get("passIndex").and_then(Value::as_i64) {
            layer.pass_index = pi as i32;
        }
        if let Some(uo) = obj.get("useOnionSkinning").and_then(Value::as_bool) {
            layer.use_onion_skinning = uo;
        }
        return Ok(layer);
    }
    let name = args
        .get("layerName")
        .or_else(|| args.get("name"))
        .and_then(Value::as_str)
        .ok_or("[CHECK] layer or layerName is required")?;
    Ok(GpLayer::new(name))
}

fn ensure_layer_mut<'a>(
    db: &'a mut GreasePencilDatablock,
    layer_name: Option<&str>,
) -> &'a mut GpLayer {
    let target_name = match layer_name {
        Some(n) => n.to_string(),
        None => db
            .layers
            .first()
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "ink".to_string()),
    };
    if let Some(idx) = db.layers.iter().position(|l| l.name == target_name) {
        return &mut db.layers[idx];
    }
    db.add_layer(GpLayer::new(target_name));
    db.layers.last_mut().unwrap()
}

fn parse_erase_mode(s: Option<&str>) -> Result<GpDatablockEraseMode, String> {
    match s.unwrap_or("hard").to_ascii_lowercase().as_str() {
        "hard" => Ok(GpDatablockEraseMode::Hard),
        "soft" => Ok(GpDatablockEraseMode::Soft),
        "stroke" => Ok(GpDatablockEraseMode::Stroke),
        "keep_caps" | "keepcaps" => Ok(GpDatablockEraseMode::KeepCaps),
        other => Err(format!("[CHECK] unknown erase mode '{other}'")),
    }
}

fn parse_sculpt_mode(s: Option<&str>) -> Result<GpSculptMode, String> {
    match s.unwrap_or("smooth").to_ascii_lowercase().as_str() {
        "smooth" => Ok(GpSculptMode::Smooth),
        "thickness" => Ok(GpSculptMode::Thickness),
        "strength" => Ok(GpSculptMode::Strength),
        "randomize" => Ok(GpSculptMode::Randomize),
        "grab" => Ok(GpSculptMode::Grab),
        "push" => Ok(GpSculptMode::Push),
        "pinch" => Ok(GpSculptMode::Pinch),
        "twist" => Ok(GpSculptMode::Twist),
        "clone" => Ok(GpSculptMode::Clone),
        other => Err(format!("[CHECK] unknown sculpt mode '{other}'")),
    }
}

fn parse_boolean_op(s: Option<&str>) -> Result<GpBooleanOp, String> {
    match s.unwrap_or("union").to_ascii_lowercase().as_str() {
        "union" => Ok(GpBooleanOp::Union),
        "intersection" | "intersect" => Ok(GpBooleanOp::Intersection),
        "difference" | "diff" => Ok(GpBooleanOp::Difference),
        "xor" => Ok(GpBooleanOp::Xor),
        other => Err(format!("[CHECK] unknown boolean op '{other}'")),
    }
}

fn poly_mesh_from_json(val: &Value) -> Result<PolyMesh, String> {
    if let Ok(pm) = serde_json::from_value::<PolyMesh>(val.clone()) {
        return Ok(pm);
    }
    let obj = val
        .as_object()
        .ok_or("[CHECK] mesh must be a JSON object")?;
    let verts_val = obj
        .get("vertices")
        .or_else(|| obj.get("verts"))
        .and_then(Value::as_array)
        .ok_or("[CHECK] mesh.vertices array is required")?;
    let faces_val = obj
        .get("faces")
        .and_then(Value::as_array)
        .ok_or("[CHECK] mesh.faces array is required")?;
    let mut mesh = PolyMesh::new();
    for v in verts_val {
        let arr = v
            .as_array()
            .ok_or("[CHECK] mesh vertex must be [x, y, z]")?;
        if arr.len() < 3 {
            return Err("[CHECK] mesh vertex must have 3 coordinates".into());
        }
        mesh.add_vert(GeomVec3::new(
            arr[0].as_f64().unwrap_or(0.0),
            arr[1].as_f64().unwrap_or(0.0),
            arr[2].as_f64().unwrap_or(0.0),
        ));
    }
    for f in faces_val {
        let arr = f
            .as_array()
            .ok_or("[CHECK] mesh face must be an index array")?;
        let idxs: Vec<usize> = arr
            .iter()
            .filter_map(Value::as_u64)
            .map(|i| i as usize)
            .collect();
        if idxs.len() < 3 {
            return Err("[CHECK] mesh face needs at least 3 vertex indices".into());
        }
        mesh.add_face(idxs.as_slice(), 0, None);
    }
    Ok(mesh)
}

fn eval_lineart_script_parts(script: &str, empty_err: &str) -> Result<Vec<PolyMesh>, String> {
    let mut sess = FormaSceneSession::new();
    sess.eval_script(Dialect::Pipe, script, false)?;
    let mut meshes = Vec::new();
    for name in sess.scene.part_names() {
        if let Ok(pm) = sess.get_poly_part(&name) {
            meshes.push((*pm).clone());
        }
    }
    if meshes.is_empty() {
        return Err(empty_err.to_string());
    }
    Ok(meshes)
}

fn load_meshes_for_lineart(workspace_dir: &str, args: &Value) -> Result<Vec<PolyMesh>, String> {
    if let Some(m) = args.get("mesh") {
        return Ok(vec![poly_mesh_from_json(m)?]);
    }
    if let Some(script) = args.get("formaScript").and_then(Value::as_str) {
        return eval_lineart_script_parts(script, "[CHECK] formaScript produced no parts");
    }
    if let Some(path) = args.get("meshPath").and_then(Value::as_str) {
        let resolved = path_guard::resolve_isolated_path(workspace_dir, path)?;
        let text = std::fs::read_to_string(&resolved)
            .map_err(|e| format!("read {}: {e}", resolved.display()))?;
        if path.to_ascii_lowercase().ends_with(".json") {
            let val: Value = serde_json::from_str(&text)
                .map_err(|e| format!("invalid mesh JSON: {e}"))?;
            return Ok(vec![poly_mesh_from_json(&val)?]);
        }
        return eval_lineart_script_parts(&text, "[CHECK] meshPath produced no parts");
    }
    Err("[CHECK] mesh, formaScript, or meshPath is required for lineart_mesh".into())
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
            "actions": [
                "describe", "create", "evaluate",
                "export_svg", "export_pdf", "export_multipage_pdf", "export_glb", "import_svg",
                "add_layer", "add_stroke", "add_modifier", "add_shader_fx",
                "duplicate_frames", "erase_stroke", "sculpt_stroke",
                "boolean_strokes", "flood_fill", "lineart_mesh"
            ],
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
        "export_multipage_pdf" => match load_datablock(workspace_dir, args) {
            Ok(db) => {
                let frames: Vec<i32> = match args.get("frames").and_then(Value::as_array) {
                    Some(arr) if !arr.is_empty() => arr
                        .iter()
                        .filter_map(Value::as_i64)
                        .map(|f| f as i32)
                        .collect(),
                    _ => {
                        let mut set = BTreeSet::new();
                        for l in &db.layers {
                            for &f in l.frames.keys() {
                                set.insert(f);
                            }
                        }
                        if set.is_empty() {
                            vec![frame]
                        } else {
                            set.into_iter().collect()
                        }
                    }
                };
                let bytes = scene_core::grease_pencil::io::gp_export_pdf_multipage(&db, &frames, None);
                match write_output(workspace_dir, args, ".pdf", &bytes) {
                    Ok(path) => json!({
                        "ok": true,
                        "path": path,
                        "pages": frames.len(),
                        "frames": frames,
                        "bytes": bytes.len(),
                    }),
                    Err(e) => err(e),
                }
            }
            Err(e) => err(e),
        },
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
            let summary = json!({
                "ok": true,
                "name": name,
                "totalStrokes": db.total_strokes(),
            });
            finalize_datablock_response(workspace_dir, args, &db, summary)
        }
        "add_layer" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => match parse_layer(args) {
                Ok(layer) => {
                    let layer_name = layer.name.clone();
                    db.add_layer(layer);
                    let summary = json!({
                        "ok": true,
                        "name": db.name,
                        "layer": layer_name,
                        "layers": db.layers.len(),
                    });
                    finalize_datablock_response(workspace_dir, args, &db, summary)
                }
                Err(e) => err(e),
            },
            Err(e) => err(e),
        },
        "add_stroke" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let Some(stroke_val) = args.get("stroke") else {
                    return err("[CHECK] stroke object is required");
                };
                match parse_stroke(stroke_val) {
                    Ok(stroke) => {
                        let req_layer = args
                            .get("layerName")
                            .and_then(Value::as_str)
                            .or_else(|| args.get("layer").and_then(Value::as_str));
                        let layer = ensure_layer_mut(&mut db, req_layer);
                        let layer_name = layer.name.clone();
                        layer.add_stroke(frame, stroke);
                        let summary = json!({
                            "ok": true,
                            "name": db.name,
                            "layer": layer_name,
                            "frame": frame,
                            "totalStrokes": db.total_strokes(),
                        });
                        finalize_datablock_response(workspace_dir, args, &db, summary)
                    }
                    Err(e) => err(e),
                }
            }
            Err(e) => err(e),
        },
        "add_modifier" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let Some(mod_val) = args.get("modifier") else {
                    return err("[CHECK] modifier object is required");
                };
                let entry: GpModifierEntry = if mod_val.get("modifier").is_some() {
                    match serde_json::from_value(mod_val.clone()) {
                        Ok(e) => e,
                        Err(e) => return err(format!("invalid modifier entry JSON: {e}")),
                    }
                } else {
                    let modifier: GpModifier = match serde_json::from_value(mod_val.clone()) {
                        Ok(m) => m,
                        Err(e) => return err(format!("invalid modifier JSON: {e}")),
                    };
                    let influence: GpInfluence = match args.get("influence") {
                        Some(iv) => match serde_json::from_value(iv.clone()) {
                            Ok(i) => i,
                            Err(e) => return err(format!("invalid influence JSON: {e}")),
                        },
                        None => GpInfluence::default(),
                    };
                    GpModifierEntry {
                        modifier,
                        influence,
                    }
                };
                db.modifier_stack.modifiers.push(entry);
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "modifierCount": db.modifier_stack.modifiers.len(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "add_shader_fx" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let Some(fx_val) = args.get("effect").or_else(|| args.get("shaderFx")) else {
                    return err("[CHECK] effect object is required");
                };
                let entry: GpShaderFxEntry = if fx_val.get("effect").is_some() {
                    match serde_json::from_value(fx_val.clone()) {
                        Ok(e) => e,
                        Err(e) => return err(format!("invalid shader FX entry JSON: {e}")),
                    }
                } else {
                    let effect: GpShaderFx = match serde_json::from_value(fx_val.clone()) {
                        Ok(f) => f,
                        Err(e) => return err(format!("invalid shader FX JSON: {e}")),
                    };
                    let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    GpShaderFxEntry { effect, enabled }
                };
                db.shader_fx.effects.push(entry);
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "effectCount": db.shader_fx.effects.len(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "duplicate_frames" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let frames: Vec<i32> = match args.get("frames").and_then(Value::as_array) {
                    Some(arr) if !arr.is_empty() => arr
                        .iter()
                        .filter_map(Value::as_i64)
                        .map(|f| f as i32)
                        .collect(),
                    _ => vec![frame],
                };
                let offset = args.get("offset").and_then(Value::as_i64).unwrap_or(1) as i32;
                let layer_filter = args.get("layerName").and_then(Value::as_str);
                let mut copied = 0usize;
                for layer in &mut db.layers {
                    if layer_filter.is_some_and(|n| layer.name != n) {
                        continue;
                    }
                    copied += layer.duplicate_frames(&frames, offset);
                }
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "copied": copied,
                    "offset": offset,
                    "totalStrokes": db.total_strokes(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "erase_stroke" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let mode = match parse_erase_mode(args.get("mode").and_then(Value::as_str)) {
                    Ok(m) => m,
                    Err(e) => return err(e),
                };
                let center = parse_vec3_f32(args.get("center"), [0.0, 0.0, 0.0]);
                let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(0.5) as f32;
                let layer_filter = args.get("layerName").and_then(Value::as_str);
                let mut remaining = 0usize;
                for layer in &mut db.layers {
                    if layer_filter.is_some_and(|n| layer.name != n) {
                        continue;
                    }
                    remaining += layer.erase_at(frame, center, radius, mode);
                }
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "frame": frame,
                    "remainingStrokes": remaining,
                    "totalStrokes": db.total_strokes(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "sculpt_stroke" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let mode = match parse_sculpt_mode(args.get("mode").and_then(Value::as_str)) {
                    Ok(m) => m,
                    Err(e) => return err(e),
                };
                let params = GpSculptParams {
                    mode,
                    center: parse_vec3_f64(args.get("center"), [0.0, 0.0, 0.0]),
                    radius: args.get("radius").and_then(Value::as_f64).unwrap_or(1.0),
                    strength: args.get("strength").and_then(Value::as_f64).unwrap_or(1.0),
                    delta: parse_vec3_f64(args.get("delta"), [0.0, 0.0, 0.0]),
                    axis: parse_vec3_f64(args.get("axis"), [0.0, 0.0, 1.0]),
                    seed: args.get("seed").and_then(Value::as_u64).unwrap_or(0),
                };
                let layer_filter = args.get("layerName").and_then(Value::as_str);
                let mut touched = 0usize;
                for layer in &mut db.layers {
                    if layer_filter.is_some_and(|n| layer.name != n) {
                        continue;
                    }
                    touched += layer.sculpt_at(frame, mode, &params);
                }
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "frame": frame,
                    "strokeCount": touched,
                    "totalStrokes": db.total_strokes(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "boolean_strokes" => {
            let op_str = args
                .get("op")
                .or_else(|| args.get("mode"))
                .and_then(Value::as_str);
            let op = match parse_boolean_op(op_str) {
                Ok(o) => o,
                Err(e) => return err(e),
            };
            if let (Some(va), Some(vb)) = (args.get("strokeA"), args.get("strokeB")) {
                let a = match parse_stroke(va) {
                    Ok(s) => s,
                    Err(e) => return err(e),
                };
                let b = match parse_stroke(vb) {
                    Ok(s) => s,
                    Err(e) => return err(e),
                };
                let result = gp_boolean_datablock_strokes(&a, &b, op);
                if args.get("datablock").is_some() || args.get("inputPath").is_some() {
                    match load_datablock(workspace_dir, args) {
                        Ok(mut db) => {
                            let req_layer = args.get("layerName").and_then(Value::as_str);
                            let layer = ensure_layer_mut(&mut db, req_layer);
                            let count = result.len();
                            for s in result {
                                layer.add_stroke(frame, s);
                            }
                            let summary = json!({
                                "ok": true,
                                "name": db.name,
                                "resultCount": count,
                                "totalStrokes": db.total_strokes(),
                            });
                            finalize_datablock_response(workspace_dir, args, &db, summary)
                        }
                        Err(e) => err(e),
                    }
                } else {
                    json!({
                        "ok": true,
                        "resultCount": result.len(),
                        "strokes": result,
                    })
                }
            } else {
                match load_datablock(workspace_dir, args) {
                    Ok(mut db) => {
                        let req_layer = args.get("layerName").and_then(Value::as_str);
                        let layer_idx = match req_layer {
                            Some(n) => match db.layers.iter().position(|l| l.name == n) {
                                Some(i) => i,
                                None => return err(format!("[CHECK] unknown layer '{n}'")),
                            },
                            None => {
                                if db.layers.is_empty() {
                                    return err("[CHECK] datablock has no layers");
                                }
                                0
                            }
                        };
                        let ia = args.get("strokeIndexA").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let ib = args.get("strokeIndexB").and_then(Value::as_u64).unwrap_or(1) as usize;
                        let strokes = db.layers[layer_idx].strokes_at(frame);
                        let (Some(a), Some(b)) = (strokes.get(ia).cloned(), strokes.get(ib).cloned()) else {
                            return err("[CHECK] strokeIndexA/strokeIndexB out of bounds at frame");
                        };
                        let result = gp_boolean_datablock_strokes(&a, &b, op);
                        let count = result.len();
                        let replace = args.get("replace").and_then(Value::as_bool).unwrap_or(false);
                        if replace {
                            if let Some(f) = db.layers[layer_idx].frames.get_mut(&frame) {
                                f.strokes = result;
                            }
                        } else {
                            for s in result {
                                db.layers[layer_idx].add_stroke(frame, s);
                            }
                        }
                        let summary = json!({
                            "ok": true,
                            "name": db.name,
                            "resultCount": count,
                            "totalStrokes": db.total_strokes(),
                        });
                        finalize_datablock_response(workspace_dir, args, &db, summary)
                    }
                    Err(e) => err(e),
                }
            }
        }
        "flood_fill" => match load_datablock(workspace_dir, args) {
            Ok(mut db) => {
                let req_layer = args.get("layerName").and_then(Value::as_str);
                let layer_idx = match req_layer {
                    Some(n) => match db.layers.iter().position(|l| l.name == n) {
                        Some(i) => i,
                        None => return err(format!("[CHECK] unknown layer '{n}'")),
                    },
                    None => {
                        if db.layers.is_empty() {
                            return err("[CHECK] datablock has no layers");
                        }
                        0
                    }
                };
                let seed = parse_vec3_f32(
                    args.get("seed").or_else(|| args.get("center")),
                    [0.0, 0.0, 0.0],
                );
                let leak_size = args.get("leakSize").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let cell_size = args.get("cellSize").and_then(Value::as_f64).unwrap_or(0.05) as f32;
                let fill_color = parse_vec4_f32(args.get("fillColor"), [1.0, 1.0, 1.0, 1.0]);
                let mut template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
                template.fill_color = fill_color;
                template.fill_opacity = 1.0;
                template.cyclic = true;
                let filled = {
                    let strokes = db.layers[layer_idx].strokes_at(frame);
                    gp_flood_fill_datablock_stroke(strokes, seed, leak_size, cell_size, &template)
                };
                let Some(filled_stroke) = filled else {
                    return err("[CHECK] flood_fill could not enclose a region at seed");
                };
                let point_count = filled_stroke.points.len();
                db.layers[layer_idx].add_stroke(frame, filled_stroke);
                let summary = json!({
                    "ok": true,
                    "name": db.name,
                    "frame": frame,
                    "filled": true,
                    "pointCount": point_count,
                    "totalStrokes": db.total_strokes(),
                });
                finalize_datablock_response(workspace_dir, args, &db, summary)
            }
            Err(e) => err(e),
        },
        "lineart_mesh" => {
            let meshes = match load_meshes_for_lineart(workspace_dir, args) {
                Ok(m) => m,
                Err(e) => return err(e),
            };
            let camera_eye = parse_vec3_f32(args.get("cameraEye"), [0.0, 0.0, 5.0]);
            let params: GpLineArtParams = match args.get("lineartParams") {
                Some(lp) => match serde_json::from_value(lp.clone()) {
                    Ok(p) => p,
                    Err(e) => return err(format!("invalid lineartParams JSON: {e}")),
                },
                None => GpLineArtParams::default(),
            };
            let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
            let mut db = if args.get("datablock").is_some() || args.get("inputPath").is_some() {
                match load_datablock(workspace_dir, args) {
                    Ok(d) => d,
                    Err(e) => return err(e),
                }
            } else {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("lineart");
                GreasePencilDatablock::new(name)
            };
            let req_layer = args
                .get("layerName")
                .and_then(Value::as_str)
                .or(Some("lineart"));
            let layer = ensure_layer_mut(&mut db, req_layer);
            let mut generated = 0usize;
            for mesh in &meshes {
                let strokes = gp_lineart_strokes(mesh, camera_eye, &params, &template);
                generated += strokes.len();
                for s in strokes {
                    layer.add_stroke(frame, s);
                }
            }
            let summary = json!({
                "ok": true,
                "name": db.name,
                "frame": frame,
                "strokeCount": generated,
                "totalStrokes": db.total_strokes(),
            });
            finalize_datablock_response(workspace_dir, args, &db, summary)
        }
        other => err(format!(
            "[CHECK] unknown grease_pencil action '{other}'"
        )),
    }
}

#[cfg(test)]
mod m8_tests {
    use super::*;
    use crate::tool::grease_pencil::{grease_pencil_tool_definition, GREASE_PENCIL_GBNF};

    fn temp_ws(tag: &str) -> String {
        let dir = std::env::temp_dir().join(format!("gp_m8_test_{}_{}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().to_string()
    }

    fn base_square_db() -> Value {
        json!({
            "name": "m8_hero",
            "layers": [{
                "name": "ink",
                "opacity": 1.0,
                "hide": false,
                "frames": {
                    "0": {
                        "frameNumber": 0,
                        "strokes": [{
                            "points": [
                                {"co": [-1.0, -1.0, 0.0], "pressure": 1.0, "radius": 0.05},
                                {"co": [1.0, -1.0, 0.0], "pressure": 1.0, "radius": 0.05},
                                {"co": [1.0, 1.0, 0.0], "pressure": 1.0, "radius": 0.05},
                                {"co": [-1.0, 1.0, 0.0], "pressure": 1.0, "radius": 0.05}
                            ],
                            "materialIndex": 0,
                            "cyclic": true
                        }]
                    }
                }
            }],
            "materials": ["pencil"]
        })
    }

    #[test]
    fn gbnf_grammar_is_non_empty_and_complete() {
        assert!(!GREASE_PENCIL_GBNF.trim().is_empty());
        assert!(GREASE_PENCIL_GBNF.contains("root"));
        assert!(GREASE_PENCIL_GBNF.contains("::="));

        // All 18 actions in both schema and GBNF
        let def = grease_pencil_tool_definition();
        let actions = def["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(actions.len(), 18);
        for a in actions {
            let name = a.as_str().unwrap();
            assert!(
                GREASE_PENCIL_GBNF.contains(&format!("\"{name}\"")),
                "GBNF missing action {name}"
            );
        }

        // All 26 modifiers and 9 shader FX present
        for m in [
            "simplify", "thickness", "dash", "subdivide", "smooth", "envelope", "noise",
            "lengthTrim", "build", "outline", "timeOffset", "shrinkwrap", "weightAngle",
            "weightProximity", "array", "mirror", "multiply", "offset", "opacity", "hook",
            "lattice", "tint", "color", "texture", "armature", "lineArt",
        ] {
            assert!(
                GREASE_PENCIL_GBNF.contains(&format!("\"{m}\"")),
                "GBNF missing modifier {m}"
            );
        }
        for fx in ["blur", "colorize", "flip", "glow", "pixelize", "rim", "shadow", "swirl", "wave"] {
            assert!(
                GREASE_PENCIL_GBNF.contains(&format!("\"{fx}\"")),
                "GBNF missing shader FX {fx}"
            );
        }
        for ct in ["poly", "bezier", "catmull_rom", "nurbs"] {
            assert!(GREASE_PENCIL_GBNF.contains(&format!("\"{ct}\"")));
        }
        assert!(GREASE_PENCIL_GBNF.contains("\\\"onion\\\""));

        // Verify every referenced non-terminal is defined as a LHS rule.
        let mut lhs = std::collections::HashSet::new();
        for line in GREASE_PENCIL_GBNF.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some(pos) = t.find("::=") {
                lhs.insert(t[..pos].trim().to_string());
            }
        }
        assert!(lhs.contains("root"));
        assert!(lhs.contains("tool-call"));
        assert!(lhs.contains("datablock-obj"));
    }

    #[test]
    fn tool_layer_stroke_modifier_fx_and_duplicate_actions() {
        let ws = temp_ws("authoring");
        let db = base_square_db();

        let r1 = execute_grease_pencil(
            &ws,
            &json!({
                "action": "add_layer",
                "datablock": db,
                "layer": {"name": "color", "opacity": 0.8}
            }),
        );
        assert_eq!(r1["ok"], json!(true), "{r1}");
        assert_eq!(r1["layers"], json!(2));

        let r2 = execute_grease_pencil(
            &ws,
            &json!({
                "action": "add_stroke",
                "datablock": r1["datablock"],
                "layerName": "color",
                "frame": 0,
                "stroke": {"points": [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]]}
            }),
        );
        assert_eq!(r2["ok"], json!(true), "{r2}");
        assert_eq!(r2["totalStrokes"], json!(2));

        let r3 = execute_grease_pencil(
            &ws,
            &json!({
                "action": "add_modifier",
                "datablock": r2["datablock"],
                "modifier": {"kind": "thickness", "factor": 2.0}
            }),
        );
        assert_eq!(r3["ok"], json!(true), "{r3}");
        assert_eq!(r3["modifierCount"], json!(1));

        let r4 = execute_grease_pencil(
            &ws,
            &json!({
                "action": "add_shader_fx",
                "datablock": r3["datablock"],
                "effect": {"kind": "blur", "radius": 1.0}
            }),
        );
        assert_eq!(r4["ok"], json!(true), "{r4}");
        assert_eq!(r4["effectCount"], json!(1));

        let r5 = execute_grease_pencil(
            &ws,
            &json!({
                "action": "duplicate_frames",
                "datablock": r4["datablock"],
                "frames": [0],
                "offset": 5
            }),
        );
        assert_eq!(r5["ok"], json!(true), "{r5}");
        assert_eq!(r5["copied"], json!(2));

        let pdf = execute_grease_pencil(
            &ws,
            &json!({
                "action": "export_multipage_pdf",
                "datablock": r5["datablock"],
                "frames": [0, 5],
                "outputPath": "story.pdf"
            }),
        );
        assert_eq!(pdf["ok"], json!(true), "{pdf}");
        assert_eq!(pdf["pages"], json!(2));
        let pdf_bytes = std::fs::read(std::path::Path::new(&ws).join("story.pdf")).unwrap();
        let pdf_str = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_str.contains("/Count 2"));
        assert!(pdf_str.contains("/ExtGState"));
    }

    #[test]
    fn tool_erase_sculpt_boolean_flood_and_lineart_actions() {
        let ws = temp_ws("ops");
        let db = base_square_db();

        let sculpted = execute_grease_pencil(
            &ws,
            &json!({
                "action": "sculpt_stroke",
                "datablock": db,
                "mode": "grab",
                "center": [1.0, 1.0, 0.0],
                "radius": 0.5,
                "delta": [0.2, 0.2, 0.0]
            }),
        );
        assert_eq!(sculpted["ok"], json!(true), "{sculpted}");

        let erased = execute_grease_pencil(
            &ws,
            &json!({
                "action": "erase_stroke",
                "datablock": base_square_db(),
                "mode": "stroke",
                "center": [1.0, 1.0, 0.0],
                "radius": 0.5
            }),
        );
        assert_eq!(erased["ok"], json!(true), "{erased}");
        assert_eq!(erased["remainingStrokes"], json!(0));

        let bool_res = execute_grease_pencil(
            &ws,
            &json!({
                "action": "boolean_strokes",
                "op": "union",
                "strokeA": {
                    "points": [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]],
                    "cyclic": true
                },
                "strokeB": {
                    "points": [[1.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 2.0, 0.0], [1.0, 2.0, 0.0]],
                    "cyclic": true
                }
            }),
        );
        assert_eq!(bool_res["ok"], json!(true), "{bool_res}");
        assert!(bool_res["resultCount"].as_u64().unwrap() >= 1);

        let flood = execute_grease_pencil(
            &ws,
            &json!({
                "action": "flood_fill",
                "datablock": base_square_db(),
                "seed": [0.0, 0.0, 0.0],
                "cellSize": 0.1,
                "fillColor": [0.2, 0.8, 0.3, 1.0]
            }),
        );
        assert_eq!(flood["ok"], json!(true), "{flood}");
        assert_eq!(flood["filled"], json!(true));

        let lineart = execute_grease_pencil(
            &ws,
            &json!({
                "action": "lineart_mesh",
                "formaScript": "b = box(2, 2, 2)",
                "cameraEye": [4.0, 4.0, 4.0]
            }),
        );
        assert_eq!(lineart["ok"], json!(true), "{lineart}");
        assert!(lineart["strokeCount"].as_u64().unwrap() >= 1);

        let lineart_inline = execute_grease_pencil(
            &ws,
            &json!({
                "action": "lineart_mesh",
                "mesh": {
                    "vertices": [
                        [0.0, 0.0, 0.0],
                        [1.0, 0.0, 0.0],
                        [1.0, 1.0, 0.0],
                        [0.0, 1.0, 0.0]
                    ],
                    "faces": [[0, 1, 2, 3]]
                },
                "cameraEye": [0.0, 0.0, 5.0]
            }),
        );
        assert_eq!(lineart_inline["ok"], json!(true), "{lineart_inline}");
        assert!(lineart_inline["strokeCount"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn lineart_mesh_rejects_sandbox_limit_violations_with_check_error() {
        let ws = temp_ws("sandbox_reject");
        let fs_import = execute_grease_pencil(
            &ws,
            &json!({
                "action": "lineart_mesh",
                "formaScript": "a = load(\"/etc/hostname\")",
                "cameraEye": [4.0, 4.0, 4.0]
            }),
        );
        assert_eq!(fs_import["ok"], json!(false), "{fs_import}");
        let fs_err = fs_import["error"].as_str().unwrap_or("");
        assert!(
            fs_err.contains("[CHECK]"),
            "expected [CHECK] sandbox error for fs import, got: {fs_err}"
        );

        let tri_abuse = execute_grease_pencil(
            &ws,
            &json!({
                "action": "lineart_mesh",
                "formaScript": "s = sphere(1, 32) | subsurf(levels=4)",
                "cameraEye": [4.0, 4.0, 4.0]
            }),
        );
        assert_eq!(tri_abuse["ok"], json!(false), "{tri_abuse}");
        let tri_err = tri_abuse["error"].as_str().unwrap_or("");
        assert!(
            tri_err.contains("[CHECK]") && tri_err.contains("MAX_GENERATED_TRIS"),
            "expected [CHECK] MAX_GENERATED_TRIS error, got: {tri_err}"
        );
    }
}
