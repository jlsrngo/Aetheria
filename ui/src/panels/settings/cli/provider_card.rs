use super::types::CliProviderSpec;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_cli_provider_card(spec: &CliProviderSpec, connected: bool) -> impl IntoElement {
    let status = if connected { "Connected" } else { "Offline" };
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .p_2()
        .child(div().text_sm().child(spec.label.clone()))
        .child(div().text_xs().child(status))
}
