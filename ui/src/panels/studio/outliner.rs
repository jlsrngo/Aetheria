use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlinerNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub children: Vec<OutlinerNode>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutlinerState {
    pub nodes: Vec<OutlinerNode>,
    pub selected_id: Option<String>,
    pub filter: String,
}

impl OutlinerState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Outliner"))
            .children(self.nodes.iter().map(|node| {
                let row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(node.name.clone()))
                    .child(div().text_xs().child(node.kind.clone()));
                if self.selected_id.as_deref() == Some(node.id.as_str()) {
                    row.font_semibold()
                } else {
                    row
                }
            }))
    }
}
