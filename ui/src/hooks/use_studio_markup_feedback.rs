use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioMarkupFeedbackState {
    pub annotations: Vec<String>,
    pub active_tool: Option<String>,
}
