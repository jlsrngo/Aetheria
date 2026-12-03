//! Non-destructive, geometry-only GLB processing via Aetheria's deterministic mesh modifiers.

use aetheria_rig::{
    gltf_model::LoadedGltfModel,
    mesh_modifiers::{apply_modifiers, ModifierSpec},
    part_mesh::MAX_VERTS_PER_PART,
    sdf_extrude::mesh_to_glb,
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
            "description": "Apply Aetheria's deterministic geometry modifiers to a small, static GLB. Only untextured, white-material GLBs are supported. Writes a new geometry-only GLB; never overwrites input. Material, UV, skin, and animation data are not preserved.",
            "parameters": {
                "type": "object",
                "properties": {
                    "inputPath": { "type": "string", "description": "Workspace-relative static .glb source path." },
                    "outputPath": { "type": "string", "description": "New workspace-relative .glb destination path; must not already exist." },
                    "modifiers": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 4,
                        "items": { "type": "object" },
                        "description": "Aetheria ModifierSpec list, e.g. [{\"op\":\"subsurf\",\"level\":1}] or [{\"op\":\"solidify\",\"thickness\":0.01}]."
                    }
                },
                "required": ["inputPath", "outputPath", "modifiers"],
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
        .any(|key| !matches!(key.as_str(), "inputPath" | "outputPath" | "modifiers"))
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
        let Some(op) = raw.get("op").and_then(Value::as_str) else {
            return json!({ "ok": false, "error": "each modifier requires an op" });
        };
        let allowed: &[&str] = match op {
            "subsurf" => &["op", "level"],
            "solidify" => &["op", "thickness"],
            "cloth_folds" => &["op", "amp", "freq"],
            "shrinkwrap" => &["op", "target_radius", "offset"],
            _ => {
                return json!({ "ok": false, "error": format!("unsupported mesh modifier '{op}'") })
            }
        };
        if raw
            .as_object()
            .map_or(true, |m| m.keys().any(|k| !allowed.contains(&k.as_str())))
        {
            return json!({ "ok": false, "error": format!("modifier '{op}' has unknown fields") });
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
    match tokio::fs::metadata(&input).await {
        Ok(meta) if meta.len() <= MAX_INPUT_BYTES => {}
        Ok(meta) => {
            return json!({ "ok": false, "error": format!("input GLB is {} bytes; limit is {}", meta.len(), MAX_INPUT_BYTES) })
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
            let (mut mesh, texture) = load_static_glb_prop_mesh(&bytes, &input_label)?;
            let model = LoadedGltfModel::load_from_bytes(&bytes, &input_label)?;
            if !model.skins.is_empty() || !model.animations.is_empty() {
                return Err(
                    "skinned or animated GLB is unsupported; input was not modified".into(),
                );
            }
            if texture.is_some()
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
    json!({
        "ok": true,
        "inputPath": input_rel,
        "outputPath": output_rel,
        "vertices": vertices,
        "triangles": triangles,
        "warning": "Output is geometry-only. UVs and materials are not preserved; source remains unchanged."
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
            aetheria_rig::sdf_extrude::mesh_to_glb(&aetheria_rig::mesh::uv_sphere(0.5, 6, 8))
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
        let _ = tokio::fs::remove_dir_all(root).await;
    }
}
