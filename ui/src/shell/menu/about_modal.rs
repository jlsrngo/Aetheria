use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_about_modal(version: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .child(div().text_sm().font_semibold().child("About Aetheria"))
        .child(div().text_xs().child(format!("Version {version}")))
}
