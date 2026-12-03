use aetheria_motion::UniversalMotionDoc;
use serde::{Deserialize, Serialize};

pub const FILM_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilmProjectSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    pub slug: String,
    #[serde(default = "default_aspect_ratio")]
    pub aspect_ratio: String,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_screenplay_path")]
    pub active_screenplay: String,
    #[serde(default = "default_bible_path")]
    pub active_bible: String,
    #[serde(default = "default_timeline_path")]
    pub active_timeline: String,
    #[serde(default = "default_audio_path")]
    pub active_audio: String,
    #[serde(default = "default_render_path")]
    pub active_render_config: String,
    #[serde(default)]
    pub scene_ids: Vec<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenplayCharacterSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneOutline {
    pub scene_id: String,
    pub title: String,
    #[serde(default)]
    pub location_id: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub target_duration_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DialogueLine {
    pub id: String,
    pub scene_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
    pub character_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emotion_tag: Option<String>,
    #[serde(default)]
    pub estimated_duration_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoryScreenplaySchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub project_id: String,
    #[serde(default)]
    pub logline: String,
    #[serde(default)]
    pub premise: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub visual_style: String,
    #[serde(default)]
    pub palette_hex: Vec<String>,
    #[serde(default)]
    pub characters: Vec<ScreenplayCharacterSummary>,
    #[serde(default)]
    pub locations: Vec<String>,
    #[serde(default)]
    pub scene_outlines: Vec<SceneOutline>,
    #[serde(default)]
    pub dialogue_lines: Vec<DialogueLine>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CharacterBibleEntry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_ref: Option<String>,
    #[serde(default)]
    pub skin_preset: String,
    #[serde(default)]
    pub expressions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_style: Option<String>,
    #[serde(default)]
    pub reference_images: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentBibleEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lighting_mood: String,
    #[serde(default)]
    pub time_of_day: String,
    #[serde(default)]
    pub reference_images: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PropBibleEntry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_ref: Option<String>,
    #[serde(default)]
    pub reference_images: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaAssetBibleEntry {
    pub id: String,
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AudioMotifEntry {
    pub id: String,
    pub kind: AudioTrackKind,
    pub asset_path: String,
    #[serde(default)]
    pub mood: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetBibleSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub project_id: String,
    #[serde(default)]
    pub characters: Vec<CharacterBibleEntry>,
    #[serde(default)]
    pub environments: Vec<EnvironmentBibleEntry>,
    #[serde(default)]
    pub props: Vec<PropBibleEntry>,
    #[serde(default)]
    pub media_assets: Vec<MediaAssetBibleEntry>,
    #[serde(default)]
    pub audio_motifs: Vec<AudioMotifEntry>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub project_id: String,
    pub order: u32,
    pub title: String,
    #[serde(default)]
    pub location_id: String,
    #[serde(default)]
    pub lighting_mood: String,
    #[serde(default)]
    pub time_of_day: String,
    #[serde(default)]
    pub ambient_preset: String,
    #[serde(default)]
    pub camera_180_axis_deg: f32,
    #[serde(default)]
    pub shot_ids: Vec<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CameraDirectionSchema {
    #[serde(default = "default_framing")]
    pub framing: String,
    #[serde(default = "default_movement")]
    pub movement: String,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub look_at: [f32; 3],
    #[serde(default = "default_fov")]
    pub fov_deg: f32,
    #[serde(default)]
    pub axis_deg: f32,
}

impl Default for CameraDirectionSchema {
    fn default() -> Self {
        Self {
            framing: default_framing(),
            movement: default_movement(),
            position: [0.0, 1.5, 4.0],
            look_at: [0.0, 1.0, 0.0],
            fov_deg: default_fov(),
            axis_deg: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShotCharacterState {
    pub character_id: String,
    #[serde(default)]
    pub skin_preset: String,
    #[serde(default)]
    pub expression: String,
    #[serde(default)]
    pub costume_change_explicit: bool,
    #[serde(default)]
    pub carried_prop_ids: Vec<String>,
    #[serde(default)]
    pub facing_deg: f32,
    #[serde(default)]
    pub world_pos: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub scene_id: String,
    pub title: String,
    pub duration_sec: f64,
    #[serde(default)]
    pub silence_allowed: bool,
    #[serde(default)]
    pub camera: CameraDirectionSchema,
    #[serde(default)]
    pub character_ids: Vec<String>,
    #[serde(default)]
    pub prop_ids: Vec<String>,
    #[serde(default)]
    pub character_states: Vec<ShotCharacterState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub universal_motion: Option<UniversalMotionDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_engines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_scene_script: Option<String>,
    #[serde(default)]
    pub dialogue_cues: Vec<String>,
    #[serde(default)]
    pub sfx_cues: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_cache_hash: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum AudioTrackKind {
    Dialogue,
    Music,
    Ambient,
    Sfx,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioVolumeKeyframe {
    pub time_sec: f64,
    pub gain_db: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioDuckingRule {
    pub trigger_track: AudioTrackKind,
    pub target_track: AudioTrackKind,
    #[serde(default = "default_duck_db")]
    pub duck_db: f32,
    #[serde(default = "default_attack_sec")]
    pub attack_sec: f32,
    #[serde(default = "default_release_sec")]
    pub release_sec: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioClipSpec {
    pub id: String,
    pub track: AudioTrackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_id: Option<String>,
    pub asset_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels_path: Option<String>,
    pub start_sec: f64,
    pub end_sec: f64,
    #[serde(default)]
    pub in_offset_sec: f64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub fade_in_sec: f32,
    #[serde(default)]
    pub fade_out_sec: f32,
    #[serde(default)]
    pub allow_dialogue_overlap: bool,
    #[serde(default)]
    pub volume_keyframes: Vec<AudioVolumeKeyframe>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioArrangementSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub project_id: String,
    #[serde(default)]
    pub clips: Vec<AudioClipSpec>,
    #[serde(default)]
    pub ducking_rules: Vec<AudioDuckingRule>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TransitionKind {
    Cut,
    Crossfade,
    DipToBlack,
    Wipe,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineTransition {
    pub kind: TransitionKind,
    pub duration_frames: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineVideoClip {
    pub id: String,
    pub scene_id: String,
    pub shot_id: String,
    pub start_frame: u32,
    pub in_frame: u32,
    pub out_frame: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<TimelineTransition>,
    #[serde(default)]
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineAudioTrackState {
    pub track: AudioTrackKind,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilmTimelineSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub project_id: String,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default)]
    pub video_clips: Vec<TimelineVideoClip>,
    #[serde(default)]
    pub audio_tracks: Vec<TimelineAudioTrackState>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FilmRenderMode {
    Preview,
    Shot,
    Scene,
    FullFilm,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RenderConfigSchema {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub project_id: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_codec")]
    pub codec: String,
    #[serde(default = "default_quality")]
    pub quality_preset: String,
    #[serde(default = "default_true")]
    pub partial_render_enabled: bool,
    #[serde(default = "default_lufs")]
    pub loudnorm_lufs: f32,
    #[serde(default = "default_peak_dbtp")]
    pub peak_ceiling_dbtp: f32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedFilmBundle {
    pub project: FilmProjectSchema,
    pub screenplay: StoryScreenplaySchema,
    pub bible: AssetBibleSchema,
    pub scenes: Vec<SceneSchema>,
    pub shots: Vec<ShotSchema>,
    pub audio: AudioArrangementSchema,
    pub timeline: FilmTimelineSchema,
    pub render_config: RenderConfigSchema,
    #[serde(default)]
    pub bridged_from_legacy: bool,
}

fn default_schema_version() -> u32 {
    FILM_SCHEMA_VERSION
}
fn default_aspect_ratio() -> String {
    "16:9".to_string()
}
fn default_fps() -> u32 {
    30
}
fn default_width() -> u32 {
    1920
}
fn default_height() -> u32 {
    1080
}
fn default_screenplay_path() -> String {
    "story/screenplay.json".to_string()
}
fn default_bible_path() -> String {
    "assets/bible.json".to_string()
}
fn default_timeline_path() -> String {
    "timeline.json".to_string()
}
fn default_audio_path() -> String {
    "audio/arrangement.json".to_string()
}
fn default_render_path() -> String {
    "render.json".to_string()
}
fn default_framing() -> String {
    "MS".to_string()
}
fn default_movement() -> String {
    "static".to_string()
}
fn default_fov() -> f32 {
    35.0
}
fn default_duck_db() -> f32 {
    -9.0
}
fn default_attack_sec() -> f32 {
    0.08
}
fn default_release_sec() -> f32 {
    0.35
}
fn default_codec() -> String {
    "h264".to_string()
}
fn default_quality() -> String {
    "standard".to_string()
}
fn default_true() -> bool {
    true
}
fn default_lufs() -> f32 {
    -14.0
}
fn default_peak_dbtp() -> f32 {
    -1.0
}
