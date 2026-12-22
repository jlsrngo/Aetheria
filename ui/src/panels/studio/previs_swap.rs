use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrevisSwapState {
    pub proxy_mode: bool,
    pub selected_asset_id: Option<String>,
}

impl Default for PrevisSwapState {
    fn default() -> Self {
        Self {
            proxy_mode: true,
            selected_asset_id: None,
        }
    }
}
