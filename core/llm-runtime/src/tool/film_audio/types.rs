//! Scene-audio manifest types, serde defaults, and buffer constants.
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn default_manifest_schema_version() -> u32 {
    2
}

fn default_manifest_title() -> String {
    "Motion Film".to_string()
}

fn default_manifest_width() -> u32 {
    1080
}

fn default_manifest_height() -> u32 {
    1920
}

fn default_manifest_fps() -> u32 {
    30
}

fn default_manifest_background() -> String {
    "#0f1115".to_string()
}

fn default_scene_accent() -> String {
    "#f59e0b".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneAudioManifest {
    #[serde(default = "default_manifest_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_manifest_title")]
    pub title: String,
    #[serde(default = "default_manifest_width")]
    pub width: u32,
    #[serde(default = "default_manifest_height")]
    pub height: u32,
    #[serde(default = "default_manifest_fps")]
    pub fps: u32,
    #[serde(default = "default_manifest_background")]
    pub background: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_mix: Option<Value>,
    #[serde(default)]
    pub scenes: Vec<SceneAudioEntry>,
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneAudioEntry {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub start: f64,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bgm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sfx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(default = "default_scene_accent")]
    pub accent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_from_prev: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_bridge: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_track: Option<Value>,
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, Value>,
}

impl SceneAudioManifest {
    pub(crate) fn strip_legacy_html_fields(&mut self) {
        self.extra.remove("manageIndexHtml");
        self.extra.remove("stageMode");
        self.extra.remove("useThree");
        for sc in &mut self.scenes {
            sc.extra.remove("script");
        }
    }
}

pub const DEFAULT_AUDIO_BUFFER_SEC: f64 = 0.6;
pub const DEFAULT_MIN_SCENE_SEC: f64 = 0.0;
pub const DEFAULT_DURATION_WARN_TOL_SEC: f64 = 2.0;
