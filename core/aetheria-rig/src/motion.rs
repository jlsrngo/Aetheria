//! Easing curves, CubicBezier solver, and multi-layer actor timeline evaluation.

use crate::schema::{ActorSpec, PropSpec, TimelineBeat};
use glam::Vec3;
use std::collections::HashMap;
use std::f32::consts::PI;

/// Evaluates named easing curves (`linear`, `in_quad`, `out_quad`, `in_out_quad`,
/// `in_cubic`, `out_cubic`, `in_out_cubic`, `out_back`, `out_elastic`).
pub fn eval_ease(name: Option<&str>, x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    match name.unwrap_or("in_out_cubic").trim().to_ascii_lowercase().as_str() {
        "linear" => t,
        "in_quad" | "ease_in" => t * t,
        "out_quad" | "ease_out" => 1.0 - (1.0 - t) * (1.0 - t),
        "in_out_quad" => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
            }
        }
        "in_cubic" => t * t * t,
        "out_cubic" => 1.0 - (1.0 - t).powi(3),
        "out_back" => {
            let c1 = 1.70158;
            let c3 = c1 + 1.0;
            1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
        }
        "out_elastic" => {
            if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                let c4 = (2.0 * PI) / 3.0;
                2.0f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
            }
        }
        _ => {
            // Smooth C1 cubic in-out
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
            }
        }
    }
}

/// Evaluates a 1D cubic Bezier ease `(p1x, p1y, p2x, p2y)` using Newton-Raphson iterations.
pub fn cubic_bezier_ease(p1x: f32, p1y: f32, p2x: f32, p2y: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let mut u = x;
    for _ in 0..6 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * p1x + 3.0 * inv * u * u * p2x + u * u * u;
        let dbx = 3.0 * inv * inv * p1x
            + 6.0 * inv * u * (p2x - p1x)
            + 3.0 * u * u * (1.0 - p2x);
        if dbx.abs() < 1e-5 {
            break;
        }
        u = (u - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * p1y + 3.0 * inv * u * u * p2y + u * u * u
}

#[derive(Debug, Clone)]
pub struct ActorTimelineState {
    pub pos: Vec3,
    pub yaw_deg: f32,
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
    pub speaking: bool,
}

/// Resolves continuous actor root position, yaw, active base/upper action, expression,
/// and target prop height at time `t` by walking the actor's ordered `TimelineBeat` list.
pub fn evaluate_actor_timeline(
    actor: &ActorSpec,
    timeline: &[TimelineBeat],
    props: &HashMap<String, &PropSpec>,
    t: f32,
) -> ActorTimelineState {
    let mut beats: Vec<&TimelineBeat> = timeline.iter().filter(|b| b.actor == actor.id).collect();
    beats.sort_by(|a, b| a.t[0].total_cmp(&b.t[0]));

    let mut cur_pos = Vec3::from_array(actor.start_pos);
    let mut cur_yaw = actor.start_yaw;
    let mut cur_expr = "senang".to_string();
    let mut cur_look = [0.0f32, 0.0f32];
    let mut cur_seat = 0.28f32;

    for beat in &beats {
        let t0 = beat.t[0];
        let t1 = beat.t[1].max(t0 + 1e-4);
        let dur = t1 - t0;

        let start_pos = cur_pos;
        let end_pos = beat.move_to.map(Vec3::from_array).unwrap_or(start_pos);
        let start_yaw = beat.yaw.unwrap_or(cur_yaw);
        let end_yaw = beat.yaw_to.unwrap_or(start_yaw);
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

        if t < t0 {
            return ActorTimelineState {
                pos: cur_pos,
                yaw_deg: cur_yaw,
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
                speaking: false,
            };
        }

        if t <= t1 {
            let raw_p = ((t - t0) / dur).clamp(0.0, 1.0);
            let p = if beat.base == "walk" || beat.base == "run" || beat.base == "sneak" {
                // Linear travel during locomotion prevents foot-speed distortion
                raw_p
            } else {
                eval_ease(beat.ease.as_deref(), raw_p)
            };
            let pos = start_pos.lerp(end_pos, p);
            let yaw_deg = if beat.base == "stand_then_turn_360" {
                // First 26% stand up smoothly at start_yaw, then spin cleanly with wind-up & settle
                let spin_p = eval_ease(Some("in_out_cubic"), ((raw_p - 0.26) / 0.74).clamp(0.0, 1.0));
                start_yaw + (end_yaw - start_yaw) * spin_p
            } else {
                start_yaw + (end_yaw - start_yaw) * p
            };
            let pos = if beat.base == "stand_then_turn_360" {
                // Step forward clear of the bench during the stand-up phase (0..34%) BEFORE spinning 360°!
                let clear_p = eval_ease(Some("out_cubic"), (raw_p / 0.34).clamp(0.0, 1.0));
                start_pos.lerp(end_pos, clear_p)
            } else {
                pos
            };
            let dist = start_pos.distance(end_pos);
            let move_speed = if dur > 1e-3 { dist / dur } else { 0.0 };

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
                bvh_path: beat.bvh.clone(),
                speaking: beat.speaking.unwrap_or(false),
            };
        }

        // Advance persistent state past finished beat
        cur_pos = end_pos;
        cur_yaw = end_yaw;
    }

    ActorTimelineState {
        pos: cur_pos,
        yaw_deg: cur_yaw,
        base_action: "idle".to_string(),
        upper_action: None,
        upper_weight: 0.0,
        local_t: t.max(0.0),
        beat_dur: 1.0,
        beat_progress: 1.0,
        move_speed: 0.0,
        seat_height: cur_seat,
        expr: cur_expr,
        look_at: cur_look,
        bvh_path: None,
        speaking: false,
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
