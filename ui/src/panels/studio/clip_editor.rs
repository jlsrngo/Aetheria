use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipItem {
    pub id: String,
    pub name: String,
    pub start_frame: u32,
    pub end_frame: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipEditorState {
    pub clips: Vec<ClipItem>,
    pub active_clip_id: Option<String>,
    pub playhead_frame: u32,
}

impl ClipEditorState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Clip Editor"))
            .child(div().text_xs().child(format!("Playhead: {}", self.playhead_frame)))
            .children(self.clips.iter().map(|clip| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(clip.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .child(format!("{}-{}", clip.start_frame, clip.end_frame)),
                    )
            }))
    }
}
