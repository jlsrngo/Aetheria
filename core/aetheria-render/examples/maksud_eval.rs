//! Prompt 23 M0 Independent Assertion Evaluator (`maksud_eval.rs`).
//! Evaluates final WorldSkeleton poses directly from RigScene without relying on any recipe compiler.
//! Verifies that 3 hand-written dev scenes PASS and their counterexamples FAIL.

use aetheria_render::scene::RigScene;
use aetheria_render::schema::{PropSpec, RigFilmSpec};
use aetheria_render::skeleton::{BoneId, SkeletonPose, WorldSkeleton};
use glam::Vec3;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

struct Sample {
    t: f32,
    pose: SkeletonPose,
    skel: WorldSkeleton,
}

fn eval_idle_baseline_pose(
    actor: &aetheria_render::schema::ActorSpec,
    _props: aetheria_render::skeleton::RigProportions,
) -> SkeletonPose {
    let idle_spec: RigFilmSpec = serde_json::from_value(serde_json::json!({
        "actors": [{ "id": actor.id, "preset": actor.preset, "scale": actor.scale }],
        "timeline": [{ "t": [0.0, 1.0], "actor": actor.id, "base": "idle" }]
    }))
    .expect("idle baseline scene");
    let s = RigScene::new(idle_spec, None).expect("idle baseline scene");
    let pmap = HashMap::new();
    let (_, pose) = s.eval_actor_pose_public(&s.spec.actors[0], &pmap, 0.0);
    pose
}
fn parse_bone(name: &str) -> Result<BoneId, String> {
    match name {
        "Pelvis" => Ok(BoneId::Pelvis),
        "SpineLower" => Ok(BoneId::SpineLower),
        "SpineUpper" => Ok(BoneId::SpineUpper),
        "Neck" => Ok(BoneId::Neck),
        "Head" => Ok(BoneId::Head),
        "HandL" => Ok(BoneId::HandL),
        "HandR" => Ok(BoneId::HandR),
        "FootL" => Ok(BoneId::FootL),
        "FootR" => Ok(BoneId::FootR),
        other => Err(format!("Unknown assertion bone '{other}'")),
    }
}

fn sample_scene(spec: RigFilmSpec, fps: f32) -> Result<(RigScene, Vec<Sample>), String> {
    spec.validate()?;
    let scene = RigScene::new(spec, None)?;
    let actor = scene.spec.actors.first().ok_or("No actor")?;
    let props = scene.actor_props(actor);
    let pmap: HashMap<String, &PropSpec> = scene
        .spec
        .stage
        .props
        .iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let dur = scene.spec.duration_sec().max(0.2);
    let n = (dur * fps).round().max(2.0) as usize;
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = (i as f32 / fps).min(dur);
        let (_, pose) = scene.eval_actor_pose_public(actor, &pmap, t);
        let skel = WorldSkeleton::solve(&pose, props, actor.scale);
        out.push(Sample { t, pose, skel });
    }
    Ok((scene, out))
}

