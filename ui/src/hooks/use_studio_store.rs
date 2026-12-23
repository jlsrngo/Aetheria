use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioStoreState {
    pub active_project_id: Option<String>,
    pub active_scene_id: Option<String>,
    pub dirty: bool,
}
