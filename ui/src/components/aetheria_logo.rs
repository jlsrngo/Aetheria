use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_aetheria_logo(size_label: &str) -> impl IntoElement {
    div()
        .text_sm()
        .font_semibold()
        .child(format!("Aetheria {size_label}"))
}
