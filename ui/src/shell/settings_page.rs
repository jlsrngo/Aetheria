use crate::components::panel_header;
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::settings::SettingsPanel;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Window, div,
};
use std::sync::Arc;

pub struct SettingsPage {
    pub panel: Entity<SettingsPanel>,
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_engine(Arc::new(EngineStub::new()), window, cx)
    }

    pub fn with_engine(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            panel: cx.new(move |cx| SettingsPanel::with_inputs(engine.clone(), window, cx)),
        }
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .bg(theme.background)
            .child(panel_header(
                "Aetheria Settings",
                Some("Workspace & Engine Configuration".to_string()),
                vec![],
                cx,
            ))
            .child(div().flex_1().min_h_0().child(self.panel.clone()))
    }
}
