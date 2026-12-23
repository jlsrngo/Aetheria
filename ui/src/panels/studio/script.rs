use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptPanelState {
    pub active_path: Option<String>,
    pub source: String,
    pub dirty: bool,
}

impl ScriptPanelState {
    pub fn render_view(&self) -> impl IntoElement {
        let title = self.active_path.as_deref().unwrap_or("Untitled");
        let dirty = if self.dirty { " *" } else { "" };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child(format!("Script: {title}{dirty}")))
            .child(div().text_xs().child(self.source.clone()))
    }
}
