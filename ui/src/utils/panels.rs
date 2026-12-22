use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelVisibility {
    Open,
    Collapsed,
    Hidden,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelLayoutEntry {
    pub id: String,
    pub title: String,
    pub visibility: PanelVisibility,
    pub width_ratio: f32,
}
