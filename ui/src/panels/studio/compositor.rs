use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompositorNodeItem {
    pub id: String,
    pub kind: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompositorState {
    pub nodes: Vec<CompositorNodeItem>,
    pub selected_node: Option<String>,
}
