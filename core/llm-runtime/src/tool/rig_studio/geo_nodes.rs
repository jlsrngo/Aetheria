use crate::tool::path_guard::resolve_writable_isolated_path;
use geometry::core::MeshInvariants;
use geometry::lang::session::new_sandboxed_forma_scene;
use geometry::nodes::GeometryNodeGraph;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

use super::args::{forma_str_arg, forma_write_workspace_file};

pub(crate) fn execute_geo_nodes_action(workspace_dir: &str, args: &Value) -> Value {
    let t0 = Instant::now();
    let time_s = args.get("timeS").and_then(Value::as_f64).unwrap_or(0.0);
    let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(false);

    let mut graph_map: BTreeMap<String, GeometryNodeGraph> = BTreeMap::new();
    if let Some(gv) = args.get("graph") {
        let g: GeometryNodeGraph = match serde_json::from_value(gv.clone()) {
            Ok(g) => g,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_GEO_GRAPH",
                    "error": format!("[CHECK] invalid `graph` JSON: {e}")
                });
            }
        };
        let part_name = forma_str_arg(args, "part").unwrap_or("procedural_mesh").to_string();
        graph_map.insert(part_name, g);
    }
    if let Some(gsv) = args.get("graphs") {
        let Some(obj) = gsv.as_object() else {
            return json!({
                "ok": false,
                "errorCode": "INVALID_ARGUMENT",
                "error": "[CHECK] `graphs` must be an object mapping part names to GeometryNodeGraph JSON"
            });
        };
        for (name, val) in obj {
            let g: GeometryNodeGraph = match serde_json::from_value(val.clone()) {
                Ok(g) => g,
                Err(e) => {
                    return json!({
                        "ok": false,
                        "errorCode": "INVALID_GEO_GRAPH",
                        "error": format!("[CHECK] invalid `graphs.{name}` JSON: {e}")
                    });
                }
            };
            graph_map.insert(name.clone(), g);
        }
    }

    if graph_map.is_empty() {
        return json!({
            "ok": false,
            "errorCode": "MISSING_ARGUMENT",
            "error": "[CHECK] `geo_nodes` requires `graph` or `graphs` (`{ nodes, outputNode }`)"
        });
    }

    let mut scene = new_sandboxed_forma_scene();
    scene.strict_manifold = strict;
    let mut external: BTreeMap<String, geometry::core::PolyMesh> = BTreeMap::new();
    let mut part_reports = Vec::with_capacity(graph_map.len());

    for (name, graph) in &graph_map {
        let mesh = match graph.evaluate_mesh_with_time(&external, time_s) {
            Ok(m) => m,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "GEO_NODES_EVAL_ERROR",
                    "part": name,
                    "error": e
                });
            }
        };
        let inv = MeshInvariants::compute(&mesh);
        if strict && (!inv.watertight || inv.non_manifold_edges > 0) {
            return json!({
                "ok": false,
                "errorCode": "GEO_NODES_NON_MANIFOLD",
                "part": name,
                "error": format!(
                    "[CHECK] part '{name}' failed strict watertight check (watertight={}, nonManifold={})",
                    inv.watertight, inv.non_manifold_edges
                )
            });
        }
        let bb = mesh.aabb();
        let verts = mesh.verts.len();
        let faces = mesh.faces.len();
        external.insert(name.clone(), mesh.clone());
        if let Err(e) = scene.set_part(name.clone(), mesh) {
            return json!({
                "ok": false,
                "errorCode": "GEO_NODES_SCENE_ERROR",
                "part": name,
                "error": format!("{e}")
            });
        }
        part_reports.push(json!({
            "name": name,
            "verts": verts,
            "faces": faces,
            "watertight": inv.watertight,
            "nonManifoldEdges": inv.non_manifold_edges,
            "boundaryEdges": inv.boundary_edges,
            "genus": inv.genus,
            "bboxMin": [bb.min.x, bb.min.y, bb.min.z],
            "bboxMax": [bb.max.x, bb.max.y, bb.max.z],
        }));
    }

    let mut exported = None;
    if let Some(rel) = forma_str_arg(args, "outputPath") {
        let abs = match resolve_writable_isolated_path(workspace_dir, rel) {
            Ok(p) => p,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "PATH_ISOLATION_ERROR",
                    "outputPath": rel,
                    "error": e
                });
            }
        };
        let bytes = match scene.export_scene_glb_bytes(true) {
            Ok(b) => b,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "GEO_NODES_EXPORT_ERROR",
                    "outputPath": rel,
                    "error": format!("{e}")
                });
            }
        };
        if let Err(e) = forma_write_workspace_file(&abs, &bytes) {
            return json!({
                "ok": false,
                "errorCode": "GEO_NODES_WRITE_ERROR",
                "outputPath": rel,
                "error": e
            });
        }
        exported = Some(json!({
            "outputPath": rel,
            "format": "glb",
            "bytes": bytes.len(),
            "parts": part_reports.len(),
        }));
    }

    json!({
        "ok": true,
        "action": "geo_nodes",
        "elapsedMs": t0.elapsed().as_secs_f64() * 1000.0,
        "parts": part_reports,
        "export": exported,
    })
}
