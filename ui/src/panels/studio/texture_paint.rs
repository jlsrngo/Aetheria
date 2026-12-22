use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TexturePaintState {
    pub brush_size: f32,
    pub opacity: f32,
    pub color: [f32; 4],
}

impl Default for TexturePaintState {
    fn default() -> Self {
        Self {
            brush_size: 16.0,
            opacity: 1.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }
}
