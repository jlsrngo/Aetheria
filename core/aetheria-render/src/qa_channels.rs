//! Quantitative channel-level motion QA (`aetheria.channel_qa.v1`, Prompt 22 M3).
//!
//! Computes Lampiran B metrics without `base_action` guards on `ground_locked` feet:
//! saturation %, rate windup, peak velocity/accel, joint angular velocity deg/s,
//! planted foot drift, ground penetration, seam/loop jump ratio, aliasing risk, and dead tracks.

use crate::channel_motion::CompiledChannelMotion;
use crate::custom_bone_channels::ChannelBounds;
use crate::intent_feedback::{FeedbackSuggestion, Rfc6902Op};
use crate::scene::RigScene;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelQaMetric {
    pub ch: String,
    pub min: f32,
    pub max: f32,
    pub sat_pct: f32,
    pub peak_rate: f32,
    pub peak_accel: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JointQaMetric {
    pub group: String,
    pub peak_ang_vel_deg_s: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootQaSummary {
    pub planted_drift_max_m: f32,
    pub ground_pen_max_m: f32,
    pub clamp_frames: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeamSummary {
    pub jump_ratio: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelQaReport {
    pub schema: String,
    pub status: String,
    pub duration: f32,
    pub fps: u32,
    pub channels: Vec<ChannelQaMetric>,
    pub joints: Vec<JointQaMetric>,
    pub feet: FootQaSummary,
    pub seam: SeamSummary,
    pub alias_risk: Vec<String>,
    pub issues: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<FeedbackSuggestion>,
}

fn r3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn r4(v: f32) -> f32 {
    (v * 10000.0).round() / 10000.0
}

fn sev(s: &str) -> u8 {
    match s {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    }
}

fn worst<'a>(a: &'a str, b: &'a str) -> &'a str {
    if sev(b) > sev(a) {
        b
    } else {
        a
    }
}

const JOINT_GROUPS: &[(&str, &[BoneId])] = &[
    ("armL", &[BoneId::UpperArmL, BoneId::ForeArmL]),
    ("armR", &[BoneId::UpperArmR, BoneId::ForeArmR]),
    ("legL", &[BoneId::ThighL, BoneId::ShinL]),
    ("legR", &[BoneId::ThighR, BoneId::ShinR]),
    ("head", &[BoneId::Neck, BoneId::Head]),
    ("torso", &[BoneId::SpineLower, BoneId::SpineUpper]),
    ("root", &[BoneId::Root]),
];

struct TrackAcc {
    ti: usize,
    id: String,
    bounds: ChannelBounds,
    is_rate: bool,
    is_animated: bool,
    vals: Vec<f32>,
    sat_frames: usize,
    sat_t_min: Option<f32>,
    sat_t_max: Option<f32>,
    max_windup_excess: f32,
    sat_side: &'static str,
}

pub fn evaluate_channel_qa(scene: &RigScene, sample_fps: Option<u32>) -> ChannelQaReport {
    let fps = sample_fps.unwrap_or(scene.spec.fps).clamp(8, 60);
    let dur = scene.spec.duration_sec();
    let total_frames = ((dur * fps as f32).ceil() as usize).clamp(2, 600);
    let dt = dur / (total_frames - 1).max(1) as f32;
    let prop_map: HashMap<String, &crate::schema::PropSpec> = scene
        .spec
        .stage
        .props
        .iter()
        .map(|p| (p.id.clone(), p))
        .collect();

    let mut status = "pass";
    let mut ranked_issues: Vec<(u8, String)> = Vec::new();
    let mut all_channels: Vec<ChannelQaMetric> = Vec::new();
    let mut alias_risk: Vec<String> = Vec::new();
    let mut suggestions: Vec<FeedbackSuggestion> = Vec::new();
    let mut joint_peaks: [f32; 7] = [0.0; 7];
    let mut max_drift = 0.0f32;
    let mut max_ground_pen = 0.0f32;
    let mut total_clamp_frames = 0usize;
    let mut worst_seam = 1.0f32;

    for (ai, actor) in scene.spec.actors.iter().enumerate() {
        let cm_opt: Option<&CompiledChannelMotion> = scene.actor_channel_motion(actor);
        let cm_inline = actor.inline_channel_motion.is_some();
        let scale = actor.scale.max(0.2);
        let props = scene.actor_props(actor);
        let max_leg_reach = (props.thigh_len + props.shin_len) * scale;
        let max_arm_reach = (props.upper_arm_len + props.fore_arm_len) * scale;
        let ankle_h = props.ankle_height * scale;

        let mut track_accs: Vec<TrackAcc> = cm_opt
            .map(|cm| {
                let mut v = Vec::with_capacity(cm.track_count());
                for ti in 0..cm.track_count() {
                    let (id, bounds, is_rate, is_animated) = cm.track_meta(ti);
                    v.push(TrackAcc {
                        ti,
                        id: id.to_string(),
                        bounds,
                        is_rate,
                        is_animated,
                        vals: Vec::with_capacity(total_frames),
                        sat_frames: 0,
                        sat_t_min: None,
                        sat_t_max: None,
                        max_windup_excess: 0.0,
                        sat_side: "range",
                    });
                }
                v
            })
            .unwrap_or_default();

        if let Some(cm) = cm_opt {
            let doc_pfx = if cm_inline {
                format!("/actors/{ai}/inlineChannelMotion")
            } else {
                String::new()
            };
            for risk in cm.aliasing_risks(fps) {
                ranked_issues.push((1, risk.clone()));
                alias_risk.push(risk);
                status = worst(status, "warn");
            }
            let nyquist = (fps as f32) * 0.5;
            for (ti, tr) in cm.doc.tracks.iter().enumerate() {
                for (oi, osc) in tr.osc.iter().enumerate() {
                    if osc.hz > nyquist {
                        let safe_hz = r3((nyquist * 0.85).max(0.1));
                        let path = format!("{doc_pfx}/tracks/{ti}/osc/{oi}/hz");
                        suggestions.push(FeedbackSuggestion {
                            code: "ALIAS_HZ".into(),
                            path: path.clone(),
                            message: format!(
                                "Set {} osc[{oi}].hz={safe_hz} (<= Nyquist {nyquist:.1} Hz)",
                                tr.ch
                            ),
                            candidates: vec![format!("{safe_hz}")],
                            patch: Some(vec![Rfc6902Op {
                                op: "replace".into(),
                                path,
                                value: Some(json!(safe_hz)),
                            }]),
                        });
                    }
                }
                if cm.doc.looping {
                    if let Some(ref ks) = tr.keys {
                        if ks.len() >= 2 && (ks[0].v - ks[ks.len() - 1].v).abs() > 1e-3 {
                            let last = ks.len() - 1;
                            let path = format!("{doc_pfx}/tracks/{ti}/keys/{last}/1");
                            let target_v = r3(ks[0].v);
                            suggestions.push(FeedbackSuggestion {
                                code: "LOOP_SEAM".into(),
                                path: path.clone(),
                                message: format!("Loop mismatch on {} end={:.3} != start={:.3}; set end={target_v}", tr.ch, ks[last].v, ks[0].v),
                                candidates: vec![format!("{target_v}")],
                                patch: Some(vec![Rfc6902Op { op: "replace".into(), path, value: Some(json!(target_v)) }]),
                            });
                            status = worst(status, "warn");
                            ranked_issues.push((1, format!("loop_seam: {} start={:.3} != end={:.3}; set keys[{last}]={target_v}", tr.ch, ks[0].v, ks[last].v)));
                        }
                    }
                }
            }
        }

        let mut prev_l_planted: Option<Vec3> = None;
        let mut prev_r_planted: Option<Vec3> = None;
        let mut prev_root_pos: Option<Vec3> = None;
        let mut prev_root_yaw: Option<f32> = None;
        let mut prev_anchors: Option<[Vec3; 6]> = None;
        let mut first_anchors: Option<[Vec3; 6]> = None;
        let mut step_deltas: Vec<f32> = Vec::with_capacity(total_frames);
        let mut prev_rots: Option<[Quat; crate::skeleton::BONE_COUNT]> = None;

        for f in 0..total_frames {
            let t = f as f32 * dt;
            if let Some(cm) = cm_opt {
                let wt = cm.wrap_time(t);
                for (ti, acc) in track_accs.iter_mut().enumerate() {
                    let (raw, clean) = cm.eval_track_raw_and_clean(ti, wt);
                    acc.vals.push(clean);
                    let ch = acc.bounds;
                    if !ch.wrap {
                        let over_hi = raw > ch.max + 1e-4;
                        let under_lo = raw < ch.min - 1e-4;
                        let at_hi = (raw - ch.default).abs() > 1e-4 && raw >= ch.max - 1e-4;
                        let at_lo = (raw - ch.default).abs() > 1e-4 && raw <= ch.min + 1e-4;
                        if over_hi || under_lo || at_hi || at_lo {
                            acc.sat_frames += 1;
                            acc.sat_t_min.get_or_insert(t);
                            acc.sat_t_max = Some(t);
                            if over_hi || at_hi {
                                acc.sat_side = "max";
                                acc.max_windup_excess =
                                    acc.max_windup_excess.max((raw - ch.max).max(0.0));
                            } else {
                                acc.sat_side = "min";
                                acc.max_windup_excess =
                                    acc.max_windup_excess.max((ch.min - raw).max(0.0));
                            }
                        }
                    }
                }
            }

            let (_tl, pose) = scene.eval_actor_pose_public(actor, &prop_map, t);
            let skel = WorldSkeleton::solve(&pose, props, scale);

            let in_place_yaw_delta = match (prev_root_pos, prev_root_yaw) {
                (Some(prp), Some(pry)) => {
                    let root_horiz =
                        Vec3::new(pose.root_pos.x - prp.x, 0.0, pose.root_pos.z - prp.z).length();
                    let dyaw = pose.root_yaw_rad - pry;
                    if root_horiz <= 1e-4 && dyaw.abs() > 1e-4 {
                        Some(dyaw)
                    } else {
                        None
                    }
                }
                _ => None,
            };

            let mut frame_clamped = false;
            for (is_left, target_opt, thigh_b, foot_b) in [
                (true, pose.foot_ik_l, BoneId::ThighL, BoneId::FootL),
                (false, pose.foot_ik_r, BoneId::ThighR, BoneId::FootR),
            ] {
                let prev_slot = if is_left {
                    &mut prev_l_planted
                } else {
                    &mut prev_r_planted
                };
                let prev_before = *prev_slot;
                let (pen, slide_opt, clamped, _) = crate::qa::step_foot_ik_kinematics(
                    &skel,
                    target_opt,
                    thigh_b,
                    foot_b,
                    ankle_h,
                    max_leg_reach * 1.03,
                    true,
                    prev_slot,
                );
                max_ground_pen = max_ground_pen.max(pen);
                if clamped {
                    frame_clamped = true;
                }
                if let Some(horiz) = slide_opt {
                    // Honest world-space drift measurement on every ground_locked foot (Prompt 23 M1).
                    let _ = (in_place_yaw_delta, prev_before);
                    max_drift = max_drift.max(horiz);
                }
            }
            prev_root_pos = Some(pose.root_pos);
            prev_root_yaw = Some(pose.root_yaw_rad);
            for (target_opt, uarm_b) in [
                (pose.hand_ik_l, BoneId::UpperArmL),
                (pose.hand_ik_r, BoneId::UpperArmR),
            ] {
                if let Some(hik) = target_opt {
                    if skel.bone_pos(uarm_b).distance(hik.world_pos) > max_arm_reach * 1.08 {
                        frame_clamped = true;
                    }
                }
            }
            if frame_clamped {
                total_clamp_frames += 1;
            }

            if let Some(prev_r) = prev_rots {
                for (gi, (_, bones)) in JOINT_GROUPS.iter().enumerate() {
                    for b in *bones {
                        let deg_s = prev_r[b.idx()]
                            .angle_between(skel.world_rot[b.idx()])
                            .to_degrees()
                            / dt.max(1e-4);
                        if deg_s.is_finite() {
                            joint_peaks[gi] = joint_peaks[gi].max(deg_s);
                        }
                    }
                }
            }
            prev_rots = Some(skel.world_rot);

            let inv_yaw = glam::Quat::from_rotation_y(-pose.root_yaw_rad);
            let anchors = [
                inv_yaw
                    * (skel.bone_pos(BoneId::Pelvis)
                        - Vec3::new(pose.root_pos.x, 0.0, pose.root_pos.z)),
                inv_yaw * (skel.bone_pos(BoneId::Head) - pose.root_pos),
                inv_yaw * (skel.bone_pos(BoneId::HandL) - pose.root_pos),
                inv_yaw * (skel.bone_pos(BoneId::HandR) - pose.root_pos),
                inv_yaw * (skel.bone_pos(BoneId::FootL) - pose.root_pos),
                inv_yaw * (skel.bone_pos(BoneId::FootR) - pose.root_pos),
            ];
            if first_anchors.is_none() {
                first_anchors = Some(anchors);
            }
            if let Some(prev) = prev_anchors {
                let d = anchors
                    .iter()
                    .zip(prev.iter())
                    .map(|(a, b)| a.distance(*b))
                    .fold(0.0f32, f32::max);
                step_deltas.push(d);
            }
            prev_anchors = Some(anchors);
        }

        // Loop seam jump boundary check (Jebakan #9)
        if cm_opt.is_some_and(|cm| cm.doc.looping) {
            if let (Some(a0), Some(a_end)) = (first_anchors, prev_anchors) {
                let loop_d = a0
                    .iter()
                    .zip(a_end.iter())
                    .map(|(a, b)| a.distance(*b))
                    .fold(0.0f32, f32::max);
                step_deltas.push(loop_d);
            }
        }

        let mut nonzero: Vec<f32> = step_deltas.iter().copied().filter(|&d| d > 0.002).collect();
        nonzero.sort_by(|a, b| a.total_cmp(b));
        if nonzero.len() >= 4 {
            let median = nonzero[nonzero.len() / 2].max(0.004);
            let ratio = *nonzero.last().unwrap_or(&median) / median;
            worst_seam = worst_seam.max(ratio);
        }

        for acc in track_accs {
            let n = acc.vals.len().max(1);
            let min_v = acc.vals.iter().copied().fold(f32::INFINITY, f32::min);
            let max_v = acc.vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let mean = acc.vals.iter().sum::<f32>() / n as f32;
            let variance = acc
                .vals
                .iter()
                .map(|v| (v - mean) * (v - mean))
                .sum::<f32>()
                / n as f32;
            let sat_pct = (acc.sat_frames as f32 / n as f32) * 100.0;
            let is_wrap = acc.bounds.wrap;

            let mut peak_rate = 0.0f32;
            let mut peak_accel = 0.0f32;
            let mut prev_v_rate: Option<f32> = None;
            for i in 1..acc.vals.len() {
                let dv = if is_wrap {
                    let mut d = (acc.vals[i] - acc.vals[i - 1]) % 360.0;
                    if d > 180.0 {
                        d -= 360.0;
                    } else if d < -180.0 {
                        d += 360.0;
                    }
                    d
                } else {
                    acc.vals[i] - acc.vals[i - 1]
                };
                let rate = dv / dt.max(1e-4);
                peak_rate = peak_rate.max(rate.abs());
                if let Some(pr) = prev_v_rate {
                    peak_accel = peak_accel.max(((rate - pr) / dt.max(1e-4)).abs());
                }
                prev_v_rate = Some(rate);
            }

            if sat_pct >= 10.0 {
                let lvl = if sat_pct >= 40.0 { 2 } else { 1 };
                status = worst(status, if lvl == 2 { "fail" } else { "warn" });
                let (t0, t1) = (acc.sat_t_min.unwrap_or(0.0), acc.sat_t_max.unwrap_or(dur));
                let width = (acc.bounds.max - acc.bounds.min).max(1e-3);
                let excess = acc.max_windup_excess.max(0.02 * width);
                let doc_pfx = if cm_inline {
                    format!("/actors/{ai}/inlineChannelMotion")
                } else {
                    String::new()
                };
                let tr_raw = cm_opt.and_then(|cm| cm.doc.tracks.get(acc.ti));
                let mut advice = String::new();
                if let Some(tr) = tr_raw {
                    if let Some((oi, osc)) = tr
                        .osc
                        .iter()
                        .enumerate()
                        .max_by(|a, b| a.1.amp.total_cmp(&b.1.amp))
                    {
                        let new_amp = r3((osc.amp - excess - 0.01).clamp(0.01, osc.amp * 0.85));
                        let path = format!("{doc_pfx}/tracks/{}/osc/{oi}/amp", acc.ti);
                        advice = format!("set osc[{oi}].amp={new_amp} (was {:.3})", osc.amp);
                        suggestions.push(FeedbackSuggestion {
                            code: "SATURATION_AMP".into(),
                            path: path.clone(),
                            message: format!(
                                "{} saturated {:.1}% ({}): {advice}",
                                acc.id, sat_pct, acc.sat_side
                            ),
                            candidates: vec![format!("{new_amp}")],
                            patch: Some(vec![Rfc6902Op {
                                op: "replace".into(),
                                path,
                                value: Some(json!(new_amp)),
                            }]),
                        });
                    } else if let Some(ref fl) = tr.follow {
                        let new_gain =
                            r3(fl.gain * (width / (width + excess * 2.0)).clamp(0.1, 0.85));
                        let path = format!("{doc_pfx}/tracks/{}/follow/gain", acc.ti);
                        advice = format!("set follow.gain={new_gain} (was {:.3})", fl.gain);
                        suggestions.push(FeedbackSuggestion {
                            code: "SATURATION_GAIN".into(),
                            path: path.clone(),
                            message: format!(
                                "{} saturated {:.1}% ({}): {advice}",
                                acc.id, sat_pct, acc.sat_side
                            ),
                            candidates: vec![format!("{new_gain}")],
                            patch: Some(vec![Rfc6902Op {
                                op: "replace".into(),
                                path,
                                value: Some(json!(new_gain)),
                            }]),
                        });
                    } else if let Some(ref ks) = tr.keys {
                        let mut ops = Vec::new();
                        for (ki, k) in ks.iter().enumerate() {
                            if k.v > acc.bounds.max || k.v < acc.bounds.min {
                                let clamped = r3(k.v.clamp(acc.bounds.min, acc.bounds.max));
                                ops.push(Rfc6902Op {
                                    op: "replace".into(),
                                    path: format!("{doc_pfx}/tracks/{}/keys/{ki}/1", acc.ti),
                                    value: Some(json!(clamped)),
                                });
                            }
                        }
                        if !ops.is_empty() {
                            advice = format!(
                                "clamp {} out-of-range key(s) to [{:.2}..={:.2}]",
                                ops.len(),
                                acc.bounds.min,
                                acc.bounds.max
                            );
                            suggestions.push(FeedbackSuggestion {
                                code: "SATURATION_KEY".into(),
                                path: ops[0].path.clone(),
                                message: format!(
                                    "{} saturated {:.1}% ({}): {advice}",
                                    acc.id, sat_pct, acc.sat_side
                                ),
                                candidates: vec![],
                                patch: Some(ops),
                            });
                        }
                    }
                }
                if advice.is_empty() {
                    let safe_amp = r3((width * 0.45).max(0.01));
                    advice = format!(
                        "limit peak excursion within [{:.2}..={:.2}] (max amp ~{safe_amp})",
                        acc.bounds.min, acc.bounds.max
                    );
                }
                ranked_issues.push((
                    lvl,
                    format!(
                        "{} saturated {:.1}% ({}) at t={:.2}..{:.2}s: {advice}",
                        acc.id, sat_pct, acc.sat_side, t0, t1
                    ),
                ));
            }

            if acc.is_rate && acc.max_windup_excess > 0.05 {
                let lvl = if sat_pct >= 40.0 { 2 } else { 1 };
                status = worst(status, if lvl == 2 { "fail" } else { "warn" });
                let width = (acc.bounds.max - acc.bounds.min).max(1e-3);
                let fac = ((width * 0.45) / (width * 0.5 + acc.max_windup_excess)).clamp(0.1, 0.85);
                let doc_pfx = if cm_inline {
                    format!("/actors/{ai}/inlineChannelMotion")
                } else {
                    String::new()
                };
                if let Some(tr) = cm_opt.and_then(|cm| cm.doc.tracks.get(acc.ti)) {
                    if let Some(ref rspec) = tr.rate {
                        let ops: Vec<Rfc6902Op> = rspec
                            .keys
                            .iter()
                            .enumerate()
                            .filter(|(_, k)| k.v.abs() > 1e-4)
                            .map(|(ki, k)| Rfc6902Op {
                                op: "replace".into(),
                                path: format!("{doc_pfx}/tracks/{}/rate/keys/{ki}/1", acc.ti),
                                value: Some(json!(r3(k.v * fac))),
                            })
                            .collect();
                        if !ops.is_empty() {
                            suggestions.push(FeedbackSuggestion {
                                code: "RATE_WINDUP".into(),
                                path: ops[0].path.clone(),
                                message: format!(
                                    "rate_windup {}: scale rate keys by {fac:.2}x",
                                    acc.id
                                ),
                                candidates: vec![],
                                patch: Some(ops),
                            });
                        }
                    }
                }
                ranked_issues.push((
                    lvl,
                    format!(
                        "rate_windup: {} exceeded bounds by {:.3} ({}): scale rate by {fac:.2}x",
                        acc.id, acc.max_windup_excess, acc.sat_side
                    ),
                ));
            }

            if acc.is_animated && variance <= 1e-6 {
                status = worst(status, "warn");
                ranked_issues.push((1, format!("dead_track: {} variance={:.6} (constant={:.3}): animate keys/osc/follow or remove", acc.id, variance, mean)));
            }

            all_channels.push(ChannelQaMetric {
                ch: acc.id,
                min: r3(min_v),
                max: r3(max_v),
                sat_pct: (sat_pct * 10.0).round() / 10.0,
                peak_rate: r3(peak_rate),
                peak_accel: r3(peak_accel),
            });
        }
    }

    if max_drift >= 0.025 {
        status = worst(status, "fail");
        ranked_issues.push((
            2,
            format!(
                "ik_foot_drift: ground_locked foot slid {:.1}mm/frame (>=25mm)",
                max_drift * 1000.0
            ),
        ));
    } else if max_drift >= 0.008 {
        status = worst(status, "warn");
        ranked_issues.push((
            1,
            format!(
                "ik_foot_drift: ground_locked foot slid {:.1}mm/frame (>=8mm)",
                max_drift * 1000.0
            ),
        ));
    }
    if max_ground_pen > 0.005 {
        status = worst(status, "fail");
        ranked_issues.push((
            2,
            format!(
                "ground_penetration: foot sank {:.1}mm (>5mm) below floor",
                max_ground_pen * 1000.0
            ),
        ));
    }
    if total_clamp_frames > (total_frames / 4).max(3) {
        status = worst(status, "fail");
        ranked_issues.push((
            2,
            format!(
                "ik_clamp: {} frames exceeded limb reach",
                total_clamp_frames
            ),
        ));
    } else if total_clamp_frames > 0 {
        status = worst(status, "warn");
        ranked_issues.push((
            1,
            format!(
                "ik_clamp: {} frames near max limb reach",
                total_clamp_frames
            ),
        ));
    }
    if worst_seam > 6.5 {
        status = worst(status, "warn");
        ranked_issues.push((
            1,
            format!(
                "seam_jump: pose velocity jump ratio {:.2}x (>6.5x median)",
                worst_seam
            ),
        ));
    }

    let mut joints: Vec<JointQaMetric> = JOINT_GROUPS
        .iter()
        .enumerate()
        .filter_map(|(gi, (name, _))| {
            let deg_s = joint_peaks[gi];
            if deg_s >= 1440.0 {
                status = worst(status, "fail");
                ranked_issues.push((
                    2,
                    format!(
                        "joint_ang_vel: {} peaked at {:.0} deg/s (>=1440 deg/s)",
                        name, deg_s
                    ),
                ));
            } else if deg_s >= 720.0 {
                status = worst(status, "warn");
                ranked_issues.push((
                    1,
                    format!(
                        "joint_ang_vel: {} peaked at {:.0} deg/s (>=720 deg/s)",
                        name, deg_s
                    ),
                ));
            }
            if deg_s >= 10.0 {
                Some(JointQaMetric {
                    group: (*name).to_string(),
                    peak_ang_vel_deg_s: (deg_s * 10.0).round() / 10.0,
                })
            } else {
                None
            }
        })
        .collect();
    joints.sort_by(|a, b| b.peak_ang_vel_deg_s.total_cmp(&a.peak_ang_vel_deg_s));
    joints.truncate(6);

    all_channels.sort_by(|a, b| {
        b.sat_pct
            .total_cmp(&a.sat_pct)
            .then_with(|| b.peak_rate.total_cmp(&a.peak_rate))
    });
    all_channels.truncate(12);

    ranked_issues.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let issues: Vec<String> = ranked_issues.into_iter().take(12).map(|(_, s)| s).collect();
    suggestions.truncate(6);

    ChannelQaReport {
        schema: "aetheria.channel_qa.v1".to_string(),
        status: status.to_string(),
        duration: r3(dur),
        fps,
        channels: all_channels,
        joints,
        feet: FootQaSummary {
            planted_drift_max_m: r4(max_drift),
            ground_pen_max_m: r4(max_ground_pen),
            clamp_frames: total_clamp_frames,
        },
        seam: SeamSummary {
            jump_ratio: (worst_seam * 100.0).round() / 100.0,
        },
        alias_risk,
        issues,
        suggestions,
    }
}
