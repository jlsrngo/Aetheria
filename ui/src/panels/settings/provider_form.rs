use crate::panels::settings::ProviderDraft;
use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_provider_form(draft: &ProviderDraft) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .child(div().text_sm().font_semibold().child("Provider Form"))
        .child(div().text_xs().child(format!("Label: {}", draft.label)))
        .child(div().text_xs().child(format!("URL: {}", draft.base_url)))
        .child(div().text_xs().child(format!("Model: {}", draft.model)))
}
