use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderNodeItem {
    pub id: String,
    pub op: String,
    pub position: [f32; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShaderEditorState {
    pub nodes: Vec<ShaderNodeItem>,
    pub selected_node: Option<String>,
    pub zoom: f32,
}

impl ShaderEditorState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Shader Editor"))
            .children(self.nodes.iter().map(|node| {
                let row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(node.op.clone()))
                    .child(div().text_xs().child(node.id.clone()));
                if self.selected_node.as_deref() == Some(node.id.as_str()) {
                    row.font_semibold()
                } else {
                    row
                }
            }))
    }
}
