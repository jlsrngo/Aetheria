use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnifiedSceneClientState {
    pub connected: bool,
    pub active_scene_id: Option<String>,
    pub revision: u64,
}
