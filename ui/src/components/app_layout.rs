use gpui_kit::{AnyElement, IntoElement, ParentElement as _, Styled as _, div};

pub fn render_app_layout(
    header: AnyElement,
    body: AnyElement,
    footer: AnyElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .child(div().flex_1().min_h_0().child(body))
        .child(footer)
}
