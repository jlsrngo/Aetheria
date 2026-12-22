use crate::shell::{AppShell, TopMenuKind};
use crate::ui_state::UiState;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Window,
    div, px,
};

pub struct WorkstationShell {
    pub ui: UiState,
    pub shell: AppShell,
}

impl WorkstationShell {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            ui: UiState::default(),
            shell: AppShell::default(),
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
                                .p_3()
                                .child("Explorer"),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .p_4()
                            .child("Viewport"),
                    )
                    .when(self.shell.layout.right_open, |el| {
                        el.child(
                            div()
                                .w(px(self.shell.layout.right_width_px))
                                .flex_shrink_0()
                                .p_3()
                                .child("Chat"),
                        )
                    }),
            )
    }
}
