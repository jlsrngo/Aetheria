use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedViewportState {
    pub width: u32,
    pub height: u32,
    pub camera_fov_deg: f32,
    pub wireframe: bool,
}

impl Default for UnifiedViewportState {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            camera_fov_deg: 45.0,
            wireframe: false,
        }
    }
}
