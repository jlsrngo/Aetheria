//! Non-destructive, geometry-only GLB processing via Aetheria's deterministic mesh modifiers.

use aetheria_rig::{
    gltf_model::LoadedGltfModel,
    mesh_modifiers::{apply_modifiers, ModifierSpec},
    parametric::forma_bridge::forma_mesh_to_glb as mesh_to_glb,
    part_mesh::MAX_VERTS_PER_PART,
    stage::load_static_glb_prop_mesh,
};
use serde_json::{json, Value};
use std::path::Path;

use crate::{
    paths::contains_path,
    tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path},
};

pub fn mesh_process_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "mesh_process",
            "description": "Apply Aetheria's deterministic geometry modifiers to small, static GLB. Supports untextured, white-material meshes only; preserves neither materials nor UVs. Rejects skin, animation, and modifier inputs unsupported by Aetheria. Writes new geometry-only GLB without overwriting input.",
            "parameters": {
                "type": "object",
                "properties": {
                    "inputPath": { "type": "string", "description": "Workspace-relative static .glb/.obj/.stl source path." },
                    "outputPath": { "type": "string", "description": "New workspace-relative destination path (.glb/.obj/.stl/.step/.3mf/.png/.svg); required unless inspectOnly=true." },
                    "inspectOnly": { "type": "boolean", "description": "Inspect mesh invariants & Forma semantic MeshFeatures without writing a file." },
                    "outputFormat": { "type": "string", "enum": ["glb", "obj", "stl", "step", "3mf", "png", "svg"], "description": "Optional Forma export format (inferred from outputPath extension if omitted)." },
                    "unit": { "type": "string", "enum": ["m", "cm", "mm", "um", "in", "ft"], "description": "Model unit for Forma export/inspection (default `m`)." },
                    "scale": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Optional [sx, sy, sz] non-uniform scale (Forma stateless mode)." },
                    "centerZ0": { "type": "boolean", "description": "Center XY and ground min Z = 0 via Forma (Forma stateless mode)." },
                    "decimateRatio": { "type": "number", "minimum": 0.05, "maximum": 1.0, "description": "Optional QEM decimation ratio via Forma." },
                    "targetFaces": { "type": "integer", "minimum": 4, "description": "Optional QEM target face count via Forma." },
                    "modifiers": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 4,
                        "items": {
                            "oneOf": [
                                {
                                    "type": "object",
                                    "properties": {
                                        "op": { "type": "string", "enum": ["subsurf"] },
                                        "level": { "type": "integer", "minimum": 1, "maximum": 2 }
                                    },
                                    "required": ["op", "level"],
                                    "additionalProperties": false
                                },
                                {
                                    "type": "object",
                                    "properties": {
                                        "op": { "type": "string", "enum": ["solidify"] },
                                        "thickness": { "type": "number", "minimum": 0.002, "maximum": 0.05 }
                                    },
                                    "required": ["op", "thickness"],
                                    "additionalProperties": false
                                },
                                {
                                    "type": "object",
                                    "properties": {
                                        "op": { "type": "string", "enum": ["cloth_folds"] },
                                        "amp": { "type": "number", "minimum": 0.0, "maximum": 0.08 },
                                        "freq": { "type": "number", "minimum": 1.0, "maximum": 16.0 }
                                    },
                                    "required": ["op", "amp", "freq"],
                                    "additionalProperties": false
                                },
                                {
                                    "type": "object",
                                    "properties": {
                                        "op": { "type": "string", "enum": ["shrinkwrap"] },
                                        "target_radius": { "type": "number", "exclusiveMinimum": 0.01, "maximum": 1.5 },
                                        "offset": { "type": "number", "minimum": 0.0, "maximum": 0.25 }
                                    },
                                    "required": ["op", "target_radius", "offset"],
                                    "additionalProperties": false
                                },
                                {
                                    "type": "object",
                                    "properties": {
                                        "op": { "type": "string", "enum": ["curve_ribbon"] },
                                        "width_taper": { "type": "number", "minimum": 0.0, "maximum": 0.95 },
                                        "twist_deg": { "type": "number", "minimum": -180.0, "maximum": 180.0 }
                                    },
                                    "required": ["op", "width_taper", "twist_deg"],
                                    "additionalProperties": false
                                }
                            ]
                        },
                        "description": "Aetheria ModifierSpec list, e.g. [{\"op\":\"subsurf\",\"level\":1}] or [{\"op\":\"solidify\",\"thickness\":0.01}]."
                    }
                },
                "required": ["inputPath"],
                "additionalProperties": false
            }
        }
    })
}

