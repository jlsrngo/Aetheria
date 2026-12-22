#[derive(Debug, Clone, Default)]
pub struct TimelineInteractionsState {
    pub dragging: bool,
    pub scrubbing: bool,
    pub zoom: f32,
}
