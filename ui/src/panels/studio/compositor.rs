use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompositorNodeItem {
    pub id: String,
    pub kind: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompositorState {
    pub nodes: Vec<CompositorNodeItem>,
    pub selected_node: Option<String>,
}

impl CompositorState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Compositor"))
            .children(self.nodes.iter().map(|node| {
                let status = if node.enabled { "On" } else { "Off" };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(node.kind.clone()))
                    .child(div().text_xs().child(status))
            }))
    }
}
