use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TexturePaintState {
    pub brush_size: f32,
    pub opacity: f32,
    pub color: [f32; 4],
}

impl Default for TexturePaintState {
    fn default() -> Self {
        Self {
            brush_size: 16.0,
            opacity: 1.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

impl TexturePaintState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child("Texture Paint"))
            .child(div().text_xs().child(format!("Brush Size: {:.1}", self.brush_size)))
            .child(div().text_xs().child(format!("Opacity: {:.0}%", self.opacity * 100.0)))
    }
}
