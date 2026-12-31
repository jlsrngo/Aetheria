use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoNodeItem {
    pub id: String,
    pub kind: String,
    pub position: [f32; 2],
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub input_a: Option<String>,
    #[serde(default)]
    pub input_b: Option<String>,
    #[serde(default)]
    pub params: Value,
}

fn default_true() -> bool {
    true
}

impl GeoNodeItem {
    pub fn preset(id: String, kind: &str, idx: usize, prev_id: Option<String>) -> Self {
        let (input_a, input_b, params) = match kind {
            "quad_sphere" => (None, None, json!({ "radius": 0.10, "subdivisions": 3 })),
            "cube" => (None, None, json!({ "sx": 0.18, "sy": 0.18, "sz": 0.18 })),
            "head_form" => (
                None,
                None,
                json!({ "height": 0.24, "width_ratio": 0.78, "depth_ratio": 0.80, "jaw_width": 0.72, "chin_width": 0.38, "sub": 4 }),
            ),
            "transform" => (
                prev_id,
                None,
                json!({ "translate": [0.0, 0.0, 0.0], "rotate_deg": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }),
            ),
            "smooth_boolean" => (
                prev_id,
                None,
                json!({ "op": "union", "blend": 0.025, "voxel_size": 0.008 }),
            ),
            "subdivide" => (prev_id, None, json!({ "levels": 1, "crease_sharp": false })),
            "solidify" => (prev_id, None, json!({ "thickness": 0.008, "open_top": false })),
            "mirror_mesh" => (
                prev_id,
                None,
                json!({ "axis": "x", "use_clip": false, "merge_threshold": 0.0001, "union": false }),
            ),
            "set_shade_smooth" => (prev_id, None, json!({ "smooth": true })),
            _ => (
                prev_id,
                None,
                json!({ "translate": [0.0, 0.0, 0.0], "rotate_deg": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }),
            ),
        };
        Self {
            id,
            kind: kind.to_string(),
            position: [idx as f32 * 40.0, 20.0],
            enabled: true,
            input_a,
            input_b,
            params,
        }
    }

    pub fn summary_line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(a) = &self.input_a {
            parts.push(format!("in={a}"));
        }
        if let Some(b) = &self.input_b {
            parts.push(format!("b={b}"));
        }
        if let Some(obj) = self.params.as_object() {
            for (k, v) in obj.iter().take(3) {
                parts.push(format!("{k}={v}"));
            }
        }
        parts.join("  ")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeoNodesState {
    pub nodes: Vec<GeoNodeItem>,
    pub selected_node: Option<String>,
    pub zoom: f32,
    #[serde(default)]
    pub evaluating: bool,
    #[serde(default)]
    pub last_summary: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_output_path: Option<String>,
}

impl GeoNodesState {
    pub fn add_node_preset(&mut self, kind: &str) {
        let prev_enabled = self
            .nodes
            .iter()
            .rev()
            .find(|n| n.enabled)
            .map(|n| n.id.clone());
        let second_prev = if kind == "smooth_boolean" {
            self.nodes
                .iter()
                .rev()
                .filter(|n| n.enabled)
                .nth(1)
                .map(|n| n.id.clone())
        } else {
            None
        };
        let n = self.nodes.len() + 1;
        let id = format!("{kind}_{n}");
        let mut item = GeoNodeItem::preset(id.clone(), kind, n, prev_enabled);
        if kind == "smooth_boolean" {
            if let Some(a) = second_prev {
                item.input_b = item.input_a.take();
                item.input_a = Some(a);
            }
        }
        self.selected_node = Some(id);
        self.nodes.push(item);
    }

    pub fn remove_node(&mut self, id: &str) {
        self.nodes.retain(|n| n.id != id);
        if self.selected_node.as_deref() == Some(id) {
            self.selected_node = self.nodes.last().map(|n| n.id.clone());
        }
    }

    pub fn toggle_node(&mut self, id: &str) {
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            n.enabled = !n.enabled;
        }
    }

    pub fn nudge_primary_param(&mut self, id: &str, delta: f64) {
        let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        let Some(obj) = node.params.as_object_mut() else {
            return;
        };
        match node.kind.as_str() {
            "quad_sphere" => {
                let r = obj.get("radius").and_then(Value::as_f64).unwrap_or(0.10);
                obj.insert("radius".into(), json!((r + delta).clamp(0.01, 2.0)));
            }
            "head_form" => {
                let jw = obj.get("jaw_width").and_then(Value::as_f64).unwrap_or(0.72);
                obj.insert("jaw_width".into(), json!((jw + delta * 2.0).clamp(0.45, 1.0)));
            }
            "smooth_boolean" => {
                let b = obj.get("blend").and_then(Value::as_f64).unwrap_or(0.025);
                obj.insert("blend".into(), json!((b + delta).clamp(0.0, 0.12)));
            }
            "solidify" => {
                let t = obj.get("thickness").and_then(Value::as_f64).unwrap_or(0.008);
                obj.insert("thickness".into(), json!((t + delta * 0.5).clamp(0.001, 0.1)));
            }
            "subdivide" => {
                let lv = obj.get("levels").and_then(Value::as_u64).unwrap_or(1) as i64;
                let step = if delta >= 0.0 { 1 } else { -1 };
                obj.insert("levels".into(), json!((lv + step).clamp(1, 3)));
            }
            "transform" => {
                let mut tr = [0.0, 0.0, 0.0];
                if let Some(arr) = obj.get("translate").and_then(Value::as_array) {
                    for (i, v) in arr.iter().take(3).enumerate() {
                        tr[i] = v.as_f64().unwrap_or(0.0);
                    }
                }
                tr[2] += delta;
                obj.insert("translate".into(), json!(tr));
            }
            _ => {}
        }
    }

