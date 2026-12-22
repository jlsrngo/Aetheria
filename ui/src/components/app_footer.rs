use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_app_footer(status: &str, version: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .py_1()
        .text_xs()
        .child(status.to_string())
        .child(version.to_string())
}
