use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioTrackKind {
    Dialogue,
    Music,
    Ambient,
    Sfx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    Cut,
    Crossfade,
    DipToBlack,
    Wipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilmRenderMode {
    Preview,
    Shot,
    Scene,
    FullFilm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilmProjectSchema {
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    pub slug: String,
    pub aspect_ratio: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub active_screenplay: String,
    pub active_bible: String,
    pub active_timeline: String,
    pub active_audio: String,
    pub active_render_config: String,
    pub scene_ids: Vec<String>,
    pub revision: u32,
    pub updated_at: String,
    pub source_revision: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenplayCharacterSummary {
    pub id: String,
    pub name: String,
    pub role: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneOutline {
    pub scene_id: String,
    pub title: String,
    pub location_id: String,
    pub summary: String,
    pub target_duration_sec: f32,
}
