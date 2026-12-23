use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsPanelState {
    pub running: bool,
    pub frame: u32,
    pub substeps: u32,
    pub gravity_y: f32,
}

impl Default for PhysicsPanelState {
    fn default() -> Self {
        Self {
            running: false,
            frame: 0,
            substeps: 10,
            gravity_y: -9.81,
        }
    }
}

impl PhysicsPanelState {
    pub fn render_view(&self) -> impl IntoElement {
        let state = if self.running { "Running" } else { "Paused" };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child("Physics"))
            .child(div().text_xs().child(format!("Status: {state}")))
            .child(div().text_xs().child(format!("Frame: {}", self.frame)))
            .child(div().text_xs().child(format!("Substeps: {}", self.substeps)))
            .child(div().text_xs().child(format!("Gravity Y: {:.2}", self.gravity_y)))
    }
}
