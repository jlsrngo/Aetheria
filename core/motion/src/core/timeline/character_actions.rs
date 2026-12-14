//! Procedural Character Action Sequence Parser & Universal Motion Timeline Compiler.
//!
//! Owned by `motion-core` (not `aetheria-engine`) so semantic action verbs (`idle`, `walk`, `run`,
//! `turn`, `look_at`, `look_around`, `raise_hand`, `bend`, `squat`, `stop`) compile directly into
//! canonical `aetheria.universal-motion/v1` timelines inside the authoritative Motion Kernel.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// High-level semantic character action verbs compiled into Motion Core timelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterActionKind {
    Idle,
    Walk,
    Run,
    Turn,
    LookAt,
    LookAround,
    RaiseHand,
    Bend,
    Squat,
    Stop,
}

/// One timed action segment in a [`CharacterActionSequence`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterActionStep {
    pub action: CharacterActionKind,
    pub start: f32,
    pub end: f32,
    #[serde(default)]
    pub direction: Option<[f32; 3]>,
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default, alias = "target_direction")]
    pub target_direction: Option<[f32; 3]>,
}

/// Declarative AI/Studio character motion sequence compiled into authoritative `SimulationWorld`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterActionSequence {
    pub actor: String,
    pub duration: f32,
    pub sequence: Vec<CharacterActionStep>,
}

/// Compiled `aetheria.universal-motion/v1` JSON document + animation provenance tags.
#[derive(Debug, Clone)]
pub struct CompiledActionTimeline {
    pub motion_doc_json: String,
    pub duration_s: f32,
    pub phase_tags: Vec<String>,
}

/// Deterministic action-verb parser turning a natural-language motion prompt into a
/// [`CharacterActionSequence`] applicable to any rigged scene.
pub fn parse_action_sequence_from_prompt(prompt: &str, actor: &str) -> CharacterActionSequence {
    let lower = prompt.to_ascii_lowercase();
    let obj_id = if actor.trim().is_empty() {
        "actor".to_string()
    } else {
        actor.trim().to_string()
    };

    fn push_step(
        steps: &mut Vec<CharacterActionStep>,
        t: &mut f32,
        action: CharacterActionKind,
        dur: f32,
        speed: Option<f32>,
        dir: Option<[f32; 3]>,
        tgt: Option<[f32; 3]>,
    ) {
        steps.push(CharacterActionStep {
            action,
            start: *t,
            end: *t + dur,
            direction: dir,
            speed,
            target_direction: tgt,
        });
        *t += dur;
    }

    let mut steps: Vec<CharacterActionStep> = Vec::new();
    let mut t = 0.0f32;

    if lower.contains("run") || lower.contains("sprint") || lower.contains("lari") {
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::Run,
            1.6,
            Some(2.0),
            Some([0.0, -1.0, 0.0]),
            None,
        );
    } else if lower.contains("walk") || lower.contains("jalan") {
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::Walk,
            1.8,
            Some(1.05),
            Some([0.0, -1.0, 0.0]),
            None,
        );
    }
    if lower.contains("turn") || lower.contains("putar") {
        push_step(&mut steps, &mut t, CharacterActionKind::Turn, 0.8, None, None, None);
    }
    if lower.contains("squat") || lower.contains("jongkok") {
        push_step(&mut steps, &mut t, CharacterActionKind::Squat, 1.1, None, None, None);
    }
    if lower.contains("bend") || lower.contains("bow") || lower.contains("membungkuk") {
        push_step(&mut steps, &mut t, CharacterActionKind::Bend, 1.0, None, None, None);
    }
    if lower.contains("stop") || lower.contains("berhenti") {
        push_step(&mut steps, &mut t, CharacterActionKind::Stop, 0.5, None, None, None);
    }
    if lower.contains("look around") || lower.contains("menoleh") {
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::LookAround,
            1.2,
            None,
            None,
            None,
        );
    } else if lower.contains("look") || lower.contains("lihat") {
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::LookAt,
            0.9,
            None,
            None,
            Some([1.0, 0.1, 0.3]),
        );
    }
    if lower.contains("wave")
        || lower.contains("waving")
        || lower.contains("rais")
        || lower.contains("angkat tangan")
        || lower.contains("melambai")
    {
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::RaiseHand,
            0.9,
            None,
            None,
            None,
        );
    }
    if steps.is_empty() {
        push_step(&mut steps, &mut t, CharacterActionKind::Idle, 0.6, None, None, None);
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::Walk,
            1.6,
            Some(1.1),
            Some([0.0, -1.0, 0.0]),
            None,
        );
        push_step(&mut steps, &mut t, CharacterActionKind::Stop, 0.5, None, None, None);
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::LookAt,
            0.7,
            None,
            None,
            Some([1.0, 0.0, 0.25]),
        );
        push_step(
            &mut steps,
            &mut t,
            CharacterActionKind::RaiseHand,
            0.6,
            None,
            None,
            None,
        );
    }

    CharacterActionSequence {
        actor: obj_id,
        duration: t.max(1.0),
        sequence: steps,
    }
}

