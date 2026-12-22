use crate::panels::settings::CliConnectionEntry;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_cli_connections_tab(entries: &[CliConnectionEntry]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(entries.iter().map(|entry| {
            let status = if entry.connected {
                "Connected"
            } else {
                "Disconnected"
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .p_2()
                .child(div().text_sm().child(entry.name.clone()))
                .child(div().text_xs().child(status))
        }))
}
