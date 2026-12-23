use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentPickerState {
    pub available: Vec<String>,
    pub selected: Option<String>,
}