pub async fn execute_mesh_process(workspace_dir: &str, args: &Value) -> Value {
    let Some(obj) = args.as_object() else {
        return json!({ "ok": false, "error": "mesh_process arguments must be an object" });
    };
    if obj
        .keys()
        .any(|key| !matches!(key.as_str(), "inputPath" | "outputPath" | "modifiers" | "inspectOnly" | "outputFormat" | "unit" | "scale" | "centerZ0" | "decimateRatio" | "targetFaces"))
    {
        return json!({ "ok": false, "error": "mesh_process received an unknown argument" });
    }
    let Some(input_rel) = args
        .get("inputPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json!({ "ok": false, "error": "mesh_process requires inputPath" });
    };

    if args.get("modifiers").is_none() {
        return execute_forma_mesh_process(workspace_dir, input_rel, args).await;
    }

    let Some(output_rel) = args
        .get("outputPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json!({ "ok": false, "error": "mesh_process requires outputPath" });
    };
    let Some(raw_modifiers) = args.get("modifiers").and_then(Value::as_array) else {
        return json!({ "ok": false, "error": "modifiers must be a non-empty array" });
    };
    if raw_modifiers.is_empty() || raw_modifiers.len() > 4 {
        return json!({ "ok": false, "error": "modifiers must contain 1..=4 operations" });
    }
    for raw in raw_modifiers {
        let Some(modifier) = raw.as_object() else {
            return json!({ "ok": false, "error": "each modifier must be an object" });
        };
        let Some(op) = raw.get("op").and_then(Value::as_str) else {
            return json!({ "ok": false, "error": "each modifier requires an op" });
        };
        let allowed: &[&str] = match op {
            "subsurf" => &["op", "level"],
            "solidify" => &["op", "thickness"],
            "cloth_folds" => &["op", "amp", "freq"],
            "shrinkwrap" => &["op", "target_radius", "offset"],
            "curve_ribbon" => &["op", "width_taper", "twist_deg"],
            _ => {
                return json!({ "ok": false, "error": format!("unsupported mesh modifier '{op}'") })
            }
        };
        let required: &[&str] = match op {
            "subsurf" => &["level"],
            "solidify" => &["thickness"],
            "cloth_folds" => &["amp", "freq"],
            "shrinkwrap" => &["target_radius", "offset"],
            "curve_ribbon" => &["width_taper", "twist_deg"],
            _ => unreachable!("op already allowlisted"),
        };
        if modifier.keys().any(|k| !allowed.contains(&k.as_str())) {
            return json!({ "ok": false, "error": format!("modifier '{op}' has unknown fields") });
        }
        if required.iter().any(|key| !modifier.contains_key(*key)) {
            return json!({ "ok": false, "error": format!("modifier '{op}' is missing required fields") });
        }
    }
    let modifiers: Vec<ModifierSpec> =
        match serde_json::from_value(Value::Array(raw_modifiers.clone())) {
            Ok(value) => value,
            Err(error) => {
                return json!({ "ok": false, "error": format!("invalid modifiers: {error}") })
            }
        };
    if let Err(error) = aetheria_rig::mesh_modifiers::validate_modifiers(&modifiers, "mesh_process")
    {
        return json!({ "ok": false, "error": error });
    }

    let ws = Path::new(workspace_dir);
    let input = match resolve_isolated_path(workspace_dir, input_rel) {
        Ok(path) if contains_path(ws, &path) => path,
        Ok(_) => return json!({ "ok": false, "error": "inputPath escapes isolated workspace" }),
        Err(error) => return json!({ "ok": false, "error": error }),
    };
    let output = match resolve_writable_isolated_path(workspace_dir, output_rel) {
        Ok(path) if contains_path(ws, &path) => path,
        Ok(_) => return json!({ "ok": false, "error": "outputPath escapes isolated workspace" }),
        Err(error) => return json!({ "ok": false, "error": error }),
    };
    if input == output {
        return json!({ "ok": false, "error": "outputPath must differ from inputPath" });
    }
    if output.starts_with(&input) {
        return json!({ "ok": false, "error": "outputPath cannot be inside inputPath" });
    }
    if !input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
        || !output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
    {
        return json!({ "ok": false, "error": "inputPath and outputPath must use .glb extension" });
    }

    const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;
    match tokio::fs::symlink_metadata(&input).await {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return json!({ "ok": false, "error": "inputPath must be a regular file, not a symlink or directory" });
        }
        Ok(metadata) if metadata.len() <= MAX_INPUT_BYTES => {}
        Ok(metadata) => {
            return json!({ "ok": false, "error": format!("input GLB is {} bytes; limit is {}", metadata.len(), MAX_INPUT_BYTES) })
        }
        Err(error) => {
            return json!({ "ok": false, "error": format!("failed inspecting inputPath: {error}") })
        }
    }
    let bytes = match tokio::fs::read(&input).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return json!({ "ok": false, "error": format!("failed reading inputPath: {error}") })
        }
    };
    let input_label = input_rel.to_string();
    let processed =
        tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, usize, usize), String> {
            let model = LoadedGltfModel::load_from_bytes(&bytes, &input_label)?;
            if !model.skins.is_empty() || !model.animations.is_empty() {
                return Err(
                    "skinned or animated GLB is unsupported; input was not modified".into(),
                );
            }
            if !model.textures.is_empty()
                || model
                    .meshes
                    .iter()
                    .flat_map(|m| &m.primitives)
                    .any(|p| p.texture_idx.is_some() || p.base_color != [1.0; 4])
            {
                return Err(
                    "textured or non-white material GLB is unsupported; input was not modified"
                        .into(),
                );
            }
            let (mut mesh, _) = load_static_glb_prop_mesh(&bytes, &input_label)?;
            if mesh.vertices.len() > MAX_VERTS_PER_PART {
                return Err(format!(
                    "mesh has {} vertices; limit is {}",
                    mesh.vertices.len(),
                    MAX_VERTS_PER_PART
                ));
            }
            apply_modifiers(&mut mesh, &modifiers, "mesh_process")?;
            let vertices = mesh.vertices.len();
            let triangles = mesh.indices.len() / 3;
            Ok((mesh_to_glb(&mesh)?, vertices, triangles))
        })
        .await;
    let (glb, vertices, triangles) = match processed {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => return json!({ "ok": false, "error": error }),
        Err(error) => {
            return json!({ "ok": false, "error": format!("mesh processing task failed: {error}") })
        }
    };
    if let Some(parent) = output.parent() {
        if let Err(error) = tokio::fs::create_dir_all(parent).await {
            return json!({ "ok": false, "error": format!("failed creating output directory: {error}") });
        }
        if !contains_path(ws, parent) {
            return json!({ "ok": false, "error": "output parent escapes isolated workspace after creation" });
        }
    }
    let mut file = match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)
        .await
    {
        Ok(file) => file,
        Err(error) => {
            return json!({ "ok": false, "error": format!("outputPath must be new and writable: {error}") })
        }
    };
    use tokio::io::AsyncWriteExt;
    if let Err(error) = file.write_all(&glb).await {
        drop(file);
        if let Err(cleanup_error) = tokio::fs::remove_file(&output).await {
            return json!({ "ok": false, "error": format!("failed writing output GLB: {error}; cleanup failed: {cleanup_error}") });
        }
        return json!({ "ok": false, "error": format!("failed writing output GLB: {error}") });
    }
    if let Err(error) = file.sync_all().await {
        drop(file);
        if let Err(cleanup_error) = tokio::fs::remove_file(&output).await {
            return json!({ "ok": false, "error": format!("failed syncing output GLB: {error}; cleanup failed: {cleanup_error}") });
        }
        return json!({ "ok": false, "error": format!("failed syncing output GLB: {error}") });
    }
    json!({
        "ok": true,
        "inputPath": input_rel,
        "outputPath": output_rel,
        "vertices": vertices,
        "triangles": triangles,
        "warning": "Output is geometry-only. UVs and materials are not preserved; source remains unchanged."
    })
}

