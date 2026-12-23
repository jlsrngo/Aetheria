use super::types::MenuActionItem;
use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_menu_group(title: &str, items: &[MenuActionItem]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_1()
        .child(div().text_xs().font_semibold().child(title.to_string()))
        .children(items.iter().map(|item| {
            let shortcut = item.shortcut.clone().unwrap_or_default();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_2()
                .py_1()
                .text_xs()
                .child(item.label.clone())
                .child(shortcut)
        }))
}
