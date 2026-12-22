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
