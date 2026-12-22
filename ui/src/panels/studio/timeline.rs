use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineState {
    pub current_frame: u32,
    pub start_frame: u32,
    pub end_frame: u32,
    pub fps: u32,
    pub zoom: f32,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            current_frame: 0,
            start_frame: 0,
            end_frame: 240,
            fps: 24,
            zoom: 1.0,
        }
    }
}
