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
