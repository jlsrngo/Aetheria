use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCardState {
    pub tool_name: String,
    pub status: String,
    pub summary: String,
}

pub fn render_tool_card(state: &ToolCardState) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_xs()
                .child(state.tool_name.clone())
                .child(state.status.clone()),
        )
        .child(div().text_xs().child(state.summary.clone()))
}
