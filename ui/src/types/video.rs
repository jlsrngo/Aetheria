use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoLayerKind {
    Background,
    Pattern,
    Icon,
    Text,
    Badge,
    Media,
    Audio,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoLayerSpec {
    pub id: String,
    pub track_code: String,
    pub label: String,
    pub kind: VideoLayerKind,
    pub content: Option<String>,
    pub color: Option<String>,
    pub from: u32,
    pub duration_in_frames: u32,
    pub visible: bool,
    pub is_custom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomVideoLayerInput {
    pub id: String,
    pub label: String,
    pub kind: Option<VideoLayerKind>,
    pub content: Option<String>,
    pub color: Option<String>,
    pub from: Option<u32>,
    pub duration_in_frames: Option<u32>,
    pub visible: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LayerOffset {
    pub x: f32,
    pub y: f32,
}
