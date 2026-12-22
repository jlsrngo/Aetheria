use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatusStripState {
    pub connected: bool,
    pub active_task: Option<String>,
}
