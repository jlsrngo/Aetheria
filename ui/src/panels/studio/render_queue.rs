use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderJobStatus {
    Queued,
    Rendering,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderJob {
    pub id: String,
    pub label: String,
    pub status: RenderJobStatus,
    pub progress: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RenderQueueState {
    pub jobs: Vec<RenderJob>,
}

impl RenderQueueState {
    pub fn render_view(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_1()
            .p_2()
            .child(div().text_sm().font_semibold().child("Render Queue"))
            .children(self.jobs.iter().map(|job| {
                let status = match job.status {
                    RenderJobStatus::Queued => "Queued",
                    RenderJobStatus::Rendering => "Rendering",
                    RenderJobStatus::Done => "Done",
                    RenderJobStatus::Failed => "Failed",
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .child(div().text_sm().child(job.label.clone()))
                    .child(div().text_xs().child(format!("{status} ({:.0}%)", job.progress * 100.0)))
            }))
    }
}