fn eval_assertion(
    scene: &RigScene,
    samples: &[Sample],
    fps: f32,
    kind: &str,
    params: &Value,
) -> Result<(), String> {
    let dt = 1.0 / fps;
    let dur = scene.spec.duration_sec();
    match kind {
        "wristAbove" => {
            let side = params["side"].as_str().unwrap_or("right");
            let bone = if side == "left" {
                BoneId::HandL
            } else {
                BoneId::HandR
            };
            let ref_bone = match params["ref"].as_str().unwrap_or("head") {
                "shoulder" => {
                    if side == "left" {
                        BoneId::UpperArmL
                    } else {
                        BoneId::UpperArmR
                    }
                }
                "chest" => BoneId::SpineUpper,
                _ => BoneId::Head,
            };
            let margin = params["marginM"].as_f64().unwrap_or(0.0) as f32;
            let for_sec = params["forSec"].as_f64().unwrap_or(0.5) as f32;
            let total_ok = samples
                .iter()
                .filter(|s| s.skel.bone_pos(bone).y >= s.skel.bone_pos(ref_bone).y + margin)
                .count() as f32
                * dt;
            if total_ok + 1e-4 < for_sec {
                return Err(format!(
                    "wristAbove({side}): held {total_ok:.2}s < {for_sec:.2}s"
                ));
            }
            Ok(())
        }
        "oscillates" => {
            let bone = parse_bone(params["bone"].as_str().unwrap_or("HandR"))?;
            let axis = params["axis"].as_str().unwrap_or("x");
            let hz_min = params["hzMin"].as_f64().unwrap_or(0.5) as f32;
            let hz_max = params["hzMax"].as_f64().unwrap_or(4.0) as f32;
            let min_amp = params["minAmpM"].as_f64().unwrap_or(0.03) as f32;

            let vals: Vec<f32> = samples
                .iter()
                .map(|s| {
                    let root_ref = if bone == BoneId::Pelvis {
                        Vec3::new(s.pose.root_pos.x, 0.0, s.pose.root_pos.z)
                    } else {
                        s.pose.root_pos
                    };
                    let v = s.skel.bone_pos(bone) - root_ref;
                    match axis {
                        "y" => v.y,
                        "z" => v.z,
                        _ => v.x,
                    }
                })
                .collect();
            // Detect velocity sign reversals (local extrema) in active motion frames
            let vels: Vec<f32> = vals.windows(2).map(|w| (w[1] - w[0]) * fps).collect();
            let v_thresh = min_amp * hz_min * 0.5;
            let mut peaks: Vec<(usize, f32)> = Vec::new();
            for i in 1..vels.len() {
                if (vels[i - 1] > v_thresh && vels[i] <= 0.0)
                    || (vels[i - 1] < -v_thresh && vels[i] >= 0.0)
                {
                    peaks.push((i, vals[i]));
                }
            }
            if peaks.len() < 3 {
                return Err(format!(
                    "oscillates({bone:?}.{axis}): only {} turning points (need >=3)",
                    peaks.len()
                ));
            }
            let min_p = peaks.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
            let max_p = peaks.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
            let amp = (max_p - min_p) * 0.5;
            if amp < min_amp {
                return Err(format!(
                    "oscillates({bone:?}.{axis}): amp={amp:.4}m < {min_amp:.4}m"
                ));
            }
            let span_sec = ((peaks.last().unwrap().0 - peaks[0].0) as f32) * dt;
            let half_cycles = (peaks.len() - 1) as f32;
            let est_hz = (half_cycles * 0.5) / span_sec.max(dt);
            if est_hz < hz_min * 0.7 || est_hz > hz_max * 1.3 {
                return Err(format!(
                    "oscillates({bone:?}.{axis}): est_hz={est_hz:.2} outside [{hz_min}, {hz_max}]"
                ));
            }
            Ok(())
        }
        "faces" => {
            let tid = params["target"].as_str().unwrap_or("");
            let tol = params["tolDeg"].as_f64().unwrap_or(18.0) as f32;
            let win = params["window"].as_array();
            let (t0, t1) = if let Some(arr) = win {
                (
                    arr.first().and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    arr.get(1).and_then(Value::as_f64).unwrap_or(dur as f64) as f32,
                )
            } else if let Some(s) = params["window"].as_str() {
                let parts: Vec<f32> = s
                    .split_whitespace()
                    .filter_map(|p| p.parse().ok())
                    .collect();
                (
                    parts.first().copied().unwrap_or(0.0),
                    parts.get(1).copied().unwrap_or(dur),
                )
            } else {
                (0.0, dur)
            };

            let prop_pos = scene
                .spec
                .stage
                .props
                .iter()
                .find(|p| p.id == tid)
                .map(|p| Vec3::from(p.pos));
            let actor_pos = scene
                .spec
                .actors
                .iter()
                .find(|a| a.id == tid)
                .map(|a| Vec3::from(a.start_pos));
            let tgt_pos = prop_pos
                .or(actor_pos)
                .ok_or_else(|| format!("target '{tid}' not found"))?;
            let sub: Vec<&Sample> = samples.iter().filter(|s| s.t >= t0 && s.t <= t1).collect();
            if sub.is_empty() {
                return Err("faces: empty window".into());
            }
            let mut max_err = 0.0f32;
            for s in sub {
                let hp = s.skel.bone_pos(BoneId::Head);
                let dir = Vec3::new(tgt_pos.x - hp.x, 0.0, tgt_pos.z - hp.z).normalize_or_zero();
                let head_fwd = s.skel.bone_rot(BoneId::Head) * Vec3::Z;
                let hf = Vec3::new(head_fwd.x, 0.0, head_fwd.z).normalize_or_zero();
                let ang = hf.dot(dir).clamp(-1.0, 1.0).acos().to_degrees();
                max_err = max_err.max(ang);
            }
            if max_err > tol {
                return Err(format!(
                    "faces({tid}): max_angle={max_err:.1}deg > {tol:.1}deg"
                ));
            }
            Ok(())
        }
        "reaches" => {
            let tid = params["target"].as_str().unwrap_or("");
            let side = params["side"].as_str().unwrap_or("right");
            let tol = params["tolM"].as_f64().unwrap_or(0.15) as f32;
            let at_sec = params["atSec"].as_f64().unwrap_or(dur as f64 * 0.5) as f32;
            let prop = scene
                .spec
                .stage
                .props
                .iter()
                .find(|p| p.id == tid)
                .ok_or("prop missing")?;
            let goal = Vec3::from(prop.pos) + Vec3::new(0.0, prop.seat_height.unwrap_or(0.0), 0.0);
            let s = samples
                .iter()
                .min_by(|a, b| (a.t - at_sec).abs().total_cmp(&(b.t - at_sec).abs()))
                .unwrap();
            let hand = if side == "left" {
                BoneId::HandL
            } else {
                BoneId::HandR
            };
            let dist = s.skel.bone_pos(hand).distance(goal);
            if dist > tol {
                return Err(format!(
                    "reaches({tid}, {side}): dist={dist:.3}m > {tol:.3}m"
                ));
            }
            if let Some(min_sep) = params["minHandSepM"].as_f64() {
                if let (Some(hl), Some(hr)) = (s.pose.hand_ik_l, s.pose.hand_ik_r) {
                    let sep = hl.world_pos.distance(hr.world_pos);
                    if sep < min_sep as f32 {
                        return Err(format!("reaches: both hands sent to same point (sep={sep:.4}m < {min_sep:.4}m)"));
                    }
                }
            }
            Ok(())
        }
        "returnsToRest" => {
            let tol = params["tolDeg"].as_f64().unwrap_or(10.0) as f32;
            let first = samples.first().ok_or("empty")?;
            let last = samples.last().ok_or("empty")?;
            let actor = &scene.spec.actors[0];
            let idle_rest = eval_idle_baseline_pose(actor, scene.actor_props(actor));
            let dist_to = |ref_pose: &SkeletonPose| -> f32 {
                [
                    BoneId::Head,
                    BoneId::UpperArmL,
                    BoneId::UpperArmR,
                    BoneId::ForeArmL,
                    BoneId::ForeArmR,
                ]
                .iter()
                .map(|b| {
                    last.pose.local_rot[b.idx()]
                        .angle_between(ref_pose.local_rot[b.idx()])
                        .to_degrees()
                })
                .fold(0.0f32, f32::max)
            };
            let max_deg = dist_to(&idle_rest).min(dist_to(&first.pose));
            if max_deg > tol {
                return Err(format!(
                    "returnsToRest: end joint offset {max_deg:.1}deg > {tol:.1}deg"
                ));
            }
            Ok(())
        }
        "activeWindow" => {
            let s_min = params["startMin"].as_f64().unwrap_or(0.0) as f32;
            let e_max = params["endMax"].as_f64().unwrap_or(dur as f64) as f32;
            let active: Vec<f32> = samples
                .windows(2)
                .filter(|w| {
                    w[0].skel
                        .bone_pos(BoneId::Head)
                        .distance(w[1].skel.bone_pos(BoneId::Head))
                        > 0.002
                })
                .map(|w| w[1].t)
                .collect();
            if active.is_empty() {
                return Err("activeWindow: no motion detected".into());
            }
            let first = active[0];
            let last = *active.last().unwrap();
            if first < s_min - 0.15 || last > e_max + 0.15 {
                return Err(format!(
                    "activeWindow: [{first:.2}, {last:.2}] outside [{s_min:.2}, {e_max:.2}]"
                ));
            }
            Ok(())
        }
        "feetPlanted" => {
            let max_allowed = params["maxDriftM"].as_f64().unwrap_or(0.003) as f32;
            let (mut prev_l, mut prev_r): (Option<Vec3>, Option<Vec3>) = (None, None);
            let mut max_drift = 0.0f32;
            for s in samples {
                for (tgt, fb, slot) in [
                    (s.pose.foot_ik_l, BoneId::FootL, &mut prev_l),
                    (s.pose.foot_ik_r, BoneId::FootR, &mut prev_r),
                ] {
                    let cur = s.skel.bone_pos(fb);
                    if tgt.is_some_and(|ik| ik.ground_locked) {
                        if let Some(prev) = *slot {
                            max_drift = max_drift
                                .max(Vec3::new(cur.x - prev.x, 0.0, cur.z - prev.z).length());
                        }
                        *slot = Some(cur);
                    } else {
                        *slot = None;
                    }
                }
            }
            if max_drift > max_allowed {
                return Err(format!(
                    "feetPlanted: drift={max_drift:.4}m > {max_allowed:.4}m"
                ));
            }
            Ok(())
        }
        "travels" => {
            let min_m = params["minM"].as_f64().unwrap_or(0.5) as f32;
            let max_m = params["maxM"].as_f64().unwrap_or(10.0) as f32;
            let dist = samples
                .first()
                .unwrap()
                .pose
                .root_pos
                .distance(samples.last().unwrap().pose.root_pos);
            if dist < min_m || dist > max_m {
                return Err(format!("travels: {dist:.3}m outside [{min_m}, {max_m}]"));
            }
            Ok(())
        }
        "yawChange" => {
            let min_d = params["minDeg"].as_f64().unwrap_or(45.0) as f32;
            let max_d = params["maxDeg"].as_f64().unwrap_or(380.0) as f32;
            let mut total_rad = 0.0f32;
            for w in samples.windows(2) {
                let mut d =
                    (w[1].pose.root_yaw_rad - w[0].pose.root_yaw_rad) % std::f32::consts::TAU;
                if d > std::f32::consts::PI {
                    d -= std::f32::consts::TAU;
                }
                if d < -std::f32::consts::PI {
                    d += std::f32::consts::TAU;
                }
                total_rad += d;
            }
            let abs_deg = total_rad.to_degrees().abs();
            if abs_deg < min_d || abs_deg > max_d {
                return Err(format!(
                    "yawChange: {abs_deg:.1}deg outside [{min_d}, {max_d}]"
                ));
            }
            Ok(())
        }
        "peakAngVel" => {
            let max_rads = params["maxRadS"].as_f64().unwrap_or(14.0) as f32;
            let mut peak = 0.0f32;
            for w in samples.windows(2) {
                for b in BoneId::ALL {
                    let vel = w[0].pose.local_rot[b.idx()]
                        .angle_between(w[1].pose.local_rot[b.idx()])
                        / dt;
                    peak = peak.max(vel);
                }
            }
            if peak > max_rads {
                return Err(format!("peakAngVel: {peak:.2}rad/s > {max_rads:.2}rad/s"));
            }
            Ok(())
        }
        "order" => {
            let first_tag = params["first"].as_str().unwrap_or("");
            let second_tag = params["second"].as_str().unwrap_or("");
            let find_first_t = |tag: &str| -> Option<f32> {
                if tag.starts_with("faces(") {
                    let tid = tag.trim_start_matches("faces(").trim_end_matches(')');
                    let p = scene
                        .spec
                        .stage
                        .props
                        .iter()
                        .find(|p| p.id == tid)
                        .map(|p| Vec3::from(p.pos))?;
                    samples
                        .iter()
                        .find(|s| {
                            let hp = s.skel.bone_pos(BoneId::Head);
                            let dir = Vec3::new(p.x - hp.x, 0.0, p.z - hp.z).normalize_or_zero();
                            let hf = s.skel.bone_rot(BoneId::Head) * Vec3::Z;
                            Vec3::new(hf.x, 0.0, hf.z)
                                .normalize_or_zero()
                                .dot(dir)
                                .clamp(-1.0, 1.0)
                                .acos()
                                .to_degrees()
                                <= 18.0
                        })
                        .map(|s| s.t)
                } else if tag.starts_with("reaches(") {
                    let inside = tag.trim_start_matches("reaches(").trim_end_matches(')');
                    let parts: Vec<&str> = inside.split(',').collect();
                    let prop = scene
                        .spec
                        .stage
                        .props
                        .iter()
                        .find(|p| p.id == parts[0].trim())?;
                    let goal =
                        Vec3::from(prop.pos) + Vec3::new(0.0, prop.seat_height.unwrap_or(0.0), 0.0);
                    let hand = if parts.get(1).is_some_and(|s| s.trim() == "left") {
                        BoneId::HandL
                    } else {
                        BoneId::HandR
                    };
                    samples
                        .iter()
                        .find(|s| s.skel.bone_pos(hand).distance(goal) <= 0.16)
                        .map(|s| s.t)
                } else if tag.starts_with("travels") {
                    let p0 = samples[0].pose.root_pos;
                    samples
                        .iter()
                        .find(|s| s.pose.root_pos.distance(p0) >= 0.25)
                        .map(|s| s.t)
                } else if tag.starts_with("wristAbove(") {
                    let hand = if tag.contains("left") {
                        BoneId::HandL
                    } else {
                        BoneId::HandR
                    };
                    samples
                        .iter()
                        .find(|s| s.skel.bone_pos(hand).y >= s.skel.bone_pos(BoneId::Head).y)
                        .map(|s| s.t)
                } else {
                    None
                }
            };
            let t1 = find_first_t(first_tag)
                .ok_or_else(|| format!("order: '{first_tag}' never achieved"))?;
            let t2 = find_first_t(second_tag)
                .ok_or_else(|| format!("order: '{second_tag}' never achieved"))?;
            if t1 >= t2 {
                return Err(format!(
                    "order: '{first_tag}' ({t1:.2}s) not strictly before '{second_tag}' ({t2:.2}s)"
                ));
            }
            Ok(())
        }
        other => Err(format!("Unsupported assertion '{other}'")),
    }
}

