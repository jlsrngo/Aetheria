//! Clean-room `AnimationState` Multi-Track Playback Runtime (`animation_state.rs`).
//!
//! Adopts Spine Runtimes' conceptual `AnimationState` semantics (track stack, crossfade mix,
//! clip queue, additive layer deltas, hold-last, and deterministic event firing without
//! double-emission or backward-scrub emission) directly over Aetheria's existing
//! `MotionClipDef` and `SkeletonPose`. Contains zero third-party Spine code or formats.

use crate::fcurve::eval_fcurve_ease;
use crate::motion_clip_def::MotionClipDef;
use crate::skeleton::{RigProportions, SkeletonPose};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EvaluatedClipExtras {
    pub slot_attachments: HashMap<String, Option<String>>,
    pub slot_z_deltas: HashMap<String, i32>,
    pub slot_deforms: HashMap<String, Vec<[f32; 2]>>,
}

pub const MAX_ANIMATION_TRACKS: usize = 32;
pub const MAX_QUEUE_PER_TRACK: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimationEvent {
    pub track: usize,
    pub clip_id: String,
    pub time: f32,
    pub name: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Debug, Clone)]
pub struct TrackPlayOptions {
    pub looped: bool,
    pub mix_duration: f32,
    pub alpha: f32,
    pub time_scale: f32,
    pub additive: bool,
    pub hold_last: bool,
}

