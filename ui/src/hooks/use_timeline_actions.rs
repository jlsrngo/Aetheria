#[derive(Debug, Clone, Default)]
pub struct TimelineActionsState {
    pub selected_clip_id: Option<String>,
    pub clipboard_clip_id: Option<String>,
}
