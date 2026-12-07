//! Easing curves, CubicBezier solver, and multi-layer actor timeline evaluation.

use crate::fcurve::eval_fcurve_ease;
use crate::motion_path::{sample_arc_length_path, tangent_to_yaw_deg};
use crate::schema::{ActorSpec, PropSpec, TimelineBeat};
use glam::Vec3;
use std::collections::HashMap;
use std::f32::consts::PI;

/// Evaluates named easing curves across all 9 Penner families plus Blender/anime F-Curve presets
/// (`anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, `snappy_in_out`, `step`).
pub fn eval_ease(name: Option<&str>, x: f32) -> f32 {
    eval_fcurve_ease(name, None, x)
}

#[derive(Debug, Clone, Default)]
pub struct ActorTimelineState {
    pub pos: Vec3,
    pub yaw_deg: f32,
    pub turn_start_yaw_deg: f32,
    pub turn_delta_deg: f32,
    pub base_action: String,
    pub upper_action: Option<String>,
    pub upper_weight: f32,
    pub local_t: f32,
    pub beat_dur: f32,
    pub beat_progress: f32,
    pub move_speed: f32,
    pub seat_height: f32,
    pub expr: String,
    pub look_at: [f32; 2],
    pub bvh_path: Option<String>,
    pub motion_clip: Option<String>,
    pub beat_idx: Option<usize>,
    pub speaking: bool,
    pub hand_pose: Option<String>,
    pub hand_l_pose: Option<String>,
    pub hand_r_pose: Option<String>,
    pub focus_target: Option<String>,
    pub reach_prop: Option<String>,
    pub reach_hand: Option<String>,
}

