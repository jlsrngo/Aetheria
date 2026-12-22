use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderNodeItem {
    pub id: String,
    pub op: String,
    pub position: [f32; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShaderEditorState {
    pub nodes: Vec<ShaderNodeItem>,
    pub selected_node: Option<String>,
    pub zoom: f32,
}
