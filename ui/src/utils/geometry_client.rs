use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeometryClientState {
    pub ready: bool,
    pub pending_jobs: usize,
}
