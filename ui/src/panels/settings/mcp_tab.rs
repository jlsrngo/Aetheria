use crate::panels::settings::McpServerEntry;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_mcp_tab(servers: &[McpServerEntry]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(servers.iter().map(|server| {
            let status = if server.enabled { "Enabled" } else { "Disabled" };
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .p_2()
                .child(div().text_sm().child(server.name.clone()))
                .child(div().text_xs().child(status))
        }))
}
