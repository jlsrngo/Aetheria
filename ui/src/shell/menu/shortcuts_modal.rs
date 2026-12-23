use super::shortcuts::ShortcutEntry;
use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_shortcuts_modal(entries: &[ShortcutEntry]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .child(div().text_sm().font_semibold().child("Keyboard Shortcuts"))
        .children(entries.iter().map(|s| {
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_xs()
                .child(s.label.clone())
                .child(s.keys.clone())
        }))
}
