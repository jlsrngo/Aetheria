use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsPanelState {
    pub running: bool,
    pub frame: u32,
    pub substeps: u32,
    pub gravity_y: f32,
}

impl Default for PhysicsPanelState {
    fn default() -> Self {
        Self {
            running: false,
            frame: 0,
            substeps: 10,
            gravity_y: -9.81,
        }
    }
}
