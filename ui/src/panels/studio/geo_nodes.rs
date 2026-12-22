use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoNodeItem {
    pub id: String,
    pub kind: String,
    pub position: [f32; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeoNodesState {
    pub nodes: Vec<GeoNodeItem>,
    pub selected_node: Option<String>,
    pub zoom: f32,
}
