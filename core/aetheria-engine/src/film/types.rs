//! Shared 2D / HTML5 Film & Video Render Pipeline Models (`crate::film::types`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn default_fps() -> u32 {
    30
}
pub fn default_width() -> u32 {
    1080
}
pub fn default_height() -> u32 {
    1920
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CompositionPreset {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub ratio: String,
    pub duration: f64,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    pub props: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RenderJob {
    pub render_id: String,
    pub composition_id: String,
    pub status: String, // "pending" | "rendering" | "done" | "error"
    pub percent: u32,
    pub rendered_frames: u32,
    pub total_frames: u32,
    pub output_path: Option<String>,
    pub error: Option<String>,
    pub created_at: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePropsPayload {
    pub composition_id: String,
    pub props: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMediaPayload {
    pub composition_id: Option<String>,
    pub input_props: Option<Value>,
    pub props: Option<Value>,
    pub output_name: Option<String>,
    pub ratio: Option<String>,
    pub codec: Option<String>,
    pub in_frame: Option<u32>,
    pub out_frame: Option<u32>,
    pub render_mode: Option<String>,
    pub shot_id: Option<String>,
    pub scene_id: Option<String>,
}

#[derive(Deserialize)]
pub struct ProgressQuery {
    #[serde(rename = "renderId")]
    pub render_id: Option<String>,
}