/// Compiles a semantic [`CharacterActionSequence`] into a canonical `aetheria.universal-motion/v1`
/// JSON document with root motion, contralateral limb swing, smooth blending, and easing.
pub fn compile_character_action_sequence(
    seq: &CharacterActionSequence,
) -> Result<CompiledActionTimeline, String> {
    let duration = seq.duration.max(0.2);
    let fps = 30u32;

    let mut timeline: Vec<serde_json::Value> = Vec::new();
    let mut root_pos = Vec3::ZERO;
    let mut op_seq = 0usize;
    let mut phase_tags: Vec<String> = Vec::new();
    let mut record_tag = |tag: &str| {
        if !phase_tags.iter().any(|t| t == tag) {
            phase_tags.push(tag.to_string());
        }
    };

    #[allow(clippy::too_many_arguments)]
    fn emit_op(
        timeline: &mut Vec<serde_json::Value>,
        op_seq: &mut usize,
        duration: f32,
        prefix: &str,
        target: &str,
        t0: f32,
        t1: f32,
        action_name: &str,
        vec: [f32; 3],
        ease: &str,
    ) {
        let s = t0.clamp(0.0, duration);
        let e = t1.clamp(s + 0.02, duration.max(s + 0.02));
        *op_seq += 1;
        timeline.push(serde_json::json!({
            "id": format!("{}_{}_{}", prefix, target, *op_seq),
            "targetId": target,
            "domain": "object",
            "t": [s, e],
            "ease": ease,
            "action": {
                "name": action_name,
                "params": { "vec": vec }
            }
        }));
    }
    macro_rules! push_named_op {
        ($prefix:expr, $target:expr, $t0:expr, $t1:expr, $act:expr, $vec:expr, $ease:expr $(,)?) => {
            emit_op(
                &mut timeline,
                &mut op_seq,
                duration,
                $prefix,
                $target,
                $t0,
                $t1,
                $act,
                $vec,
                $ease,
            )
        };
    }
    macro_rules! push_op {
        ($target:expr, $t0:expr, $t1:expr, $act:expr, $vec:expr, $ease:expr $(,)?) => {
            emit_op(
                &mut timeline,
                &mut op_seq,
                duration,
                "act",
                $target,
                $t0,
                $t1,
                $act,
                $vec,
                $ease,
            )
        };
    }

    for act in &seq.sequence {
        let t0 = act.start.clamp(0.0, duration);
        let t1 = act.end.clamp(t0 + 0.05, duration.max(t0 + 0.05));
        let seg_len = (t1 - t0).max(0.05);
        let mid = t0 + seg_len * 0.5;

        match act.action {
            CharacterActionKind::Idle => {
                push_op!("chest", t0, mid, "rotate", [2.5, 0.0, 0.0], "in_out_sine");
                push_op!("chest", mid, t1, "rotate", [-2.5, 0.0, 0.0], "in_out_sine");
                push_op!("neck", t0, mid, "rotate", [-1.5, 0.0, 0.0], "in_out_sine");
                push_op!("neck", mid, t1, "rotate", [1.5, 0.0, 0.0], "in_out_sine");
                push_op!("shoulder_l", t0, mid, "rotate", [0.0, 2.0, 0.0], "in_out_sine");
                push_op!("shoulder_l", mid, t1, "rotate", [0.0, -2.0, 0.0], "in_out_sine");
                push_op!("shoulder_r", t0, mid, "rotate", [0.0, -2.0, 0.0], "in_out_sine");
                push_op!("shoulder_r", mid, t1, "rotate", [0.0, 2.0, 0.0], "in_out_sine");
                record_tag("facial_articulation");
                let blink_t0 = t0 + seg_len * 0.42;
                let blink_mid = blink_t0 + (seg_len * 0.08).min(0.08);
                let blink_t1 = blink_mid + (seg_len * 0.08).min(0.08);
                push_op!("eye_l", blink_t0, blink_mid, "rotate", [18.0, 0.0, 0.0], "in_out_sine");
                push_op!("eye_l", blink_mid, blink_t1, "rotate", [-18.0, 0.0, 0.0], "in_out_sine");
                push_op!("eye_r", blink_t0, blink_mid, "rotate", [18.0, 0.0, 0.0], "in_out_sine");
                push_op!("eye_r", blink_mid, blink_t1, "rotate", [-18.0, 0.0, 0.0], "in_out_sine");
            }
            CharacterActionKind::Walk | CharacterActionKind::Run => {
                let is_run = matches!(act.action, CharacterActionKind::Run);
                let spd = act
                    .speed
                    .unwrap_or(if is_run { 2.4 } else { 1.1 })
                    .clamp(0.2, 5.0);
                let dir = act
                    .direction
                    .map(Vec3::from_array)
                    .unwrap_or(Vec3::Y)
                    .normalize_or_zero();
                let ant_dur = (seg_len * 0.12).clamp(0.06, 0.18);
                let ant_end = (t0 + ant_dur).min(t1 - 0.04);
                if ant_end > t0 + 0.03 {
                    record_tag("anticipation");
                    let lean_deg = if is_run { 10.0 } else { 5.5 };
                    push_named_op!(
                        "anticipation",
                        "chest",
                        t0,
                        ant_end,
                        "rotate",
                        [lean_deg, 0.0, 0.0],
                        "in_out_cubic",
                    );
                    push_named_op!(
                        "follow_through",
                        "chest",
                        (t1 - ant_dur).max(ant_end),
                        t1,
                        "rotate",
                        [-lean_deg, 0.0, 0.0],
                        "out_cubic",
                    );
                    record_tag("follow_through");
                }
                let next_pos = root_pos + dir * spd * seg_len;
                push_op!(
                    "root",
                    t0,
                    t1,
                    "move",
                    [next_pos.x, next_pos.y, next_pos.z],
                    "in_out_cubic",
                );
                root_pos = next_pos;

                let amp = if is_run { 44.0 } else { 28.0 };
                let knee_amp = if is_run { 62.0 } else { 36.0 };
                let ankle_amp = if is_run { 22.0 } else { 14.0 };
                let pelvis_yaw = if is_run { 10.0 } else { 6.0 };
                let cycles = ((seg_len * spd * 1.4).round() as usize).clamp(1, 8);
                let step_dt = seg_len / (cycles as f32 * 2.0);
                for c in 0..cycles {
                    let c0 = t0 + (c as f32 * 2.0) * step_dt;
                    let c1 = c0 + step_dt;
                    let c2 = c1 + step_dt;
                    let sign = if c % 2 == 0 { 1.0 } else { -1.0 };
                    push_op!("pelvis", c0, c1, "rotate", [0.0, 0.0, pelvis_yaw * sign], "in_out_sine");
                    push_op!("pelvis", c1, c2, "rotate", [0.0, 0.0, -pelvis_yaw * sign], "in_out_sine");
                    push_op!("spine", c0, c1, "rotate", [0.0, 0.0, -pelvis_yaw * 0.7 * sign], "in_out_sine");
                    push_op!("spine", c1, c2, "rotate", [0.0, 0.0, pelvis_yaw * 0.7 * sign], "in_out_sine");
                    push_op!("thigh_l", c0, c1, "rotate", [amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("thigh_l", c1, c2, "rotate", [-amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("shin_l", c0, c1, "rotate", [-knee_amp * sign.max(0.0) - 8.0, 0.0, 0.0], "in_out_sine");
                    push_op!("shin_l", c1, c2, "rotate", [knee_amp * sign.max(0.0) + 8.0, 0.0, 0.0], "in_out_sine");
                    push_op!("foot_l", c0, c1, "rotate", [ankle_amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("foot_l", c1, c2, "rotate", [-ankle_amp * sign, 0.0, 0.0], "in_out_sine");

                    push_op!("thigh_r", c0, c1, "rotate", [-amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("thigh_r", c1, c2, "rotate", [amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("shin_r", c0, c1, "rotate", [-knee_amp * (-sign).max(0.0) - 8.0, 0.0, 0.0], "in_out_sine");
                    push_op!("shin_r", c1, c2, "rotate", [knee_amp * (-sign).max(0.0) + 8.0, 0.0, 0.0], "in_out_sine");
                    push_op!("foot_r", c0, c1, "rotate", [-ankle_amp * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("foot_r", c1, c2, "rotate", [ankle_amp * sign, 0.0, 0.0], "in_out_sine");

                    push_op!("shoulder_l", c0, c1, "rotate", [0.0, 0.0, -5.0 * sign], "in_out_sine");
                    push_op!("shoulder_l", c1, c2, "rotate", [0.0, 0.0, 5.0 * sign], "in_out_sine");
                    push_op!("shoulder_r", c0, c1, "rotate", [0.0, 0.0, 5.0 * sign], "in_out_sine");
                    push_op!("shoulder_r", c1, c2, "rotate", [0.0, 0.0, -5.0 * sign], "in_out_sine");
                    push_op!("arm_l", c0, c1, "rotate", [-amp * 0.65 * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("arm_l", c1, c2, "rotate", [amp * 0.65 * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("arm_r", c0, c1, "rotate", [amp * 0.65 * sign, 0.0, 0.0], "in_out_sine");
                    push_op!("arm_r", c1, c2, "rotate", [-amp * 0.65 * sign, 0.0, 0.0], "in_out_sine");
                }
                if is_run {
                    push_op!("chest", t0, t0 + seg_len * 0.25, "rotate", [12.0, 0.0, 0.0], "smoothstep");
                    push_op!("chest", t1 - seg_len * 0.25, t1, "rotate", [-12.0, 0.0, 0.0], "smoothstep");
                }
            }
            CharacterActionKind::Stop => {
                record_tag("follow_through");
                let settle_peak = t0 + seg_len * 0.38;
                push_named_op!("follow_through", "chest", t0, settle_peak, "rotate", [7.5, 0.0, 0.0], "out_cubic");
                push_named_op!("follow_through", "chest", settle_peak, t1, "rotate", [-7.5, 0.0, 0.0], "in_out_sine");
                push_op!("root", t0, t1, "move", [root_pos.x, root_pos.y, root_pos.z], "out_cubic");
                push_op!("pelvis", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                push_op!("shin_l", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                push_op!("shin_r", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                push_op!("foot_l", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
                push_op!("foot_r", t0, t1, "rotate", [0.0, 0.0, 0.0], "out_cubic");
            }
            CharacterActionKind::Turn => {
                push_op!("neck", t0, mid, "rotate", [0.0, 0.0, 20.0], "in_out_sine");
                push_op!("neck", mid, t1, "rotate", [0.0, 0.0, -20.0], "in_out_sine");
                push_op!("pelvis", t0, t1, "rotate", [0.0, 0.0, 12.0], "in_out_cubic");
                push_op!("root", t0, t1, "rotate", [0.0, 0.0, 90.0], "in_out_cubic");
            }
            CharacterActionKind::LookAt => {
                let tgt = act.target_direction.map(Vec3::from_array).unwrap_or(Vec3::X);
                let yaw = tgt.x.atan2(tgt.z.abs().max(0.25)).to_degrees().clamp(-65.0, 65.0);
                let pitch = (-tgt.y)
                    .atan2(tgt.x.hypot(tgt.z).max(0.25))
                    .to_degrees()
                    .clamp(-25.0, 25.0);
                let eye_lead_end = t0 + seg_len * 0.45;
                push_op!("eye_l", t0, eye_lead_end, "rotate", [pitch * 0.45, 0.0, yaw * 0.35], "out_cubic");
                push_op!("eye_r", t0, eye_lead_end, "rotate", [pitch * 0.45, 0.0, yaw * 0.35], "out_cubic");
                push_op!("neck", t0, t1, "rotate", [pitch * 0.35, 0.0, yaw * 0.35], "in_out_cubic");
                push_op!("head", t0, t1, "rotate", [pitch * 0.65, 0.0, yaw * 0.65], "in_out_cubic");
            }
            CharacterActionKind::LookAround => {
                let q1 = t0 + seg_len * 0.30;
                let q2 = t0 + seg_len * 0.70;
                push_op!("eye_l", t0, q1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                push_op!("eye_l", q1, q2, "rotate", [0.0, 0.0, 36.0], "in_out_sine");
                push_op!("eye_l", q2, t1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                push_op!("eye_r", t0, q1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                push_op!("eye_r", q1, q2, "rotate", [0.0, 0.0, 36.0], "in_out_sine");
                push_op!("eye_r", q2, t1, "rotate", [0.0, 0.0, -18.0], "in_out_sine");
                push_op!("neck", t0, q1, "rotate", [0.0, 0.0, -14.0], "in_out_sine");
                push_op!("neck", q1, q2, "rotate", [0.0, 0.0, 28.0], "in_out_sine");
                push_op!("neck", q2, t1, "rotate", [0.0, 0.0, -14.0], "in_out_sine");
                push_op!("head", t0, q1, "rotate", [0.0, 0.0, -32.0], "in_out_sine");
                push_op!("head", q1, q2, "rotate", [0.0, 0.0, 64.0], "in_out_sine");
                push_op!("head", q2, t1, "rotate", [0.0, 0.0, -32.0], "in_out_sine");
            }
            CharacterActionKind::RaiseHand => {
                record_tag("anticipation");
                record_tag("follow_through");
                record_tag("facial_articulation");
                let ant_end = t0 + seg_len * 0.16;
                let peak_t = t0 + seg_len * 0.80;
                push_named_op!("anticipation", "shoulder_r", t0, ant_end, "rotate", [0.0, 4.0, 0.0], "in_out_sine");
                push_named_op!("anticipation", "arm_r", t0, ant_end, "rotate", [14.0, 0.0, 4.0], "in_out_sine");
                push_op!("shoulder_r", ant_end, peak_t, "rotate", [0.0, -22.0, 0.0], "in_out_cubic");
                push_op!("arm_r", ant_end, peak_t, "rotate", [-142.0, 0.0, -28.0], "in_out_cubic");
                push_named_op!("follow_through", "shoulder_r", peak_t, t1, "rotate", [0.0, 2.0, 0.0], "out_cubic");
                push_named_op!("follow_through", "arm_r", peak_t, t1, "rotate", [8.0, 0.0, 2.0], "out_cubic");
                push_op!("jaw", t0, mid, "rotate", [12.0, 0.0, 0.0], "in_out_sine");
                push_op!("jaw", mid, t1, "rotate", [-12.0, 0.0, 0.0], "in_out_sine");
            }
            CharacterActionKind::Bend => {
                push_op!("spine", t0, mid, "rotate", [16.0, 0.0, 0.0], "in_out_cubic");
                push_op!("spine", mid, t1, "rotate", [-16.0, 0.0, 0.0], "in_out_cubic");
                push_op!("chest", t0, mid, "rotate", [24.0, 0.0, 0.0], "in_out_cubic");
                push_op!("chest", mid, t1, "rotate", [-24.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_l", t0, mid, "rotate", [-12.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_l", mid, t1, "rotate", [12.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_r", t0, mid, "rotate", [-12.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_r", mid, t1, "rotate", [12.0, 0.0, 0.0], "in_out_cubic");
            }
            CharacterActionKind::Squat => {
                push_op!("root", t0, mid, "move", [root_pos.x, root_pos.y, root_pos.z - 0.24], "in_out_cubic");
                push_op!("root", mid, t1, "move", [root_pos.x, root_pos.y, root_pos.z], "in_out_cubic");
                push_op!("thigh_l", t0, mid, "rotate", [48.0, 0.0, 0.0], "in_out_cubic");
                push_op!("thigh_l", mid, t1, "rotate", [-48.0, 0.0, 0.0], "in_out_cubic");
                push_op!("thigh_r", t0, mid, "rotate", [48.0, 0.0, 0.0], "in_out_cubic");
                push_op!("thigh_r", mid, t1, "rotate", [-48.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_l", t0, mid, "rotate", [-76.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_l", mid, t1, "rotate", [76.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_r", t0, mid, "rotate", [-76.0, 0.0, 0.0], "in_out_cubic");
                push_op!("shin_r", mid, t1, "rotate", [76.0, 0.0, 0.0], "in_out_cubic");
                push_op!("foot_l", t0, mid, "rotate", [28.0, 0.0, 0.0], "in_out_cubic");
                push_op!("foot_l", mid, t1, "rotate", [-28.0, 0.0, 0.0], "in_out_cubic");
                push_op!("foot_r", t0, mid, "rotate", [28.0, 0.0, 0.0], "in_out_cubic");
                push_op!("foot_r", mid, t1, "rotate", [-28.0, 0.0, 0.0], "in_out_cubic");
                push_op!("chest", t0, mid, "rotate", [16.0, 0.0, 0.0], "in_out_cubic");
                push_op!("chest", mid, t1, "rotate", [-16.0, 0.0, 0.0], "in_out_cubic");
            }
        }
    }

    let doc = serde_json::json!({
        "schema": "aetheria.universal-motion/v1",
        "schemaVersion": 1,
        "fps": fps,
        "duration": duration,
        "objects": [
            { "id": "root", "domain": "object", "kind": "prop" },
            { "id": "pelvis", "domain": "object", "kind": "prop" },
            { "id": "spine", "domain": "object", "kind": "prop" },
            { "id": "chest", "domain": "object", "kind": "prop" },
            { "id": "neck", "domain": "object", "kind": "prop" },
            { "id": "head", "domain": "object", "kind": "prop" },
            { "id": "eye_l", "domain": "object", "kind": "prop" },
            { "id": "eye_r", "domain": "object", "kind": "prop" },
            { "id": "jaw", "domain": "object", "kind": "prop" },
            { "id": "shoulder_l", "domain": "object", "kind": "prop" },
            { "id": "shoulder_r", "domain": "object", "kind": "prop" },
            { "id": "arm_l", "domain": "object", "kind": "prop" },
            { "id": "arm_r", "domain": "object", "kind": "prop" },
            { "id": "thigh_l", "domain": "object", "kind": "prop" },
            { "id": "thigh_r", "domain": "object", "kind": "prop" },
            { "id": "shin_l", "domain": "object", "kind": "prop" },
            { "id": "shin_r", "domain": "object", "kind": "prop" },
            { "id": "foot_l", "domain": "object", "kind": "prop" },
            { "id": "foot_r", "domain": "object", "kind": "prop" }
        ],
        "timeline": timeline
    });
    let motion_doc_json = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    Ok(CompiledActionTimeline {
        motion_doc_json,
        duration_s: duration,
        phase_tags,
    })
}

/// Bridges a [`CharacterActionSequence`] into reusable [`crate::core::action::ActionClip`] +
/// [`crate::core::overlay::NlaTrack`] datablocks while leaving the JSON `UniversalMotionDoc` output
/// of [`compile_character_action_sequence`] unchanged.
pub fn compile_action_sequence_to_action_and_nla(
    seq: &CharacterActionSequence,
    fps: f32,
) -> Result<(crate::core::action::ActionClip, crate::core::overlay::NlaTrack), String> {
    use crate::core::action::{ActionChannelBag, ActionClip, ActionMarker, ActionMarkerKind};
    use crate::core::contract::UniversalMotionDoc;
    use crate::core::interpolation::ScalarKeyframe;
    use crate::core::overlay::{NlaStrip, NlaTrack, RootMotionState};
    use glam::{EulerRot, Quat};
    use std::collections::BTreeMap;

    let fps = fps.max(1.0);
    let compiled = compile_character_action_sequence(seq)?;
    let doc: UniversalMotionDoc =
        serde_json::from_str(&compiled.motion_doc_json).map_err(|e| e.to_string())?;

    let mut bag = ActionChannelBag::default();
    let mut bone_rot_map: BTreeMap<String, Vec<(f32, Quat)>> = BTreeMap::new();
    let mut root_keys: Vec<(f32, RootMotionState)> = Vec::new();
    let mut root_pos = Vec3::ZERO;
    let mut root_yaw_rad = 0.0f32;

    for item in &doc.timeline {
        let t1 = item.t[1];
        let Some(ref act) = item.action else { continue };
        let Some(vec_val) = act.params.get("vec").and_then(|v| v.as_array()) else { continue };
        if vec_val.len() != 3 {
            continue;
        }
        let v = [
            vec_val[0].as_f64().unwrap_or(0.0) as f32,
            vec_val[1].as_f64().unwrap_or(0.0) as f32,
            vec_val[2].as_f64().unwrap_or(0.0) as f32,
        ];
        if item.target_id == "root" {
            match act.name.as_str() {
                "move" => root_pos = Vec3::from_array(v),
                "rotate" => root_yaw_rad += v[2].to_radians(),
                _ => {}
            }
            root_keys.push((
                t1,
                RootMotionState {
                    pos: root_pos,
                    yaw_rad: root_yaw_rad,
                    velocity: Vec3::ZERO,
                },
            ));
            for (axis, val) in [("x", root_pos.x), ("y", root_pos.y), ("z", root_pos.z)] {
                bag.channels
                    .entry(format!("root/pos.{axis}"))
                    .or_default()
                    .push(ScalarKeyframe::new(t1, val));
            }
        } else if act.name == "rotate" {
            let q = Quat::from_euler(
                EulerRot::XYZ,
                v[0].to_radians(),
                v[1].to_radians(),
                v[2].to_radians(),
            );
            bone_rot_map
                .entry(item.target_id.clone())
                .or_default()
                .push((t1, q));
        }
    }
    for (bone, mut keys) in bone_rot_map {
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        bag.bone_rot_keys.insert(bone, keys);
    }
    root_keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    bag.root_keys = root_keys;

    let mut markers = Vec::with_capacity(seq.sequence.len());
    for step in &seq.sequence {
        markers.push(ActionMarker {
            time_s: step.start.clamp(0.0, compiled.duration_s),
            name: format!("{:?}", step.action).to_ascii_lowercase(),
            kind: ActionMarkerKind::PoseTag,
        });
    }

    let action_id = format!("{}_action", seq.actor.trim().max("actor"));
    let mut slots = BTreeMap::new();
    slots.insert("default".to_string(), bag);
    let end_frame = (compiled.duration_s * fps).max(1.0);
    let clip = ActionClip {
        id: action_id.clone(),
        name: format!("{} Sequence", seq.actor),
        frame_range: (0.0, end_frame),
        fps,
        groups: Vec::new(),
        slots,
        markers,
    };
    let strip = NlaStrip::clip(
        format!("{action_id}_strip"),
        action_id,
        0.0,
        compiled.duration_s,
        0.0,
        compiled.duration_s,
    );
    let track = NlaTrack {
        name: format!("{}_track", seq.actor),
        muted: false,
        solo: false,
        protected: false,
        strips: vec![strip],
    };
    Ok((clip, track))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_action_sequence_to_action_and_nla_produces_slotted_clip_and_strip() {
        let seq = parse_action_sequence_from_prompt("walk forward and wave", "hero");
        let (clip, track) = compile_action_sequence_to_action_and_nla(&seq, 30.0)
            .expect("action+nla bridge must compile");
        assert!(clip.slots.contains_key("default"));
        assert!(!clip.slots["default"].bone_rot_keys.is_empty());
        assert_eq!(track.strips.len(), 1);
        assert_eq!(track.strips[0].action_id, clip.id);
    }
}