async fn execute_forma_mesh_process(workspace_dir: &str, input_rel: &str, args: &Value) -> Value {
    use aetheria_rig::parametric::forma_bridge::{
        forma_inspect_mesh_bytes, forma_process_mesh_bytes, MeshProcessRequest, Unit,
    };

    let ws = Path::new(workspace_dir);
    let input = match resolve_isolated_path(workspace_dir, input_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let in_bytes = match tokio::fs::read(&input).await {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": format!("failed reading input mesh: {e}") }),
    };
    let in_fmt = input.extension().and_then(|s| s.to_str()).unwrap_or("glb").to_string();
    let unit_str = args.get("unit").and_then(Value::as_str).unwrap_or("m");
    let unit = match Unit::parse(unit_str) {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    if args.get("inspectOnly").and_then(Value::as_bool).unwrap_or(false) {
        return match forma_inspect_mesh_bytes(&in_bytes, &in_fmt, None, input_rel, unit) {
            Ok(rep) => json!({
                "ok": true,
                "inputPath": input_rel,
                "invariants": rep.invariants,
                "features": rep.features,
                "summary": rep.summary_text,
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        };
    }

    let Some(output_rel) = args
        .get("outputPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json!({ "ok": false, "error": "mesh_process requires outputPath (or inspectOnly=true)" });
    };
    let output = match resolve_writable_isolated_path(workspace_dir, output_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    if !contains_path(ws, output.parent().unwrap_or(ws)) {
        return json!({ "ok": false, "error": "output parent escapes isolated workspace" });
    }
    let scale = match args.get("scale").and_then(Value::as_array) {
        Some(arr) if arr.len() == 3 => {
            let (Some(sx), Some(sy), Some(sz)) = (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64()) else {
                return json!({ "ok": false, "error": "scale elements must be numbers" });
            };
            Some([sx, sy, sz])
        }
        Some(_) => return json!({ "ok": false, "error": "scale must be a 3-element array" }),
        None => None,
    };
    let center_z0 = args.get("centerZ0").and_then(Value::as_bool).unwrap_or(false);
    let decimate_ratio = args.get("decimateRatio").and_then(Value::as_f64);
    let target_faces = args.get("targetFaces").and_then(Value::as_u64).map(|n| n as usize);
    let out_fmt = args
        .get("outputFormat")
        .and_then(Value::as_str)
        .or_else(|| output.extension().and_then(|s| s.to_str()))
        .unwrap_or("glb")
        .to_string();

    let res = match tokio::task::spawn_blocking(move || {
        forma_process_mesh_bytes(MeshProcessRequest {
            bytes: &in_bytes,
            input_format: &in_fmt,
            output_format: &out_fmt,
            yup: None,
            scale,
            center_z0,
            decimate_ratio,
            target_faces,
            preview_size: 256,
            output_unit: unit,
        })
    })
    .await
    {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return json!({ "ok": false, "error": e }),
        Err(e) => return json!({ "ok": false, "error": format!("forma mesh_process task failed: {e}") }),
    };

    if let Some(parent) = output.parent() {
        if let Err(e) = tokio::fs::create_dir_all(parent).await {
            return json!({ "ok": false, "error": format!("failed creating output directory: {e}") });
        }
        if !contains_path(ws, parent) {
            return json!({ "ok": false, "error": "output parent escapes isolated workspace after creation" });
        }
    }
    let mut file = match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)
        .await
    {
        Ok(f) => f,
        Err(e) => return json!({ "ok": false, "error": format!("outputPath must be new and writable: {e}") }),
    };
    use tokio::io::AsyncWriteExt;
    if let Err(e) = file.write_all(&res.bytes).await {
        let _ = tokio::fs::remove_file(&output).await;
        return json!({ "ok": false, "error": format!("failed writing output: {e}") });
    }
    if let Err(e) = file.sync_all().await {
        let _ = tokio::fs::remove_file(&output).await;
        return json!({ "ok": false, "error": format!("failed syncing output: {e}") });
    }
    json!({
        "ok": true,
        "engine": "forma",
        "inputPath": input_rel,
        "outputPath": output_rel,
        "bytes": res.bytes.len(),
        "invariants": res.invariants,
        "features": res.features,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::now_ms;

    #[tokio::test]
    async fn mesh_process_writes_new_glb_and_rejects_overwrite_or_traversal() {
        let root = std::env::temp_dir().join(format!("aetheria_mesh_process_{}", now_ms()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let source =
            mesh_to_glb(&aetheria_rig::mesh::uv_sphere(0.5, 6, 8))
                .unwrap();
        tokio::fs::write(root.join("source.glb"), &source)
            .await
            .unwrap();
        let ws = root.to_string_lossy().to_string();
        let args = json!({
            "inputPath": "source.glb",
            "outputPath": "processed.glb",
            "modifiers": [{"op":"subsurf","level":1}]
        });
        let result = execute_mesh_process(&ws, &args).await;
        assert_eq!(result["ok"], true, "{result}");
        assert!(root.join("processed.glb").is_file());
        assert_eq!(
            tokio::fs::read(root.join("source.glb")).await.unwrap(),
            source
        );
        assert_eq!(
            execute_mesh_process(&ws, &args).await["ok"],
            false,
            "existing output must not be overwritten"
        );
        let traversal = execute_mesh_process(&ws, &json!({
            "inputPath":"source.glb", "outputPath":"../outside.glb", "modifiers":[{"op":"subsurf","level":1}]
        })).await;
        assert_eq!(traversal["ok"], false);
        let malformed = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "outputPath": "malformed.glb",
                "modifiers": [null]
            }),
        )
        .await;
        assert_eq!(malformed["ok"], false);
        let unsupported_curve_like = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "outputPath": "curve.glb",
                "modifiers": [{"op": "curve_ribbon", "width_taper": 0.1, "twist_deg": 10.0}]
            }),
        )
        .await;
        assert_eq!(
            unsupported_curve_like["ok"], true,
            "{unsupported_curve_like}"
        );
        assert!(root.join("curve.glb").is_file());
        let unsupported_modifier = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "outputPath": "unsupported.glb",
                "modifiers": [{"op": "unsupported_modifier"}]
            }),
        )
        .await;
        assert_eq!(unsupported_modifier["ok"], false);
        let missing_fields = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "outputPath": "missing.glb",
                "modifiers": [{"op": "subsurf"}]
            }),
        )
        .await;
        assert_eq!(missing_fields["ok"], false);

        // Forma stateless inspect & process (.step export)
        let inspected = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "inspectOnly": true
            }),
        )
        .await;
        assert_eq!(inspected["ok"], true, "{inspected}");
        assert!(inspected["summary"].as_str().unwrap_or("").contains("V="));

        let exported_step = execute_mesh_process(
            &ws,
            &json!({
                "inputPath": "source.glb",
                "outputPath": "scaled.step",
                "centerZ0": true,
                "scale": [1.0, 1.0, 1.0],
                "unit": "mm"
            }),
        )
        .await;
        assert_eq!(exported_step["ok"], true, "{exported_step}");
        assert!(root.join("scaled.step").is_file());

        let _ = tokio::fs::remove_dir_all(root).await;
    }
}
