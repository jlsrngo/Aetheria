use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpLayerSummary {
    pub id: String,
    pub name: String,
    pub opacity: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GreasePencilState {
    pub layers: Vec<GpLayerSummary>,
    pub active_layer_id: Option<String>,
}

impl GreasePencilState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Grease Pencil"))
            .children(self.layers.iter().map(|layer| {
                let status = if layer.visible { "Visible" } else { "Hidden" };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(layer.name.clone()))
                    .child(div().text_xs().child(format!("{status} ({:.0}%)", layer.opacity * 100.0)))
            }))
    }
}