/// Resolves continuous actor root position, yaw, active base/upper action, expression,
/// and target prop height at time `t` by walking the actor's ordered `TimelineBeat` list.
pub fn evaluate_actor_timeline(
    actor: &ActorSpec,
    timeline: &[TimelineBeat],
    props: &HashMap<String, &PropSpec>,
    t: f32,
) -> ActorTimelineState {
    let mut beats: Vec<(usize, &TimelineBeat)> = timeline
        .iter()
        .enumerate()
        .filter(|(_, b)| b.actor == actor.id)
        .collect();
    beats.sort_by(|a, b| a.1.t[0].total_cmp(&b.1.t[0]));

    let mut cur_pos = Vec3::from_array(actor.start_pos);
    let mut cur_yaw = actor.start_yaw;
    let mut cur_expr = "senang".to_string();
    let mut cur_look = [0.0f32, 0.0f32];
    let mut cur_seat = 0.28f32;
    let mut last_t1 = 0.0f32;

    for (orig_idx, beat) in &beats {
        let t0 = beat.t[0];
        let t1 = beat.t[1].max(t0 + 1e-4);
        let dur = t1 - t0;

        let start_pos = cur_pos;
        let end_pos = beat
            .move_to
            .map(Vec3::from_array)
            .or_else(|| {
                beat.path_points
                    .as_ref()
                    .and_then(|wps| wps.last().copied().map(Vec3::from_array))
            })
            .unwrap_or(start_pos);
        let start_yaw = beat.yaw.unwrap_or(cur_yaw);
        let end_yaw = beat.yaw_to.unwrap_or(start_yaw);

        if t < t0 {
            return ActorTimelineState {
                pos: cur_pos,
                yaw_deg: cur_yaw,
                turn_start_yaw_deg: cur_yaw,
                turn_delta_deg: 0.0,
                base_action: "idle".to_string(),
                upper_action: None,
                upper_weight: 0.0,
                local_t: t.max(0.0),
                beat_dur: (t0 - 0.0).max(0.5),
                beat_progress: 0.0,
                move_speed: 0.0,
                seat_height: cur_seat,
                expr: cur_expr,
                look_at: cur_look,
                bvh_path: None,
                motion_clip: None,
                beat_idx: None,
                speaking: false,
                hand_pose: None,
                hand_l_pose: None,
                hand_r_pose: None,
                focus_target: None,
                reach_prop: None,
                reach_hand: None,
            };
        }

        if let Some(ref pid) = beat.target_prop {
            if let Some(prop) = props.get(pid) {
                cur_seat = prop.seat_height.unwrap_or(0.28);
            }
        }
        if let Some(ref e) = beat.expr {
            cur_expr = e.clone();
        }
        if let Some(lk) = beat.look_at {
            cur_look = lk;
        }

        if t <= t1 {
            let raw_p = ((t - t0) / dur).clamp(0.0, 1.0);
            let p = if beat.base == "walk" || beat.base == "run" || beat.base == "sneak" {
                // Linear travel during locomotion prevents foot-speed distortion
                raw_p
            } else {
                eval_ease(beat.ease.as_deref(), raw_p)
            };
            let has_curve = beat.path_points.as_ref().is_some_and(|w| !w.is_empty());
            let (mut pos, path_tangent, travel_dist) = if has_curve {
                let wps = beat.path_points.as_deref().unwrap_or(&[]);
                let s = sample_arc_length_path(start_pos, wps, end_pos, p);
                (s.pos, Some(s.tangent), s.total_length)
            } else {
                (
                    start_pos.lerp(end_pos, p),
                    None,
                    start_pos.distance(end_pos),
                )
            };
            let orient_path = beat
                .orient_to_path
                .unwrap_or(has_curve && beat.yaw_to.is_none());
            let yaw_deg = if beat.base == "stand_then_turn_360" {
                // First 26% stand up smoothly at start_yaw, then spin cleanly with wind-up & settle
                let spin_p = eval_ease(
                    Some("in_out_cubic"),
                    ((raw_p - 0.26) / 0.74).clamp(0.0, 1.0),
                );
                start_yaw + (end_yaw - start_yaw) * spin_p
            } else if orient_path {
                if let Some(tan) = path_tangent {
                    tangent_to_yaw_deg(tan, start_yaw)
                } else {
                    tangent_to_yaw_deg(end_pos - start_pos, start_yaw)
                }
            } else {
                start_yaw + (end_yaw - start_yaw) * p
            };
            if beat.base == "stand_then_turn_360" {
                // Step forward clear of the bench during the stand-up phase (0..34%) BEFORE spinning 360°!
                let clear_p = eval_ease(Some("out_cubic"), (raw_p / 0.34).clamp(0.0, 1.0));
                pos = start_pos.lerp(end_pos, clear_p);
            }
            let move_speed = if dur > 1e-3 { travel_dist / dur } else { 0.0 };

            // Smooth fade-in / fade-out envelope on upper-body overrides
            let target_w = beat.upper_weight.unwrap_or(1.0).clamp(0.0, 1.0);
            let fade_in = ((t - t0) / 0.18).clamp(0.0, 1.0);
            let fade_out = ((t1 - t) / 0.18).clamp(0.0, 1.0);
            let upper_w = if beat.upper.is_some() {
                target_w * fade_in.min(fade_out)
            } else {
                0.0
            };

            return ActorTimelineState {
                pos,
                yaw_deg,
                turn_start_yaw_deg: start_yaw,
                turn_delta_deg: end_yaw - start_yaw,
                base_action: beat.base.clone(),
                upper_action: beat.upper.clone(),
                upper_weight: upper_w,
                local_t: t - t0,
                beat_dur: dur,
                beat_progress: raw_p,
                move_speed,
                seat_height: cur_seat,
                expr: cur_expr,
                look_at: cur_look,
                bvh_path: beat.bvh.clone().or_else(|| {
                    beat.clip_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|id| format!("clip:{}", id))
                }),
                motion_clip: beat
                    .motion_clip
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from),
                beat_idx: Some(*orig_idx),
                speaking: beat.speaking.unwrap_or(false),
                hand_pose: beat.hand_pose.clone(),
                hand_l_pose: beat.hand_l_pose.clone(),
                hand_r_pose: beat.hand_r_pose.clone(),
                focus_target: beat.focus_target.clone(),
                reach_prop: beat.reach_prop.clone(),
                reach_hand: beat.reach_hand.clone(),
            };
        }

        // Advance persistent state past finished beat
        cur_pos = end_pos;
        cur_yaw = if beat.path_points.as_ref().is_some_and(|w| !w.is_empty())
            && beat.orient_to_path.unwrap_or(beat.yaw_to.is_none())
        {
            let wps = beat.path_points.as_deref().unwrap_or(&[]);
            let end_s = sample_arc_length_path(start_pos, wps, end_pos, 1.0);
            tangent_to_yaw_deg(end_s.tangent, end_yaw)
        } else {
            end_yaw
        };
        last_t1 = t1;
    }

    ActorTimelineState {
        pos: cur_pos,
        yaw_deg: cur_yaw,
        turn_start_yaw_deg: cur_yaw,
        turn_delta_deg: 0.0,
        base_action: "idle".to_string(),
        upper_action: None,
        upper_weight: 0.0,
        local_t: (t - last_t1).max(0.0),
        beat_dur: 1.0,
        beat_progress: 1.0,
        move_speed: 0.0,
        seat_height: cur_seat,
        expr: cur_expr,
        look_at: cur_look,
        bvh_path: None,
        motion_clip: None,
        beat_idx: None,
        speaking: false,
        hand_pose: None,
        hand_l_pose: None,
        hand_r_pose: None,
        focus_target: None,
        reach_prop: None,
        reach_hand: None,
    }
}

/// Deterministic organic eye-blink weight (`0.0` open -> `1.0` closed) seeded per actor id.
pub fn organic_blink_at(actor_id: &str, t: f32) -> f32 {
    let seed: u32 = actor_id
        .bytes()
        .fold(17u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    let period = 3.1 + (seed % 9) as f32 * 0.14;
    let phase = (t + (seed % 17) as f32 * 0.23) % period;
    let blink_dur = 0.15;
    if phase < blink_dur {
        let u = phase / blink_dur;
        (u * PI).sin().powi(2)
    } else {
        0.0
    }
}
