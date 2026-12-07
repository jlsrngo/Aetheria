use std::collections::HashMap;
use std::path::Path;

use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::film_project::schema::{
    AudioArrangementSchema, AudioTrackKind, FilmTimelineSchema, LoadedFilmBundle,
    TimelineTransition, TimelineVideoClip,
};
use super::film_project::{load_or_bridge_legacy_film, save_film_bundle};
use super::motion::resolve_active_dir_from_request;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmTimelineCheckpoint {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub timeline: FilmTimelineSchema,
    pub audio: AudioArrangementSchema,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmTimelineWarning {
    pub code: String,
    pub clip_id: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct FilmTimelineHistory {
    past: Vec<(FilmTimelineSchema, AudioArrangementSchema)>,
    future: Vec<(FilmTimelineSchema, AudioArrangementSchema)>,
    pub checkpoints: Vec<FilmTimelineCheckpoint>,
    max_depth: usize,
}

impl Default for FilmTimelineHistory {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
            checkpoints: Vec::new(),
            max_depth: 50,
        }
    }
}

impl FilmTimelineHistory {
    pub fn push_undo_state(
        &mut self,
        timeline: &FilmTimelineSchema,
        audio: &AudioArrangementSchema,
    ) {
        if self.past.len() >= self.max_depth {
            self.past.remove(0);
        }
        self.past.push((timeline.clone(), audio.clone()));
        self.future.clear();
    }

