use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_app_header(title: &str, subtitle: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .py_2()
        .child(div().text_sm().font_semibold().child(title.to_string()))
        .child(div().text_xs().child(subtitle.to_string()))
}
