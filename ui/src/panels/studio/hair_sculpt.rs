use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HairSculptState {
    pub brush_radius: f32,
    pub strength: f32,
    pub active_tool: String,
}

impl Default for HairSculptState {
    fn default() -> Self {
        Self {
            brush_radius: 0.25,
            strength: 0.5,
            active_tool: "comb".to_string(),
        }
    }
}
