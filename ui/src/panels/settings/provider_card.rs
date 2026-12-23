use crate::panels::settings::ProviderEntry;
use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_provider_card(entry: &ProviderEntry, selected: bool) -> impl IntoElement {
    let status = if entry.enabled { "Enabled" } else { "Disabled" };
    let card = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .p_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().child(entry.label.clone()))
                .child(div().text_xs().child(entry.base_url.clone())),
        )
        .child(div().text_xs().child(status));
    if selected { card.font_semibold() } else { card }
}
