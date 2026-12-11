//! Deterministic Film Audio & Timing Tool (`film_audio`).
//!
//! Synthesizes per-scene voiceovers (`voicebox_engine.py`) and optional SFX cues (`sfx_engine.py`)
//! into `audio/<id>.wav` + `audio/<id>.words.json`, derives exact scene durations from final WAV
//! durations (`max(minScene, wavDuration + buffer)`), enforces zero audio-scene overlap/truncation,
//! and updates native `scene.json` metadata ready for `render_video` AAC muxing.

mod definition;
mod durations;
mod execute;
mod synth;
mod types;

#[cfg(test)]
mod tests;

pub use definition::film_audio_tool_definition;
pub use execute::execute_film_audio;
pub use synth::default_sfx_cues_for_scene;
pub use types::{
    SceneAudioEntry, SceneAudioManifest, DEFAULT_AUDIO_BUFFER_SEC, DEFAULT_DURATION_WARN_TOL_SEC,
    DEFAULT_MIN_SCENE_SEC,
};

#[cfg(test)]
pub(crate) use durations::{
    infer_default_lang, read_wav_duration_secs, resolve_target_film_dir,
    validate_scenes_audio_durations,
};
#[cfg(test)]
pub(crate) use synth::synthesize_scene_sfx;
