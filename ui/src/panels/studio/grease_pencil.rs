use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpLayerSummary {
    pub id: String,
    pub name: String,
    pub opacity: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GreasePencilState {
    pub layers: Vec<GpLayerSummary>,
    pub active_layer_id: Option<String>,
}