    pub fn undo(&mut self, bundle: &mut LoadedFilmBundle) -> bool {
        if let Some((prev_tl, prev_au)) = self.past.pop() {
            self.future
                .push((bundle.timeline.clone(), bundle.audio.clone()));
            bundle.timeline = prev_tl;
            bundle.audio = prev_au;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self, bundle: &mut LoadedFilmBundle) -> bool {
        if let Some((next_tl, next_au)) = self.future.pop() {
            if self.past.len() >= self.max_depth {
                self.past.remove(0);
            }
            self.past
                .push((bundle.timeline.clone(), bundle.audio.clone()));
            bundle.timeline = next_tl;
            bundle.audio = next_au;
            true
        } else {
            false
        }
    }

    pub fn save_checkpoint(&mut self, id: &str, label: &str, bundle: &LoadedFilmBundle) {
        self.checkpoints.retain(|cp| cp.id != id);
        self.checkpoints.push(FilmTimelineCheckpoint {
            id: id.to_string(),
            label: label.to_string(),
            created_at: crate::paths::now_iso(),
            timeline: bundle.timeline.clone(),
            audio: bundle.audio.clone(),
        });
    }

    pub fn rollback_checkpoint(
        &mut self,
        checkpoint_id: &str,
        bundle: &mut LoadedFilmBundle,
    ) -> Result<(), String> {
        let Some(cp) = self
            .checkpoints
            .iter()
            .find(|c| c.id == checkpoint_id)
            .cloned()
        else {
            return Err(format!(
                "[PERIKSA] Checkpoint '{}' tidak ditemukan",
                checkpoint_id
            ));
        };
        self.push_undo_state(&bundle.timeline, &bundle.audio);
        bundle.timeline = cp.timeline;
        bundle.audio = cp.audio;
        Ok(())
    }
}

fn reflow_video_clips(clips: &mut [TimelineVideoClip]) {
    let mut cursor = 0u32;
    for clip in clips.iter_mut() {
        let span = clip.out_frame.saturating_sub(clip.in_frame).max(1);
        clip.start_frame = cursor;
        clip.out_frame = clip.in_frame + span;
        cursor += span;
    }
}

pub fn reorder_shot(
    bundle: &mut LoadedFilmBundle,
    history: &mut FilmTimelineHistory,
    clip_id: &str,
    target_index: usize,
) -> Result<(), String> {
    let from = bundle
        .timeline
        .video_clips
        .iter()
        .position(|c| c.id == clip_id)
        .ok_or_else(|| format!("[PERIKSA] Video clip '{}' tidak ditemukan", clip_id))?;
    let clamped = target_index.min(bundle.timeline.video_clips.len().saturating_sub(1));
    history.push_undo_state(&bundle.timeline, &bundle.audio);
    let moved = bundle.timeline.video_clips.remove(from);
    bundle.timeline.video_clips.insert(clamped, moved);
    reflow_video_clips(&mut bundle.timeline.video_clips);
    bundle.timeline.revision += 1;
    bundle.timeline.updated_at = crate::paths::now_iso();
    Ok(())
}

pub fn trim_shot(
    bundle: &mut LoadedFilmBundle,
    history: &mut FilmTimelineHistory,
    clip_id: &str,
    next_in_frame: u32,
    next_out_frame: u32,
) -> Result<Vec<FilmTimelineWarning>, String> {
    if next_out_frame <= next_in_frame {
        return Err(format!(
            "[PERIKSA] outFrame ({next_out_frame}) harus > inFrame ({next_in_frame})"
        ));
    }
    let shot_id = bundle
        .timeline
        .video_clips
        .iter()
        .find(|c| c.id == clip_id)
        .map(|c| c.shot_id.clone())
        .ok_or_else(|| format!("[PERIKSA] Video clip '{}' tidak ditemukan", clip_id))?;

    let new_dur_sec =
        f64::from(next_out_frame - next_in_frame) / f64::from(bundle.timeline.fps.max(1));
    let mut warnings = Vec::new();
    for ac in &bundle.audio.clips {
        if ac.track == AudioTrackKind::Dialogue && ac.shot_id.as_deref() == Some(&shot_id) {
            let ac_dur = ac.end_sec - ac.start_sec;
            if ac_dur > new_dur_sec + 1e-4 {
                warnings.push(FilmTimelineWarning {
                    code: "DIALOGUE_OVERRUN".into(),
                    clip_id: ac.id.clone(),
                    message: format!(
                        "Dialog '{}' ({:.2}s) lebih panjang dari hasil trim shot '{}' ({:.2}s)",
                        ac.id, ac_dur, shot_id, new_dur_sec
                    ),
                });
            }
        }
    }

    history.push_undo_state(&bundle.timeline, &bundle.audio);
    if let Some(clip) = bundle
        .timeline
        .video_clips
        .iter_mut()
        .find(|c| c.id == clip_id)
    {
        clip.in_frame = next_in_frame;
        clip.out_frame = next_out_frame;
    }
    reflow_video_clips(&mut bundle.timeline.video_clips);
    bundle.timeline.revision += 1;
    bundle.timeline.updated_at = crate::paths::now_iso();
    Ok(warnings)
}

pub fn split_shot(
    bundle: &mut LoadedFilmBundle,
    history: &mut FilmTimelineHistory,
    clip_id: &str,
    offset_frame_in_clip: u32,
) -> Result<(), String> {
    let idx = bundle
        .timeline
        .video_clips
        .iter()
        .position(|c| c.id == clip_id)
        .ok_or_else(|| format!("[PERIKSA] Video clip '{}' tidak ditemukan", clip_id))?;
    let target = bundle.timeline.video_clips[idx].clone();
    let span = target.out_frame.saturating_sub(target.in_frame);
    if offset_frame_in_clip == 0 || offset_frame_in_clip >= span {
        return Err(format!(
            "[PERIKSA] Split offset {} harus berada di antara 1..{}",
            offset_frame_in_clip,
            span.saturating_sub(1)
        ));
    }
    let split_abs = target.in_frame + offset_frame_in_clip;
    let first = TimelineVideoClip {
        id: format!("{}_a", target.id),
        out_frame: split_abs,
        ..target.clone()
    };
    let second = TimelineVideoClip {
        id: format!("{}_b", target.id),
        in_frame: split_abs,
        transition_in: None,
        ..target
    };
    history.push_undo_state(&bundle.timeline, &bundle.audio);
    bundle
        .timeline
        .video_clips
        .splice(idx..=idx, [first, second]);
    reflow_video_clips(&mut bundle.timeline.video_clips);
    bundle.timeline.revision += 1;
    bundle.timeline.updated_at = crate::paths::now_iso();
    Ok(())
}

pub fn set_transition(
    bundle: &mut LoadedFilmBundle,
    history: &mut FilmTimelineHistory,
    clip_id: &str,
    transition: Option<TimelineTransition>,
) -> Result<(), String> {
    if !bundle.timeline.video_clips.iter().any(|c| c.id == clip_id) {
        return Err(format!(
            "[PERIKSA] Video clip '{}' tidak ditemukan",
            clip_id
        ));
    }
    history.push_undo_state(&bundle.timeline, &bundle.audio);
    if let Some(clip) = bundle
        .timeline
        .video_clips
        .iter_mut()
        .find(|c| c.id == clip_id)
    {
        clip.transition_in = transition;
    }
    bundle.timeline.revision += 1;
    bundle.timeline.updated_at = crate::paths::now_iso();
    Ok(())
}

pub fn move_or_trim_audio_clip(
    bundle: &mut LoadedFilmBundle,
    history: &mut FilmTimelineHistory,
    clip_id: &str,
    next_start_sec: f64,
    next_end_sec: f64,
) -> Result<(), String> {
    if !next_start_sec.is_finite()
        || !next_end_sec.is_finite()
        || next_start_sec < 0.0
        || next_end_sec <= next_start_sec
    {
        return Err(format!(
            "[PERIKSA] Rentang klip audio tidak valid: {}..{}",
            next_start_sec, next_end_sec
        ));
    }
    let target = bundle
        .audio
        .clips
        .iter()
        .find(|c| c.id == clip_id)
        .cloned()
        .ok_or_else(|| format!("[PERIKSA] Audio clip '{}' tidak ditemukan", clip_id))?;

    if target.track == AudioTrackKind::Dialogue && !target.allow_dialogue_overlap {
        for other in &bundle.audio.clips {
            if other.id != clip_id
                && other.track == AudioTrackKind::Dialogue
                && !other.allow_dialogue_overlap
                && next_start_sec < other.end_sec - 1e-4
                && next_end_sec > other.start_sec + 1e-4
            {
                return Err(format!(
                    "[PERIKSA] Overlap dialog dengan '{}' ({:.2}s..{:.2}s)",
                    other.id, other.start_sec, other.end_sec
                ));
            }
        }
    }

    history.push_undo_state(&bundle.timeline, &bundle.audio);
    if let Some(c) = bundle.audio.clips.iter_mut().find(|c| c.id == clip_id) {
        c.start_sec = next_start_sec;
        c.end_sec = next_end_sec;
    }
    bundle.audio.revision += 1;
    bundle.audio.updated_at = crate::paths::now_iso();
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineOpPayload {
    pub op: String,
    pub clip_id: Option<String>,
    pub target_index: Option<usize>,
    pub in_frame: Option<u32>,
    pub out_frame: Option<u32>,
    pub split_offset: Option<u32>,
    pub transition: Option<TimelineTransition>,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
}

fn resolve_isolated_film_dir(
    q: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Result<std::path::PathBuf, (StatusCode, String)> {
    let dir = resolve_active_dir_from_request(q, headers).ok_or((
        StatusCode::BAD_REQUEST,
        "No active isolated film workspace directory provided".to_string(),
    ))?;
    if !dir.is_dir() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("Film directory not found: {}", dir.display()),
        ));
    }
    Ok(dir)
}

