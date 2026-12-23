use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HairSculptState {
    pub brush_radius: f32,
    pub strength: f32,
    pub active_tool: String,
}

impl Default for HairSculptState {
    fn default() -> Self {
        Self {
            brush_radius: 0.25,
            strength: 0.5,
            active_tool: "comb".to_string(),
        }
    }
}

impl HairSculptState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child("Hair Sculpt"))
            .child(div().text_xs().child(format!("Tool: {}", self.active_tool)))
            .child(div().text_xs().child(format!("Radius: {:.2}", self.brush_radius)))
            .child(div().text_xs().child(format!("Strength: {:.2}", self.strength)))
    }
}
