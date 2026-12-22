use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsTab {
    Providers,
    Account,
    CliConnections,
    Mcp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderEntry {
    pub id: String,
    pub label: String,
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsPanelState {
    pub active_tab: SettingsTab,
    pub providers: Vec<ProviderEntry>,
    pub selected_provider_id: Option<String>,
}

impl Default for SettingsPanelState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::Providers,
            providers: Vec::new(),
            selected_provider_id: None,
        }
    }
}