    pub fn build_graph_json(&self) -> Result<Value, String> {
        let enabled: Vec<&GeoNodeItem> = self.nodes.iter().filter(|n| n.enabled).collect();
        if enabled.is_empty() {
            return Err("Add at least one enabled procedural node before evaluating.".to_string());
        }
        let mut map = serde_json::Map::new();
        let mut last_id: Option<String> = None;
        for node in &enabled {
            let mut obj = node
                .params
                .as_object()
                .cloned()
                .unwrap_or_default();
            obj.insert("kind".to_string(), json!(node.kind));
            match node.kind.as_str() {
                "smooth_boolean" => {
                    let a = node
                        .input_a
                        .clone()
                        .or_else(|| last_id.clone())
                        .ok_or_else(|| format!("smooth_boolean '{}' requires two input nodes", node.id))?;
                    let b = node
                        .input_b
                        .clone()
                        .or_else(|| last_id.clone())
                        .ok_or_else(|| format!("smooth_boolean '{}' requires second input node", node.id))?;
                    obj.insert("a".to_string(), json!(a));
                    obj.insert("b".to_string(), json!(b));
                }
                "quad_sphere" | "cube" | "head_form" => {}
                _ => {
                    let inp = node
                        .input_a
                        .clone()
                        .or_else(|| last_id.clone())
                        .ok_or_else(|| format!("node '{}' requires a previous mesh node", node.id))?;
                    obj.insert("input".to_string(), json!(inp));
                }
            }
            map.insert(node.id.clone(), Value::Object(obj));
            last_id = Some(node.id.clone());
        }
        let output_node = last_id.ok_or_else(|| "No output node".to_string())?;
        Ok(json!({
            "nodes": Value::Object(map),
            "outputNode": output_node,
        }))
    }

    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Procedural Mode"))
            .children(self.nodes.iter().map(|node| {
                let row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(node.kind.clone()))
                    .child(div().text_xs().child(node.id.clone()));
                if self.selected_node.as_deref() == Some(node.id.as_str()) {
                    row.font_semibold()
                } else {
                    row
                }
            }))
    }
}

#[derive(Debug, Clone)]
pub struct GeoNodesEvalOutput {
    pub summary: String,
    pub output_path: Option<String>,
}

#[cfg(feature = "engine")]
pub fn evaluate_geo_nodes_sync(
    graph_json: Value,
    workspace_root: Option<String>,
) -> Result<GeoNodesEvalOutput, String> {
    let output_path = workspace_root
        .as_ref()
        .map(|_| "models/procedural_preview.glb".to_string());
    let req_json = json!({
        "graph": graph_json,
        "part": "procedural_mesh",
        "timeS": 0.0,
        "exportGlb": false,
        "outputPath": output_path,
        "workspaceDir": workspace_root,
    });
    let req: studio_host::studio::engine_routes::GeoNodesEvalHttpRequest =
        serde_json::from_value(req_json)
            .map_err(|e| format!("Invalid procedural graph: {e}"))?;
    let val = studio_host::studio::engine_routes::evaluate_geo_nodes_http(&req)
        .map_err(|(_, e)| e)?;
    let part = val["parts"].as_array().and_then(|a| a.first());
    let verts = part.and_then(|p| p["verts"].as_u64()).unwrap_or(0);
    let faces = part.and_then(|p| p["faces"].as_u64()).unwrap_or(0);
    let wt = part
        .and_then(|p| p["watertight"].as_bool())
        .unwrap_or(false);
    let saved = val["outputPath"].as_str().map(str::to_string);
    Ok(GeoNodesEvalOutput {
        summary: format!(
            "V={verts} F={faces} WT={}",
            if wt { "ok" } else { "open" }
        ),
        output_path: saved,
    })
}

#[cfg(not(feature = "engine"))]
pub fn evaluate_geo_nodes_sync(
    _graph_json: Value,
    _workspace_root: Option<String>,
) -> Result<GeoNodesEvalOutput, String> {
    Err("Procedural Mode evaluation requires --features engine".to_string())
}
