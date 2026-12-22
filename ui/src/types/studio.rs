use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioThemeColor {
    Orange,
    Indigo,
    Violet,
    Rose,
    Amber,
    Cyan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioComposition {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub ratio: String,
    pub duration: f32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioStaticAsset {
    pub id: String,
    pub name: String,
    pub asset_type: String,
    pub size: String,
    pub bytes: u64,
    pub path: String,
    pub relative_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioRenderJob {
    pub render_id: String,
    pub composition_id: String,
    pub status: String,
    pub percent: f32,
    pub rendered_frames: u32,
    pub total_frames: u32,
    pub output_path: Option<String>,
    pub error: Option<String>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioSubtitleCue {
    pub id: String,
    pub start_sec: f32,
    pub end_sec: f32,
    pub text: String,
}
