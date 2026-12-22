use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::settings::{SettingsPanelState, SettingsTab};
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

    pub fn refresh_providers(&mut self) -> Result<(), String> {
        let _ = self.engine.list_providers()?;
        Ok(())
    }

    fn tab_label(tab: SettingsTab) -> &'static str {
        match tab {
            SettingsTab::Providers => "Providers",
            SettingsTab::Account => "Account",
            SettingsTab::CliConnections => "CLI Connections",
            SettingsTab::Mcp => "MCP",
        }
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .children(self.state.providers.iter().map(|p| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .p_2()
                            .child(div().text_sm().child(p.label.clone()))
                            .child(div().text_xs().child(p.model.clone()))
                    })),
            )
    }
}