pub async fn handle_get_film_project(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let dir = match resolve_isolated_film_dir(&q, &headers) {
        Ok(d) => d,
        Err((code, msg)) => {
            return (code, Json(json!({ "success": false, "error": msg }))).into_response()
        }
    };
    match load_or_bridge_legacy_film(&dir) {
        Ok(bundle) => Json(json!({ "success": true, "bundle": bundle })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response(),
    }
}

pub async fn handle_timeline_op(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(payload): Json<TimelineOpPayload>,
) -> impl IntoResponse {
    let dir = match resolve_isolated_film_dir(&q, &headers) {
        Ok(d) => d,
        Err((code, msg)) => {
            return (code, Json(json!({ "success": false, "error": msg }))).into_response()
        }
    };
    apply_http_timeline_op(&dir, &payload)
}

fn apply_http_timeline_op(dir: &Path, payload: &TimelineOpPayload) -> axum::response::Response {
    let mut bundle = match load_or_bridge_legacy_film(dir) {
        Ok(b) => b,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "success": false, "error": err })),
            )
                .into_response()
        }
    };
    if bundle.bridged_from_legacy {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "success": false, "error": "Legacy film.json projects must be scaffolded before mutating structured timeline.json" })),
        )
            .into_response();
    }
    let mut history = FilmTimelineHistory::default();
    let mut warnings = Vec::new();

    let res = match payload.op.as_str() {
        "reorder_shot" => reorder_shot(
            &mut bundle,
            &mut history,
            payload.clip_id.as_deref().unwrap_or(""),
            payload.target_index.unwrap_or(0),
        ),
        "trim_shot" => match trim_shot(
            &mut bundle,
            &mut history,
            payload.clip_id.as_deref().unwrap_or(""),
            payload.in_frame.unwrap_or(0),
            payload.out_frame.unwrap_or(0),
        ) {
            Ok(w) => {
                warnings = w;
                Ok(())
            }
            Err(e) => Err(e),
        },
        "split_shot" => split_shot(
            &mut bundle,
            &mut history,
            payload.clip_id.as_deref().unwrap_or(""),
            payload.split_offset.unwrap_or(0),
        ),
        "set_transition" => set_transition(
            &mut bundle,
            &mut history,
            payload.clip_id.as_deref().unwrap_or(""),
            payload.transition.clone(),
        ),
        "move_audio" => move_or_trim_audio_clip(
            &mut bundle,
            &mut history,
            payload.clip_id.as_deref().unwrap_or(""),
            payload.start_sec.unwrap_or(0.0),
            payload.end_sec.unwrap_or(0.0),
        ),
        other => Err(format!(
            "[PERIKSA] Operasi timeline tidak dikenal: '{other}'"
        )),
    };

    if let Err(err) = res {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response();
    }
    if let Err(err) = save_film_bundle(dir, &bundle) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response();
    }
    Json(json!({
        "success": true,
        "warnings": warnings,
        "timeline": bundle.timeline,
        "audio": bundle.audio
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::film_project::tests::sample_two_scene_four_shot_bundle;

    #[test]
    fn timeline_ops_undo_redo_and_checkpoint_rollback_work() {
        let mut bundle = sample_two_scene_four_shot_bundle();
        let mut hist = FilmTimelineHistory::default();
        hist.save_checkpoint("cp0", "Before edits", &bundle);

        reorder_shot(&mut bundle, &mut hist, "vc_02", 0).unwrap();
        assert_eq!(bundle.timeline.video_clips[0].id, "vc_02");
        assert_eq!(bundle.timeline.video_clips[0].start_frame, 0);
        assert_eq!(bundle.timeline.video_clips[1].start_frame, 48);

        let w = trim_shot(&mut bundle, &mut hist, "vc_01", 0, 12).unwrap();
        assert!(w.iter().any(|x| x.code == "DIALOGUE_OVERRUN"));

        assert!(hist.undo(&mut bundle));
        assert_eq!(bundle.timeline.video_clips[1].out_frame, 48);
        assert!(hist.redo(&mut bundle));
        assert_eq!(bundle.timeline.video_clips[1].out_frame, 12);

        split_shot(&mut bundle, &mut hist, "vc_02", 24).unwrap();
        assert_eq!(bundle.timeline.video_clips.len(), 5);

        hist.rollback_checkpoint("cp0", &mut bundle).unwrap();
        assert_eq!(bundle.timeline.video_clips.len(), 4);
        assert_eq!(bundle.timeline.video_clips[0].id, "vc_01");
    }
}
