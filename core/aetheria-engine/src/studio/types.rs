//! Studio HTTP/IPC models, workspace file payloads, and GPU telemetry types.
//!
//! Film composition/render types live in [`crate::film::types`] and are re-exported here
//! for Studio bridge ergonomics so `film` never depends on `studio::types`.

use serde::{Deserialize, Serialize};

pub use crate::film::types::{
    default_fps, default_height, default_width, CompositionPreset, ProgressQuery, RenderJob,
    RenderMediaPayload, UpdatePropsPayload,
};

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{} B", bytes)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NexusStaticFile {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub file_type: String, // "video" | "audio" | "image" | "data"
    pub size: String,
    pub bytes: u64,
    pub path: String,
    pub relative_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteFilePayload {
    pub path: Option<String>,
    pub file_path: Option<String>,
    pub data: Option<String>,
    pub contents: Option<String>,
    pub base64_data: Option<String>,
    pub source_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFilePayload {
    pub path: Option<String>,
    pub file_path: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    pub success: bool,
    pub encoder: String,
    pub gpu_vendor: String,
    pub gpu_name: String,
    pub hardware_accelerated: bool,
    pub supported_codecs: Vec<String>,
    pub memory_mb: u64,
}
