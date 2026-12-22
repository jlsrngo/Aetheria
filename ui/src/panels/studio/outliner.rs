use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlinerNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub children: Vec<OutlinerNode>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutlinerState {
    pub nodes: Vec<OutlinerNode>,
    pub selected_id: Option<String>,
    pub filter: String,
}
