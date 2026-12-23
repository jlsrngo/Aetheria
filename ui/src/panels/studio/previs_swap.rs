use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrevisSwapState {
    pub proxy_mode: bool,
    pub selected_asset_id: Option<String>,
}

impl Default for PrevisSwapState {
    fn default() -> Self {
        Self {
            proxy_mode: true,
            selected_asset_id: None,
        }
    }
}

impl PrevisSwapState {
    pub fn render_view(&self) -> impl IntoElement {
        let mode = if self.proxy_mode { "Proxy" } else { "Final" };
        let asset = self.selected_asset_id.as_deref().unwrap_or("None");
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child("Previs Swap"))
            .child(div().text_xs().child(format!("Mode: {mode}")))
            .child(div().text_xs().child(format!("Selected: {asset}")))
    }
}
