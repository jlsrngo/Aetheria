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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderDraft {
    pub label: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountSettings {
    pub display_name: String,
    pub email: String,
    pub workspace_dir: String,
    pub signed_in: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliConnectionEntry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsPanelState {
    pub active_tab: SettingsTab,
    pub providers: Vec<ProviderEntry>,
    pub selected_provider_id: Option<String>,
    pub draft: ProviderDraft,
    pub show_provider_form: bool,
    pub account: AccountSettings,
    pub cli_connections: Vec<CliConnectionEntry>,
    pub mcp_servers: Vec<McpServerEntry>,
    pub status_message: Option<String>,
}

impl Default for SettingsPanelState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::Providers,
            providers: Vec::new(),
            selected_provider_id: None,
            draft: ProviderDraft::default(),
            show_provider_form: false,
            account: AccountSettings::default(),
            cli_connections: Vec::new(),
            mcp_servers: Vec::new(),
            status_message: None,
        }
    }
}
