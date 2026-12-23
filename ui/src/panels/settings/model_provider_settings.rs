use crate::panels::settings::{ProviderDraft, ProviderEntry};
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_model_provider_settings(
    providers: &[ProviderEntry],
    selected_id: Option<&str>,
    show_form: bool,
    draft: &ProviderDraft,
) -> impl IntoElement {
    let mut root = div().flex().flex_col().gap_2();
    for p in providers {
        let is_selected = selected_id == Some(p.id.as_str());
        root = root.child(super::provider_card::render_provider_card(p, is_selected));
    }
    if show_form {
        root = root.child(super::provider_form::render_provider_form(draft));
    }
    root
}