impl Default for TrackPlayOptions {
    fn default() -> Self {
        Self {
            looped: false,
            mix_duration: 0.25,
            alpha: 1.0,
            time_scale: 1.0,
            additive: false,
            hold_last: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackMixFrom {
    pub clip: MotionClipDef,
    pub time: f32,
    pub looped: bool,
    pub mix_elapsed: f32,
    pub mix_duration: f32,
}

#[derive(Debug, Clone)]
pub struct TrackEntry {
    pub clip: MotionClipDef,
    pub time: f32,
    pub prev_time: f32,
    pub alpha: f32,
    pub time_scale: f32,
    pub mix_duration: f32,
    pub looped: bool,
    pub additive: bool,
    pub hold_last: bool,
    pub started: bool,
    pub completed_loops: u32,
    pub mix_from: Option<Box<TrackMixFrom>>,
}

#[derive(Debug, Clone)]
pub struct QueuedClip {
    pub clip: MotionClipDef,
    pub delay: f32,
    pub opts: TrackPlayOptions,
}

#[derive(Debug, Clone, Default)]
pub struct AnimationState {
    pub tracks: Vec<Option<TrackEntry>>,
    pub queues: Vec<VecDeque<QueuedClip>>,
    pub events: Vec<AnimationEvent>,
}

fn validate_track_index(track: usize) -> Result<(), String> {
    if track >= MAX_ANIMATION_TRACKS {
        return Err(format!(
            "[PERIKSA] Track index {track} melebihi batas {MAX_ANIMATION_TRACKS}"
        ));
    }
    Ok(())
}

fn validate_opts(opts: &TrackPlayOptions) -> Result<(), String> {
    if !opts.mix_duration.is_finite() || opts.mix_duration < 0.0 {
        return Err(format!(
            "[PERIKSA] mixDuration={} tidak valid (harus >= 0.0)",
            opts.mix_duration
        ));
    }
    if !opts.alpha.is_finite() || opts.alpha < 0.0 || opts.alpha > 1.0 {
        return Err(format!(
            "[PERIKSA] track alpha={} harus berada dalam 0.0..=1.0",
            opts.alpha
        ));
    }
    if !opts.time_scale.is_finite() || opts.time_scale < 0.0 {
        return Err(format!(
            "[PERIKSA] timeScale={} harus finite >= 0.0",
            opts.time_scale
        ));
    }
    Ok(())
}

fn collect_crossed_events(
    track: usize,
    clip: &MotionClipDef,
    prev_t: f32,
    cur_t: f32,
    include_start: bool,
    wrapped: bool,
    out: &mut Vec<AnimationEvent>,
) {
    if wrapped {
        for ev in &clip.events {
            if (ev.t > prev_t || (include_start && ev.t == prev_t))
                && ev.t <= clip.duration_sec + 1e-5
            {
                out.push(AnimationEvent {
                    track,
                    clip_id: clip.id.clone(),
                    time: ev.t,
                    name: ev.name.clone(),
                    payload: ev.payload.clone(),
                });
            }
        }
        for ev in &clip.events {
            if ev.t <= cur_t + 1e-5 {
                out.push(AnimationEvent {
                    track,
                    clip_id: clip.id.clone(),
                    time: ev.t,
                    name: ev.name.clone(),
                    payload: ev.payload.clone(),
                });
            }
        }
    } else if cur_t > prev_t || include_start {
        for ev in &clip.events {
            let after_prev = if include_start {
                ev.t >= prev_t - 1e-5
            } else {
                ev.t > prev_t + 1e-5
            };
            if after_prev && ev.t <= cur_t + 1e-5 {
                out.push(AnimationEvent {
                    track,
                    clip_id: clip.id.clone(),
                    time: ev.t,
                    name: ev.name.clone(),
                    payload: ev.payload.clone(),
                });
            }
        }
    }
}

impl AnimationState {
    pub fn new() -> Self {
        Self::default()
    }

    fn ensure_track_slot(&mut self, track: usize) {
        if self.tracks.len() <= track {
            self.tracks.resize_with(track + 1, || None);
        }
        if self.queues.len() <= track {
            self.queues.resize_with(track + 1, VecDeque::new);
        }
    }

    pub fn set_animation(
        &mut self,
        track: usize,
        clip: MotionClipDef,
        opts: TrackPlayOptions,
    ) -> Result<&mut TrackEntry, String> {
        validate_track_index(track)?;
        clip.validate()?;
        validate_opts(&opts)?;
        self.ensure_track_slot(track);
        self.queues[track].clear();

        let mix_from = if opts.mix_duration > 1e-5 {
            self.tracks[track].take().map(|prev| {
                Box::new(TrackMixFrom {
                    clip: prev.clip,
                    time: prev.time,
                    looped: prev.looped,
                    mix_elapsed: 0.0,
                    mix_duration: opts.mix_duration,
                })
            })
        } else {
            None
        };

        self.tracks[track] = Some(TrackEntry {
            clip,
            time: 0.0,
            prev_time: 0.0,
            alpha: opts.alpha,
            time_scale: opts.time_scale,
            mix_duration: opts.mix_duration,
            looped: opts.looped,
            additive: opts.additive,
            hold_last: opts.hold_last,
            started: false,
            completed_loops: 0,
            mix_from,
        });
        Ok(self.tracks[track].as_mut().expect("track inserted"))
    }

    pub fn add_animation(
        &mut self,
        track: usize,
        clip: MotionClipDef,
        opts: TrackPlayOptions,
        delay: f32,
    ) -> Result<(), String> {
        validate_track_index(track)?;
        clip.validate()?;
        validate_opts(&opts)?;
        if !delay.is_finite() {
            return Err("[PERIKSA] queue delay harus angka finite".into());
        }
        self.ensure_track_slot(track);
        if self.queues[track].len() >= MAX_QUEUE_PER_TRACK {
            return Err(format!(
                "[PERIKSA] Antrean klip track {track} melebihi batas {MAX_QUEUE_PER_TRACK}"
            ));
        }
        if self.tracks[track].is_none() && self.queues[track].is_empty() && delay <= 0.0 {
            self.set_animation(track, clip, opts)?;
            return Ok(());
        }
        self.queues[track].push_back(QueuedClip { clip, delay, opts });
        Ok(())
    }

    pub fn clear_track(&mut self, track: usize) -> Result<(), String> {
        validate_track_index(track)?;
        if track < self.tracks.len() {
            self.tracks[track] = None;
        }
        if track < self.queues.len() {
            self.queues[track].clear();
        }
        Ok(())
    }

    /// Advances playback deterministically by `dt` seconds.
    /// Forward `dt > 0` emits crossed events cleanly once; `dt <= 0` scrubs backward silently.
    pub fn update(&mut self, dt: f32) -> Result<&[AnimationEvent], String> {
        if !dt.is_finite() {
            return Err("[PERIKSA] AnimationState.update(dt) tidak menerima NaN/Inf".into());
        }
        self.events.clear();
        let n = self.tracks.len();

        for ti in 0..n {
            let mut clear_now = false;
            let mut promote_next: Option<(QueuedClip, f32)> = None;

            if let Some(ref mut entry) = self.tracks[ti] {
                let dur = entry.clip.duration_sec.max(1e-4);
                let step = dt * entry.time_scale;
                let include_start = !entry.started && step >= 0.0;
                entry.prev_time = entry.time;

                if let Some(ref mut mf) = entry.mix_from {
                    let mf_dur = mf.clip.duration_sec.max(1e-4);
                    mf.mix_elapsed = (mf.mix_elapsed + dt).max(0.0);
                    let raw_mf = mf.time + dt * entry.time_scale;
                    mf.time = if mf.looped {
                        raw_mf.rem_euclid(mf_dur)
                    } else {
                        raw_mf.clamp(0.0, mf_dur)
                    };
                }
                if entry
                    .mix_from
                    .as_ref()
                    .is_some_and(|mf| mf.mix_elapsed >= mf.mix_duration)
                {
                    entry.mix_from = None;
                }

                if step >= 0.0 {
                    let raw_next = entry.time + step;
                    if entry.looped {
                        let wrapped = raw_next >= dur;
                        if wrapped {
                            let wraps = (raw_next / dur).floor() as u32;
                            entry.completed_loops = entry.completed_loops.saturating_add(wraps);
                        }
                        entry.time = raw_next.rem_euclid(dur);
                        if step > 0.0 || include_start {
                            collect_crossed_events(
                                ti,
                                &entry.clip,
                                entry.prev_time,
                                entry.time,
                                include_start,
                                wrapped,
                                &mut self.events,
                            );
                        }
                    } else {
                        entry.time = raw_next.min(dur);
                        if step > 0.0 || include_start {
                            collect_crossed_events(
                                ti,
                                &entry.clip,
                                entry.prev_time,
                                entry.time,
                                include_start,
                                false,
                                &mut self.events,
                            );
                        }
                        if raw_next >= dur {
                            if let Some(front) = self.queues[ti].front() {
                                let wait_end = dur + front.delay.max(0.0);
                                if raw_next >= wait_end {
                                    let q = self.queues[ti].pop_front().expect("front");
                                    promote_next = Some((q, (raw_next - wait_end).max(0.0)));
                                }
                            } else if !entry.hold_last && entry.mix_from.is_none() {
                                clear_now = true;
                            }
                        }
                    }
                    entry.started = true;
                } else {
                    // Backward scrub: update time cleanly with ZERO false/duplicate event firing.
                    let raw_next = entry.time + step;
                    entry.time = if entry.looped {
                        raw_next.rem_euclid(dur)
                    } else {
                        raw_next.clamp(0.0, dur)
                    };
                }
            } else if dt > 0.0 && ti < self.queues.len() {
                if let Some(front) = self.queues[ti].front_mut() {
                    front.delay -= dt;
                    if front.delay <= 0.0 {
                        let rem = (-front.delay).max(0.0);
                        let q = self.queues[ti].pop_front().expect("front");
                        promote_next = Some((q, rem));
                    }
                }
            }

            if clear_now {
                self.tracks[ti] = None;
            }
            if let Some((q, overshoot)) = promote_next {
                let mix_from = if q.opts.mix_duration > 1e-5 {
                    self.tracks[ti].take().map(|prev| {
                        Box::new(TrackMixFrom {
                            clip: prev.clip,
                            time: prev.time,
                            looped: prev.looped,
                            mix_elapsed: overshoot.min(q.opts.mix_duration),
                            mix_duration: q.opts.mix_duration,
                        })
                    })
                } else {
                    None
                };
                let q_dur = q.clip.duration_sec.max(1e-4);
                let init_t = if q.opts.looped {
                    overshoot.rem_euclid(q_dur)
                } else {
                    overshoot.clamp(0.0, q_dur)
                };
                collect_crossed_events(ti, &q.clip, 0.0, init_t, true, false, &mut self.events);
                self.tracks[ti] = Some(TrackEntry {
                    clip: q.clip,
                    time: init_t,
                    prev_time: 0.0,
                    alpha: q.opts.alpha,
                    time_scale: q.opts.time_scale,
                    mix_duration: q.opts.mix_duration,
                    looped: q.opts.looped,
                    additive: q.opts.additive,
                    hold_last: q.opts.hold_last,
                    started: true,
                    completed_loops: 0,
                    mix_from: mix_from.filter(|mf| mf.mix_elapsed < mf.mix_duration),
                });
            }
        }

        Ok(&self.events)
    }

    /// Deterministically scrubs every active track to absolute local time `t_sec >= 0.0`
    /// without firing events (scrub to the same `t_sec` always reproduces identical pose).
    pub fn scrub(&mut self, t_sec: f32) -> Result<(), String> {
        if !t_sec.is_finite() || t_sec < 0.0 {
            return Err(format!("[PERIKSA] scrub(t={t_sec}) harus >= 0.0"));
        }
        self.events.clear();
        for slot in &mut self.tracks {
            if let Some(entry) = slot {
                let dur = entry.clip.duration_sec.max(1e-4);
                let scaled = t_sec * entry.time_scale;
                entry.time = if entry.looped {
                    scaled.rem_euclid(dur)
                } else {
                    scaled.clamp(0.0, dur)
                };
                entry.prev_time = entry.time;
                if let Some(ref mut mf) = entry.mix_from {
                    mf.mix_elapsed = scaled.min(mf.mix_duration);
                    if mf.mix_elapsed >= mf.mix_duration {
                        entry.mix_from = None;
                    }
                }
            }
        }
        Ok(())
    }

    /// Evaluates active tracks bottom-to-top onto `setup_pose`, producing one `SkeletonPose`.
    pub fn apply_pose(
        &self,
        setup_pose: &SkeletonPose,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        props: RigProportions,
        scale: f32,
    ) -> SkeletonPose {
        let mut pose = setup_pose.clone();
        for entry in self.tracks.iter().flatten() {
            let cur = entry
                .clip
                .sample_pose(entry.time, anchor_pos, base_yaw_rad, props, scale);
            let track_pose = if let Some(ref mf) = entry.mix_from {
                let mix_u = if mf.mix_duration > 1e-5 {
                    (mf.mix_elapsed / mf.mix_duration).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let prev = mf
                    .clip
                    .sample_pose(mf.time, anchor_pos, base_yaw_rad, props, scale);
                prev.blend_full(&cur, mix_u)
            } else {
                cur
            };

            if entry.additive {
                let setup_clip_pose =
                    entry
                        .clip
                        .sample_pose(0.0, anchor_pos, base_yaw_rad, props, scale);
                pose = pose.add_additive_delta(&setup_clip_pose, &track_pose, entry.alpha);
            } else {
                pose = pose.blend_full(&track_pose, entry.alpha);
            }
        }
        pose
    }

    /// Evaluates both `SkeletonPose` and slot/drawOrder/deform timelines across active tracks.
    pub fn apply_pose_and_slots(
        &self,
        setup_pose: &SkeletonPose,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        props: RigProportions,
        scale: f32,
    ) -> (SkeletonPose, EvaluatedClipExtras) {
        let pose = self.apply_pose(setup_pose, anchor_pos, base_yaw_rad, props, scale);
        let mut extras = EvaluatedClipExtras::default();
        for entry in self.tracks.iter().flatten() {
            if entry.alpha <= 1e-4 {
                continue;
            }
            let clip_t = if entry.looped && entry.clip.duration_sec > 1e-4 {
                entry.time.rem_euclid(entry.clip.duration_sec)
            } else {
                entry.time.clamp(0.0, entry.clip.duration_sec)
            };
            let mix_ready = entry
                .mix_from
                .as_ref()
                .map(|mf| {
                    if mf.mix_duration > 1e-5 {
                        (mf.mix_elapsed / mf.mix_duration).clamp(0.0, 1.0)
                    } else {
                        1.0
                    }
                })
                .unwrap_or(1.0);
            if mix_ready < 0.5 && entry.mix_from.is_some() {
                if let Some(ref mf) = entry.mix_from {
                    eval_single_clip_slots(
                        &mf.clip,
                        mf.time,
                        1.0 - mix_ready,
                        entry.additive,
                        &mut extras,
                    );
                }
            }
            if mix_ready >= 0.5 || entry.mix_from.is_none() {
                eval_single_clip_slots(
                    &entry.clip,
                    clip_t,
                    entry.alpha,
                    entry.additive,
                    &mut extras,
                );
            } else {
                // Blend deform deltas cleanly during transition too.
                eval_single_clip_deforms(
                    &entry.clip,
                    clip_t,
                    entry.alpha * mix_ready,
                    true,
                    &mut extras,
                );
            }
        }
        (pose, extras)
    }
}

fn eval_single_clip_slots(
    clip: &MotionClipDef,
    t: f32,
    weight: f32,
    additive: bool,
    out: &mut EvaluatedClipExtras,
) {
    for st in &clip.slot_timelines {
        if let Some(last) = st.keys.iter().rfind(|k| k.t <= t + 1e-5) {
            out.slot_attachments
                .insert(st.slot.clone(), last.attachment.clone());
        }
    }
    if let Some(dk) = clip.draw_order_keys.iter().rfind(|k| k.t <= t + 1e-5) {
        for off in &dk.offsets {
            if additive {
                *out.slot_z_deltas.entry(off.slot.clone()).or_insert(0) += off.delta_z;
            } else {
                out.slot_z_deltas.insert(off.slot.clone(), off.delta_z);
            }
        }
    }
    eval_single_clip_deforms(clip, t, weight, additive, out);
}

fn eval_single_clip_deforms(
    clip: &MotionClipDef,
    t: f32,
    weight: f32,
    additive: bool,
    out: &mut EvaluatedClipExtras,
) {
    for df in &clip.deform_timelines {
        if df.keys.is_empty() {
            continue;
        }
        let sampled = if t <= df.keys[0].t {
            df.keys[0].deltas.clone()
        } else if t >= df.keys[df.keys.len() - 1].t {
            df.keys[df.keys.len() - 1].deltas.clone()
        } else {
            let mut idx = 0usize;
            for i in 0..(df.keys.len() - 1) {
                if t >= df.keys[i].t && t <= df.keys[i + 1].t {
                    idx = i;
                    break;
                }
            }
            let k0 = &df.keys[idx];
            let k1 = &df.keys[idx + 1];
            let span = (k1.t - k0.t).max(1e-4);
            let u = ((t - k0.t) / span).clamp(0.0, 1.0);
            let w = eval_fcurve_ease(k1.ease.as_deref().or(k0.ease.as_deref()), None, u);
            let max_len = k0.deltas.len().max(k1.deltas.len());
            (0..max_len)
                .map(|i| {
                    let a = k0.deltas.get(i).copied().unwrap_or([0.0, 0.0]);
                    let b = k1.deltas.get(i).copied().unwrap_or([0.0, 0.0]);
                    [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
                })
                .collect()
        };

        if additive {
            let dst = out.slot_deforms.entry(df.slot.clone()).or_default();
            if dst.len() < sampled.len() {
                dst.resize(sampled.len(), [0.0, 0.0]);
            }
            for (i, d) in sampled.iter().enumerate() {
                dst[i][0] += d[0] * weight;
                dst[i][1] += d[1] * weight;
            }
        } else {
            let weighted: Vec<[f32; 2]> = sampled
                .into_iter()
                .map(|d| [d[0] * weight, d[1] * weight])
                .collect();
            out.slot_deforms.insert(df.slot.clone(), weighted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::BoneId;

    fn make_clip(
        id: &str,
        dur: f32,
        raise0: f32,
        raise1: f32,
        lean0: f32,
        lean1: f32,
        ev_t: Option<f32>,
    ) -> MotionClipDef {
        let events = match ev_t {
            Some(t) => {
                serde_json::json!([{ "t": t, "name": "step_hit", "payload": { "foot": "L" } }])
            }
            None => serde_json::json!([]),
        };
        MotionClipDef::from_json_str(
            &serde_json::json!({
                "version": 1,
                "id": id,
                "durationSec": dur,
                "looping": false,
                "keys": [
                    { "t": 0.0, "armR": { "raise": raise0 }, "leanForward": lean0 },
                    { "t": dur, "armR": { "raise": raise1 }, "leanForward": lean1 }
                ],
                "events": events
            })
            .to_string(),
        )
        .expect("valid test clip")
    }

    #[test]
    fn rejects_invalid_inputs_with_periksa() {
        let mut st = AnimationState::new();
        let clip = make_clip("a", 1.0, 0.0, 0.5, 0.0, 0.0, None);
        assert!(st
            .set_animation(
                MAX_ANIMATION_TRACKS,
                clip.clone(),
                TrackPlayOptions::default()
            )
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(st.update(f32::NAN).unwrap_err().contains("[PERIKSA]"));
        assert!(st.scrub(-0.1).unwrap_err().contains("[PERIKSA]"));
        let mut bad_opts = TrackPlayOptions::default();
        bad_opts.mix_duration = -0.2;
        assert!(st
            .set_animation(0, clip, bad_opts)
            .unwrap_err()
            .contains("[PERIKSA]"));

        // Backward event rejected cleanly
        let bad_ev = serde_json::json!({
            "version": 1, "id": "b", "durationSec": 1.0,
            "keys": [{ "t": 0.0, "pose": {} }, { "t": 1.0, "pose": {} }],
            "events": [{ "t": 0.6, "name": "a" }, { "t": 0.2, "name": "b" }]
        });
        assert!(MotionClipDef::from_json_str(&bad_ev.to_string())
            .unwrap_err()
            .contains("[PERIKSA]"));
    }

    #[test]
    fn crossfade_mix_queue_hold_additive_events_and_determinism_work() {
        let props = RigProportions::for_preset("aria", None);
        let setup = SkeletonPose::default();
        let clip_idle = make_clip("idle", 1.0, 0.0, 0.0, 0.0, 0.05, None);
        let clip_walk = make_clip("walk", 1.0, 0.0, 0.0, 0.80, 0.80, Some(0.5));
        let clip_wave = make_clip("wave", 0.8, 0.0, 0.90, 0.0, 0.0, None);

        // 1. Crossfade over 0.25s produces smooth monotone blend without snap
        let mut st = AnimationState::new();
        st.set_animation(
            0,
            clip_idle.clone(),
            TrackPlayOptions {
                looped: true,
                ..Default::default()
            },
        )
        .unwrap();
        st.update(0.2).unwrap();
        st.set_animation(
            0,
            clip_walk.clone(),
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.25,
                hold_last: true,
                ..Default::default()
            },
        )
        .unwrap();

        let p0 = st.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);
        st.update(0.125).unwrap();
        let p_mid = st.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);
        st.update(0.125).unwrap();
        let p_end = st.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);

        let angle_spine = |p: &SkeletonPose| {
            p.local_rot[BoneId::SpineLower.idx()]
                .to_euler(glam::EulerRot::YXZ)
                .1
        };
        assert!(angle_spine(&p_mid) > angle_spine(&p0));
        assert!(angle_spine(&p_end) >= angle_spine(&p_mid));

        // 2. Event fires ONCE during forward step through 0.5s, never double-fires on scrub backward
        let evs1 = st.update(0.30).unwrap().to_vec(); // advances 0.25 -> 0.55
        assert_eq!(evs1.len(), 1);
        assert_eq!(evs1[0].name, "step_hit");
        let evs_back = st.update(-0.20).unwrap(); // backward scrub -> 0 events!
        assert!(evs_back.is_empty());

        // 3. Hold last keeps final pose at end of non-looping clip
        st.update(1.2).unwrap();
        let p_hold = st.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);
        assert!(angle_spine(&p_hold) > 0.15);

        // 4. Queue promotes clip_wave after clip_walk finishes
        let mut qst = AnimationState::new();
        qst.set_animation(
            0,
            clip_walk.clone(),
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        qst.add_animation(
            0,
            clip_wave.clone(),
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.1,
                ..Default::default()
            },
            0.0,
        )
        .unwrap();
        qst.update(1.1).unwrap();
        assert_eq!(qst.tracks[0].as_ref().unwrap().clip.id, "wave");

        // 5. Additive track 1 adds arm raise while preserving track 0 lean
        let mut ast = AnimationState::new();
        ast.set_animation(
            0,
            clip_walk,
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        ast.set_animation(
            1,
            clip_wave,
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.0,
                alpha: 0.8,
                additive: true,
                ..Default::default()
            },
        )
        .unwrap();
        ast.scrub(0.6).unwrap();
        let p_add_a = ast.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);
        ast.scrub(0.2).unwrap();
        ast.scrub(0.6).unwrap();
        let p_add_b = ast.apply_pose(&setup, Vec3::ZERO, 0.0, props, 1.0);
        assert_eq!(
            p_add_a.local_rot[BoneId::SpineLower.idx()],
            p_add_b.local_rot[BoneId::SpineLower.idx()]
        );
        assert_ne!(
            p_add_a.local_rot[BoneId::UpperArmR.idx()],
            setup.local_rot[BoneId::UpperArmR.idx()]
        );
        assert!(
            angle_spine(&p_add_a) > 0.15,
            "base track lean preserved under additive layer"
        );
    }

    #[test]
    fn slot_attachment_draw_order_and_deform_timelines_evaluate_and_validate() {
        let props = RigProportions::for_preset("aria", None);
        let setup = SkeletonPose::default();
        let rich = MotionClipDef::from_json_str(
            &serde_json::json!({
                "version": 1,
                "id": "rich_25d",
                "durationSec": 1.0,
                "looping": false,
                "keys": [
                    { "t": 0.0, "crouch": 0.0 },
                    { "t": 1.0, "crouch": 0.2 }
                ],
                "slotTimelines": [
                    { "slot": "mouth", "keys": [
                        { "t": 0.0, "attachment": "parts/mouth_idle.png" },
                        { "t": 0.5, "attachment": "parts/mouth_smile.png" },
                        { "t": 0.9, "attachment": null }
                    ] }
                ],
                "drawOrderKeys": [
                    { "t": 0.0, "offsets": [{ "slot": "arm_r", "deltaZ": -4 }] },
                    { "t": 0.5, "offsets": [{ "slot": "arm_r", "deltaZ": 6 }] }
                ],
                "deformTimelines": [
                    { "slot": "cape", "keys": [
                        { "t": 0.0, "deltas": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]] },
                        { "t": 1.0, "deltas": [[0.10, 0.02], [0.20, 0.04], [0.0, 0.0], [0.0, 0.0]], "ease": "linear" }
                    ] }
                ]
            })
            .to_string(),
        )
        .expect("valid rich 2.5D clip");

        let mut st = AnimationState::new();
        st.set_animation(
            0,
            rich,
            TrackPlayOptions {
                looped: false,
                mix_duration: 0.0,
                ..Default::default()
            },
        )
        .unwrap();

        st.scrub(0.25).unwrap();
        let (_, ex0) = st.apply_pose_and_slots(&setup, Vec3::ZERO, 0.0, props, 1.0);
        assert_eq!(
            ex0.slot_attachments.get("mouth"),
            Some(&Some("parts/mouth_idle.png".to_string()))
        );
        assert_eq!(ex0.slot_z_deltas.get("arm_r"), Some(&-4));
        assert!(ex0.slot_deforms.get("cape").unwrap()[1][0] > 0.03);

        st.scrub(0.6).unwrap();
        let (_, ex1) = st.apply_pose_and_slots(&setup, Vec3::ZERO, 0.0, props, 1.0);
        assert_eq!(
            ex1.slot_attachments.get("mouth"),
            Some(&Some("parts/mouth_smile.png".to_string()))
        );
        assert_eq!(ex1.slot_z_deltas.get("arm_r"), Some(&6));
        assert!(ex1.slot_deforms.get("cape").unwrap()[1][0] > 0.10);

        st.scrub(0.95).unwrap();
        let (_, ex2) = st.apply_pose_and_slots(&setup, Vec3::ZERO, 0.0, props, 1.0);
        assert_eq!(ex2.slot_attachments.get("mouth"), Some(&None));

        // Rejects unsafe path in slotTimeline
        let bad_slot = serde_json::json!({
            "version": 1, "id": "bad_slot", "durationSec": 1.0,
            "keys": [{ "t": 0.0 }, { "t": 1.0 }],
            "slotTimelines": [{ "slot": "mouth", "keys": [{ "t": 0.1, "attachment": "../../secret.png" }] }]
        });
        assert!(MotionClipDef::from_json_str(&bad_slot.to_string())
            .unwrap_err()
            .contains("[PERIKSA]"));
    }
}
