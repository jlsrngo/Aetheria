use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigStudioState {
    pub active_bone: Option<String>,
    pub symmetry_x: bool,
    pub pose_mode: bool,
}
