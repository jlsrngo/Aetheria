use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptPanelState {
    pub active_path: Option<String>,
    pub source: String,
    pub dirty: bool,
}
