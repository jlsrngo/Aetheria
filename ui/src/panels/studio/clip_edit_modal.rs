use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipEditModalState {
    pub open: bool,
    pub clip_id: Option<String>,
    pub start_frame: u32,
    pub end_frame: u32,
}
