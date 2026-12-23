use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoNodeItem {
    pub id: String,
    pub kind: String,
    pub position: [f32; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeoNodesState {
    pub nodes: Vec<GeoNodeItem>,
    pub selected_node: Option<String>,
    pub zoom: f32,
}

impl GeoNodesState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Geo Nodes"))
            .children(self.nodes.iter().map(|node| {
                let row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(node.kind.clone()))
                    .child(div().text_xs().child(node.id.clone()));
                if self.selected_node.as_deref() == Some(node.id.as_str()) {
                    row.font_semibold()
                } else {
                    row
                }
            }))
    }
}
