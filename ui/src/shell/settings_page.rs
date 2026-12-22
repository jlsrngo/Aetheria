use crate::panels::settings::SettingsPanel;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub struct SettingsPage {
    pub panel: SettingsPanel,
}

impl SettingsPage {
    pub fn new() -> Self {
        Self {
            panel: SettingsPanel::new(),
        }
    }
}

impl Default for SettingsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_3()
            .child(div().text_base().font_semibold().child("Settings Page"))
    }
}
