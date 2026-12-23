use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_multi_provider_auth_modal(provider_name: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .child(div().text_sm().font_semibold().child(format!("Authenticate {provider_name}")))
        .child(div().text_xs().child("Complete sign-in in your terminal."))
}