fn check_case(suite_dir: &Path, name: &str, scene_file: &str, expect_pass: bool) -> bool {
    let brief_val: Value = serde_json::from_str(
        &std::fs::read_to_string(suite_dir.join(format!("{name}.json"))).unwrap(),
    )
    .unwrap();
    let spec: RigFilmSpec =
        serde_json::from_str(&std::fs::read_to_string(suite_dir.join(scene_file)).unwrap())
            .unwrap();
    let (scene, samples) = sample_scene(spec, 30.0).unwrap();
    let mut errs = Vec::new();
    for item in brief_val["assert"].as_array().unwrap() {
        let arr = item.as_array().unwrap();
        let kind = arr[0].as_str().unwrap();
        if let Err(e) = eval_assertion(&scene, &samples, 30.0, kind, &arr[1]) {
            errs.push(e);
        }
    }
    let passed = errs.is_empty();
    println!("EVAL [{scene_file}] -> passed={passed} (expected={expect_pass}) errs={errs:?}");
    passed == expect_pass
}

fn eval_scene_against_brief(brief_val: &Value, spec: RigFilmSpec) -> Result<(), Vec<String>> {
    let (scene, samples) = sample_scene(spec, 30.0).map_err(|e| vec![e])?;
    let mut errs = Vec::new();
    for item in brief_val["assert"].as_array().unwrap() {
        let arr = item.as_array().unwrap();
        let kind = arr[0].as_str().unwrap();
        if let Err(e) = eval_assertion(&scene, &samples, 30.0, kind, &arr[1]) {
            errs.push(e);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

fn build_dev_timeline(id: &str) -> Value {
    match id {
        "dev-001" => {
            serde_json::json!([{ "t": [0.0, 2.2], "actor": "hero", "intent": [{ "recipe": "wave", "params": { "side": "right", "intensity": 0.65 } }] }])
        }
        "dev-002" => {
            serde_json::json!([{ "t": [0.0, 2.5], "actor": "hero", "intent": [{ "recipe": "wave", "params": { "side": "left", "intensity": 0.9 } }] }])
        }
        "dev-003" => {
            serde_json::json!([{ "t": [0.0, 1.8], "actor": "hero", "intent": [{ "recipe": "cheer", "params": { "intensity": 0.8 } }] }])
        }
        "dev-004" => {
            serde_json::json!([{ "t": [0.0, 1.8], "actor": "hero", "intent": [{ "recipe": "nod", "params": { "intensity": 0.75 } }] }])
        }
        "dev-005" => {
            serde_json::json!([{ "t": [0.0, 1.6], "actor": "hero", "intent": [{ "recipe": "shake_head", "params": { "intensity": 0.75 } }] }])
        }
        "dev-006" => serde_json::json!([
            { "t": [0.0, 1.0], "actor": "hero", "base": "idle" },
            { "t": [1.0, 2.5], "actor": "hero", "base": "idle", "focusTarget": "box" },
            { "t": [2.5, 3.0], "actor": "hero", "base": "idle" }
        ]),
        "dev-007" => {
            serde_json::json!([{ "t": [0.0, 3.0], "actor": "hero", "base": "idle", "focusTarget": "partner" }])
        }
        "dev-008" => serde_json::json!([
            { "t": [0.0, 2.2], "actor": "hero", "base": "idle", "reachProp": "box", "reachHand": "right" },
            { "t": [2.2, 3.0], "actor": "hero", "base": "idle" }
        ]),
        "dev-009" => {
            serde_json::json!([{ "t": [0.0, 2.2], "actor": "hero", "base": "idle", "reachProp": "box", "reachHand": "both" }])
        }
        "dev-010" => {
            serde_json::json!([{ "t": [0.0, 2.4], "actor": "hero", "base": "idle", "focusTarget": "box", "reachProp": "box", "reachHand": "right", "intent": [{ "recipe": "crouch_duck", "params": { "depth": 0.78 } }] }])
        }
        "dev-011" => {
            serde_json::json!([{ "t": [0.0, 1.6], "actor": "hero", "base": "idle", "yawTo": 180.0 }])
        }
        "dev-012" => serde_json::json!([
            { "t": [0.0, 1.5], "actor": "hero", "base": "walk", "moveTo": [0.0, 0.0, 1.2] },
            { "t": [1.5, 2.8], "actor": "hero", "base": "idle", "yawTo": 90.0 }
        ]),
        "dev-013" => {
            serde_json::json!([{ "t": [0.0, 2.0], "actor": "hero", "intent": [{ "recipe": "turn_spin" }] }])
        }
        "dev-014" => {
            serde_json::json!([{ "t": [0.0, 1.8], "actor": "hero", "intent": [{ "recipe": "jump_hop", "params": { "height": 0.5 } }] }])
        }
        "dev-015" => {
            serde_json::json!([{ "t": [0.0, 2.0], "actor": "hero", "intent": [{ "recipe": "crouch_duck", "params": { "depth": 0.85 } }] }])
        }
        "dev-016" => {
            serde_json::json!([{ "t": [0.0, 2.0], "actor": "hero", "intent": [{ "recipe": "happy_bounce", "params": { "side": "left", "intensity": 0.8 } }] }])
        }
        "dev-017" => serde_json::json!([
            { "t": [0.0, 0.45], "actor": "hero", "base": "idle" },
            { "t": [0.45, 2.25], "actor": "hero", "intent": [{ "recipe": "shrug", "params": { "intensity": 0.75 } }] },
            { "t": [2.25, 2.8], "actor": "hero", "base": "idle" }
        ]),
        "dev-018" => {
            serde_json::json!([{ "t": [0.0, 1.8], "actor": "hero", "intent": [{ "recipe": "surprised", "params": { "intensity": 0.8 } }] }])
        }
        "dev-019" => serde_json::json!([
            { "t": [0.0, 1.4], "actor": "hero", "base": "idle", "focusTarget": "box" },
            { "t": [1.4, 3.2], "actor": "hero", "base": "idle", "focusTarget": "box", "reachProp": "box", "reachHand": "right", "intent": [{ "recipe": "crouch_duck", "params": { "depth": 0.78 } }] }
        ]),
        "dev-020" => serde_json::json!([
            { "t": [0.0, 1.5], "actor": "hero", "base": "walk", "moveTo": [0.0, 0.0, 1.1] },
            { "t": [1.5, 3.5], "actor": "hero", "intent": [{ "recipe": "wave", "params": { "side": "right", "intensity": 0.9 } }] }
        ]),
        _ => serde_json::json!([]),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 4 && args[1] == "--eval" {
        let brief_str = std::fs::read_to_string(&args[2]).expect("read brief");
        let spec_str = std::fs::read_to_string(&args[3]).expect("read spec");
        let brief_val: Value = serde_json::from_str(&brief_str).expect("parse brief");
        match serde_json::from_str::<RigFilmSpec>(&spec_str) {
            Ok(spec) => match eval_scene_against_brief(&brief_val, spec) {
                Ok(()) => {
                    println!("{}", serde_json::json!({ "ok": true, "errors": [] }));
                    std::process::exit(0);
                }
                Err(errs) => {
                    println!("{}", serde_json::json!({ "ok": false, "errors": errs }));
                    std::process::exit(1);
                }
            },
            Err(e) => {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "errors": [format!("[PERIKSA] JSON parse: {e}")] })
                );
                std::process::exit(1);
            }
        }
    }

    let suite_dir = Path::new("docs/architecture/gerak/qa/maksud_suite");
    let ok = [
        check_case(suite_dir, "dev-001", "dev-001.handwritten.json", true),
        check_case(suite_dir, "dev-001", "dev-001.counter.json", false),
        check_case(suite_dir, "dev-006", "dev-006.handwritten.json", true),
        check_case(suite_dir, "dev-006", "dev-006.counter.json", false),
        check_case(suite_dir, "dev-008", "dev-008.handwritten.json", true),
        check_case(suite_dir, "dev-008", "dev-008.counter.json", false),
        check_case(suite_dir, "dev-009", "dev-009.handwritten.json", true),
        check_case(suite_dir, "dev-009", "dev-009.counter.json", false),
    ];
    assert!(
        ok.iter().all(|&b| b),
        "One or more evaluator M0 sanity checks mismatched expectations!"
    );

    let mut dev_passed = 0usize;
    let mut counter_rejected = 0usize;
    let mut max_intent_bytes = 0usize;
    let mut max_beat_bytes = 0usize;
    for i in 1..=20 {
        let id = format!("dev-{i:03}");
        let mut brief_val: Value = serde_json::from_str(
            &std::fs::read_to_string(suite_dir.join(format!("{id}.json"))).unwrap(),
        )
        .unwrap();
        let tl = build_dev_timeline(&id);
        for b in tl.as_array().unwrap() {
            max_beat_bytes = max_beat_bytes.max(b.to_string().len());
            if let Some(int_v) = b.get("intent") {
                max_intent_bytes = max_intent_bytes.max(int_v.to_string().len());
            }
        }
        brief_val["scene"]["timeline"] = tl;
        let spec: RigFilmSpec = serde_json::from_value(brief_val["scene"].clone()).unwrap();
        match eval_scene_against_brief(&brief_val, spec) {
            Ok(()) => {
                dev_passed += 1;
                println!("DEV_PASS [{id}]");
            }
            Err(errs) => println!("DEV_FAIL [{id}] -> {errs:?}"),
        }

        let counter_path = suite_dir.join(format!("{id}.counter.json"));
        let counter_spec: RigFilmSpec =
            serde_json::from_str(&std::fs::read_to_string(&counter_path).unwrap()).unwrap();
        match eval_scene_against_brief(&brief_val, counter_spec) {
            Ok(()) => println!("COUNTER_UNEXPECTED_PASS [{id}]"),
            Err(_) => counter_rejected += 1,
        }
    }
    println!("MAKSUD_DEV_SUITE_REPORT: dev_passed={dev_passed}/20, counter_rejected={counter_rejected}/20, max_intent_bytes={max_intent_bytes}, max_beat_bytes={max_beat_bytes}");
    assert_eq!(dev_passed, 20, "All 20 dev briefs must pass");
    assert_eq!(counter_rejected, 20, "All 20 counterexamples must FAIL");
    assert!(
        max_intent_bytes <= 300 && max_beat_bytes <= 1024,
        "H7 size budget exceeded"
    );
}
