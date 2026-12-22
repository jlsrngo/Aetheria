use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::chat::ChatPanel;
use crate::panels::settings::SettingsPanel;
use crate::panels::studio::StudioPanel;
use crate::panels::workspace::WorkspaceExplorerPanel;
use crate::shell::{AppShell, TopMenuKind};
use crate::ui_state::UiState;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    div, px,
};
use std::sync::Arc;

pub struct WorkstationShell {
    pub ui: UiState,
    pub shell: AppShell,
    pub engine: Arc<dyn EngineClient>,
    pub explorer: Entity<WorkspaceExplorerPanel>,
    pub studio: Entity<StudioPanel>,
    pub chat: Entity<ChatPanel>,
    pub settings: Entity<SettingsPanel>,
    pub settings_open: bool,
}

impl WorkstationShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_engine(Arc::new(EngineStub::new()), window, cx)
    }

    pub fn with_engine(
        engine: Arc<dyn EngineClient>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let exp_engine = engine.clone();
        let chat_engine = engine.clone();
        let set_engine = engine.clone();
        Self {
            ui: UiState::default(),
            shell: AppShell::default(),
            engine,
            explorer: cx.new(move |_| WorkspaceExplorerPanel::with_engine(exp_engine.clone())),
            studio: cx.new(|_| StudioPanel::new()),
            chat: cx.new(move |_| ChatPanel::with_engine(chat_engine.clone())),
            settings: cx.new(move |_| SettingsPanel::with_engine(set_engine.clone())),
            settings_open: false,
        }
    }

    fn render_menu_label(&self, kind: TopMenuKind) -> &'static str {
        match kind {
            TopMenuKind::File => "File",
            TopMenuKind::Edit => "Edit",
            TopMenuKind::View => "View",
            TopMenuKind::Composition => "Composition",
            TopMenuKind::Help => "Help",
        }
    }
}

impl Render for WorkstationShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let menus = [
            TopMenuKind::File,
            TopMenuKind::Edit,
            TopMenuKind::View,
            TopMenuKind::Composition,
            TopMenuKind::Help,
        ];
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                TitleBar::new().child(
                    div().flex().flex_row().gap_2().children(
                        menus
                            .into_iter()
                            .map(|m| div().px_2().py_1().child(self.render_menu_label(m))),
                    ),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when(self.shell.layout.left_open, |el| {
                        el.child(
                            div()
                                .w(px(self.shell.layout.left_width_px))
                                .flex_shrink_0()
                                .child(self.explorer.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(if self.settings_open {
                                self.settings.clone().into_any_element()
                            } else {
                                self.studio.clone().into_any_element()
                            }),
                    )
                    .when(self.shell.layout.right_open, |el| {
                        el.child(
                            div()
                                .w(px(self.shell.layout.right_width_px))
                                .flex_shrink_0()
                                .child(self.chat.clone()),
                        )
                    }),
            )
    }
}
