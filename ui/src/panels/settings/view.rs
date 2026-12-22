use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::settings::{ProviderDraft, ProviderEntry, SettingsPanelState, SettingsTab};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use std::sync::Arc;

pub struct SettingsPanel {
    pub state: SettingsPanelState,
    pub engine: Arc<dyn EngineClient>,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: SettingsPanelState::default(),
            engine,
        }
    }

    pub fn set_tab(&mut self, tab: SettingsTab) {
        self.state.active_tab = tab;
    }

    pub fn refresh_providers(&mut self) -> Result<(), String> {
        let _ = self.engine.list_providers()?;
        self.state.status_message = Some("Providers refreshed".to_string());
        Ok(())
    }

    pub fn open_new_provider_form(&mut self) {
        self.state.selected_provider_id = None;
        self.state.draft = ProviderDraft::default();
        self.state.show_provider_form = true;
    }

    pub fn save_provider_draft(&mut self) {
        let label = self.state.draft.label.trim().to_string();
        if label.is_empty() {
            self.state.status_message = Some("Provider label is required".to_string());
            return;
        }
        let id = self
            .state
            .selected_provider_id
            .clone()
            .unwrap_or_else(|| format!("provider-{}", self.state.providers.len() + 1));
        let entry = ProviderEntry {
            id: id.clone(),
            label,
            base_url: self.state.draft.base_url.trim().to_string(),
            model: self.state.draft.model.trim().to_string(),
            enabled: true,
        };
        if let Some(existing) = self.state.providers.iter_mut().find(|p| p.id == id) {
            *existing = entry;
        } else {
            self.state.providers.push(entry);
        }
        self.state.show_provider_form = false;
        self.state.selected_provider_id = None;
        self.state.draft = ProviderDraft::default();
        self.state.status_message = Some("Provider saved".to_string());
    }

    pub fn delete_provider(&mut self, id: &str) {
        self.state.providers.retain(|p| p.id != id);
        if self.state.selected_provider_id.as_deref() == Some(id) {
            self.state.selected_provider_id = None;
        }
    }

    pub fn toggle_provider(&mut self, id: &str) {
        if let Some(entry) = self.state.providers.iter_mut().find(|p| p.id == id) {
            entry.enabled = !entry.enabled;
        }
    }

    pub fn toggle_mcp_server(&mut self, id: &str) {
        if let Some(entry) = self.state.mcp_servers.iter_mut().find(|s| s.id == id) {
            entry.enabled = !entry.enabled;
        }
    }

    fn tab_label(tab: SettingsTab) -> &'static str {
        match tab {
            SettingsTab::Providers => "Providers",
            SettingsTab::Account => "Account",
            SettingsTab::CliConnections => "CLI Connections",
            SettingsTab::Mcp => "MCP",
        }
    }

    fn render_providers_tab(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .children(self.state.providers.iter().map(|p| {
                let status = if p.enabled { "Enabled" } else { "Disabled" };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().font_semibold().child(p.label.clone()))
                            .child(div().text_xs().child(p.base_url.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(div().text_xs().child(p.model.clone()))
                            .child(div().text_xs().child(status)),
                    )
            }))
    }

    fn render_account_tab(&self) -> impl IntoElement {
        let state_label = if self.state.account.signed_in {
            "Signed in"
        } else {
            "Signed out"
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child(state_label))
            .child(div().text_xs().child(self.state.account.display_name.clone()))
            .child(div().text_xs().child(self.state.account.email.clone()))
            .child(div().text_xs().child(self.state.account.workspace_dir.clone()))
    }

    fn render_cli_tab(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.state.cli_connections.iter().map(|c| {
                let status = if c.connected { "Connected" } else { "Disconnected" };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().child(c.name.clone()))
                            .child(div().text_xs().child(c.command.clone())),
                    )
                    .child(div().text_xs().child(status))
            }))
    }

    fn render_mcp_tab(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.state.mcp_servers.iter().map(|s| {
                let status = if s.enabled { "Enabled" } else { "Disabled" };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().child(s.name.clone()))
                            .child(div().text_xs().child(s.transport.clone())),
                    )
                    .child(div().text_xs().child(status))
            }))
    }
}

impl Default for SettingsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            SettingsTab::Providers,
            SettingsTab::Account,
            SettingsTab::CliConnections,
            SettingsTab::Mcp,
        ];

        let body = match self.state.active_tab {
            SettingsTab::Providers => self.render_providers_tab().into_any_element(),
            SettingsTab::Account => self.render_account_tab().into_any_element(),
            SettingsTab::CliConnections => self.render_cli_tab().into_any_element(),
            SettingsTab::Mcp => self.render_mcp_tab().into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .p_3()
            .gap_3()
            .child(div().text_base().font_semibold().child("Settings"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .children(tabs.into_iter().map(|tab| {
                        let label = Self::tab_label(tab);
                        let el = div().px_2().py_1().text_sm().child(label);
                        if self.state.active_tab == tab {
                            el.font_semibold()
                        } else {
                            el
                        }
                    })),
            )
            .child(body)
    }
}
