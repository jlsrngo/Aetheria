use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioPreviewState {
    pub resolution: [u32; 2],
    pub playing: bool,
    pub muted: bool,
}
