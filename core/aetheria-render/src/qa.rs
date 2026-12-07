//! Quantitative Rig Motion QA Verifier & Contact-Travel Review Sheet generator
//! (adapted from Agent Sprite Forge `rig_animate.py` & `sheet_qc.py` into pure Rust).
//!
//! Gives both users and LLM agents objective, frame-accurate biomechanical metrics before
//! committing to a full MP4 render:
//! - `ikFootDriftMaxM`: world-space horizontal slide of ground-locked planted feet (0 mm = zero slip)
//! - `ikClampFrames`: frames where a foot/hand IK target exceeds limb reach
//! - `groundPenetrationMaxM`: max depth any ankle sinks below `ankle_height`
//! - `seamJumpRatio`: worst inter-frame root/joint jump relative to median step (catches snaps)
//! - `contralateralWalkOk`: verifies real opposite arm-leg swing during locomotion

use crate::renderer::RigRenderer;
use crate::scene::RigScene;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActorQaMetrics {
    pub actor_id: String,
    pub status: String,
    pub sampled_frames: usize,
    pub planted_foot_frames: usize,
    pub ik_foot_drift_max_m: f32,
    pub ik_clamp_frames: usize,
    pub ground_penetration_max_m: f32,
    pub seam_jump_ratio: f32,
    pub contralateral_walk_ok: bool,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigQaReport {
    pub schema: String,
    pub status: String,
    pub duration_sec: f32,
    pub sample_fps: u32,
    pub total_frames: usize,
    pub actors: Vec<ActorQaMetrics>,
}

fn severity(status: &str) -> u8 {
    match status {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    }
}

fn worst_status<'a>(a: &'a str, b: &'a str) -> &'a str {
    if severity(b) > severity(a) {
        b
    } else {
        a
    }
}

/// Evaluates one leg's ground penetration, IK reach clamp, and planted horizontal foot slide.
pub(crate) fn step_foot_ik_kinematics(
    skel: &WorldSkeleton,
    target_opt: Option<crate::skeleton::FootIkTarget>,
    thigh_b: BoneId,
    foot_b: BoneId,
    ankle_h: f32,
    reach_limit: f32,
    include_target_y: bool,
    prev_planted: &mut Option<Vec3>,
) -> (f32, Option<f32>, bool, bool) {
    let foot_pos = skel.bone_pos(foot_b);
    let mut pen = (ankle_h - foot_pos.y).max(0.0);
    let mut clamped = false;
    let mut slide = None;
    let mut locked = false;
    if let Some(ik_t) = target_opt {
        if include_target_y {
            pen = pen.max((ankle_h - ik_t.world_pos.y).max(0.0));
        }
        if skel.bone_pos(thigh_b).distance(ik_t.world_pos) > reach_limit {
            clamped = true;
        }
        if ik_t.ground_locked {
            locked = true;
            slide = prev_planted
                .map(|prev| Vec3::new(foot_pos.x - prev.x, 0.0, foot_pos.z - prev.z).length());
            *prev_planted = Some(foot_pos);
        } else {
            *prev_planted = None;
        }
    } else {
        *prev_planted = None;
    }
    (pen, slide, clamped, locked)
}

/// Evaluates biomechanical motion quality across the entire film (pure CPU kinematics, fast).
pub fn evaluate_rig_motion_qa(scene: &RigScene, sample_fps: Option<u32>) -> RigQaReport {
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

    let mut actor_reports = Vec::with_capacity(scene.spec.actors.len());
    let mut overall = "pass";

    for actor in &scene.spec.actors {
        let scale = actor.scale.max(0.2);
        let props = scene.actor_props(actor);
        let max_leg_reach = (props.thigh_len + props.shin_len) * scale;
        let max_arm_reach = (props.upper_arm_len + props.fore_arm_len) * scale;
        let ankle_h = props.ankle_height * scale;

        let mut planted_count = 0usize;
        let mut max_drift = 0.0f32;
        let mut clamp_frames = 0usize;
        let mut non_finite_frames = 0usize;
        let mut max_ground_pen = 0.0f32;
        let mut prev_l_planted: Option<Vec3> = None;
        let mut prev_r_planted: Option<Vec3> = None;
        let mut prev_joints: Option<[Vec3; 5]> = None;
        let mut step_deltas: Vec<f32> = Vec::with_capacity(total_frames);
        let mut walk_contra_samples = 0usize;
        let mut walk_contra_bad = 0usize;

        for f in 0..total_frames {
            let t = f as f32 * dt;
            let (tl, pose) = scene.eval_actor_pose_public(actor, &prop_map, t);
            let skel = WorldSkeleton::solve(&pose, props, scale);

            let check_bones = [
                BoneId::Pelvis,
                BoneId::Head,
                BoneId::ThighL,
                BoneId::ShinL,
                BoneId::FootL,
                BoneId::ThighR,
                BoneId::ShinR,
                BoneId::FootR,
                BoneId::HandL,
                BoneId::HandR,
            ];
            if check_bones.iter().any(|&b| !skel.bone_pos(b).is_finite()) {
                non_finite_frames += 1;
            }

            let mut frame_clamped = false;

            // Check Left & Right Foot IK drift, reach clamp, and ground penetration
            let is_steady_locomotion = (tl.base_action.eq_ignore_ascii_case("walk")
                || tl.base_action.eq_ignore_ascii_case("run")
                || tl.base_action.eq_ignore_ascii_case("sneak"))
                && tl.local_t > 0.30;
            for (is_left, target_opt, thigh_b, foot_b) in [
                (true, pose.foot_ik_l, BoneId::ThighL, BoneId::FootL),
                (false, pose.foot_ik_r, BoneId::ThighR, BoneId::FootR),
            ] {
                let prev_slot = if is_left {
                    &mut prev_l_planted
                } else {
                    &mut prev_r_planted
                };
                let (pen, slide_opt, clamped, locked) = step_foot_ik_kinematics(
                    &skel,
                    target_opt,
                    thigh_b,
                    foot_b,
                    ankle_h,
                    max_leg_reach * 1.03,
                    false,
                    prev_slot,
                );
                max_ground_pen = max_ground_pen.max(pen);
                if clamped {
                    frame_clamped = true;
                }
                if locked {
                    planted_count += 1;
                    if is_steady_locomotion {
                        if let Some(horiz) = slide_opt {
                            max_drift = max_drift.max(horiz);
                        }
                    }
                }
            }

            // Check optional Hand IK reach clamp
            for (target_opt, uarm_b) in [
                (pose.hand_ik_l, BoneId::UpperArmL),
                (pose.hand_ik_r, BoneId::UpperArmR),
            ] {
                if let Some(hik) = target_opt {
                    let sh = skel.bone_pos(uarm_b);
                    if sh.distance(hik.world_pos) > max_arm_reach * 1.08 {
                        frame_clamped = true;
                    }
                }
            }
            if frame_clamped {
                clamp_frames += 1;
            }

            // Contra-lateral arm-leg check during steady locomotion (skip when upper gesture, arm overlay, or hand IK owns arms)
            let arms_overridden = pose.hand_ik_l.is_some()
                || pose.hand_ik_r.is_some()
                || scene.actor_channel_motion(actor).is_some_and(|cm| {
                    cm.is_overlay()
                        && cm
                            .doc
                            .tracks
                            .iter()
                            .any(|tr| tr.ch.starts_with("armL.") || tr.ch.starts_with("armR."))
                });
            if (tl.base_action.eq_ignore_ascii_case("walk")
                || tl.base_action.eq_ignore_ascii_case("run"))
                && tl.upper_action.is_none()
                && !arms_overridden
                && tl.local_t > 0.30
            {
                let fwd = (skel.bone_rot(BoneId::Root) * Vec3::Z).normalize();
                let foot_diff =
                    (skel.bone_pos(BoneId::FootL) - skel.bone_pos(BoneId::FootR)).dot(fwd);
                let hand_diff =
                    (skel.bone_pos(BoneId::HandR) - skel.bone_pos(BoneId::HandL)).dot(fwd);
                if foot_diff.abs() > 0.16 * scale {
                    walk_contra_samples += 1;
                    if foot_diff * hand_diff < -0.02 {
                        walk_contra_bad += 1;
                    }
                }
            }

            // Inter-frame pose continuity check (max of individual anchor joints catches single-foot jitter!)
            let cur_joints = [
                skel.bone_pos(BoneId::Pelvis) - pose.root_pos,
                skel.bone_pos(BoneId::HandL) - pose.root_pos,
                skel.bone_pos(BoneId::HandR) - pose.root_pos,
                skel.bone_pos(BoneId::FootL) - pose.root_pos,
                skel.bone_pos(BoneId::FootR) - pose.root_pos,
            ];
            if let Some(prev) = prev_joints {
                let d: f32 = cur_joints
                    .iter()
                    .zip(prev.iter())
                    .map(|(a, b)| a.distance(*b))
                    .fold(0.0f32, f32::max);
                step_deltas.push(d);
            }
            prev_joints = Some(cur_joints);
        }

        // Compute seam jump ratio = max_step / median_nonzero_step
        let mut nonzero: Vec<f32> = step_deltas.iter().copied().filter(|&d| d > 0.002).collect();
        nonzero.sort_by(|a, b| a.total_cmp(b));
        let seam_ratio = if nonzero.len() >= 4 {
            let median = nonzero[nonzero.len() / 2].max(0.004);
            let max_step = *nonzero.last().unwrap_or(&median);
            max_step / median
        } else {
            1.0
        };

        let contralateral_ok =
            walk_contra_samples == 0 || (walk_contra_bad * 4 < walk_contra_samples);

        let mut status = "pass";
        let mut issues = Vec::new();
        if non_finite_frames > 0 {
            status = worst_status(status, "fail");
            issues.push(format!(
                "non_finite_joint: {} frames produced NaN/Inf bone positions",
                non_finite_frames
            ));
        }
        if max_drift >= 0.025 {
            status = worst_status(status, "fail");
            issues.push(format!(
                "ik_foot_drift: planted foot slid {:.1}mm/frame (>=25mm) during locomotion",
                max_drift * 1000.0
            ));
        } else if max_drift >= 0.008 {
            status = worst_status(status, "warn");
            issues.push(format!(
                "ik_foot_drift: mild planted foot drift {:.1}mm/frame",
                max_drift * 1000.0
            ));
        }
        if max_ground_pen > 0.005 {
            status = worst_status(status, "fail");
            issues.push(format!(
                "ground_penetration: foot sank {:.1}mm below floor",
                max_ground_pen * 1000.0
            ));
        }
        if clamp_frames > (total_frames / 4).max(3) {
            status = worst_status(status, "fail");
            issues.push(format!(
                "ik_clamp: {} frames exceeded limb reach (target unreachable)",
                clamp_frames
            ));
        } else if clamp_frames > 0 {
            status = worst_status(status, "warn");
            issues.push(format!(
                "ik_clamp: {} frames near max limb extension",
                clamp_frames
            ));
        }
        if !contralateral_ok {
            status = worst_status(status, "fail");
            issues.push("contralateral_walk: arms swinging in-phase with same-side legs".into());
        }
        if seam_ratio > 6.5 {
            status = worst_status(status, "warn");
            issues.push(format!(
                "seam_jump: abrupt pose velocity spike (ratio {:.2}x median step)",
                seam_ratio
            ));
        }

        overall = worst_status(overall, status);
        actor_reports.push(ActorQaMetrics {
            actor_id: actor.id.clone(),
            status: status.to_string(),
            sampled_frames: total_frames,
            planted_foot_frames: planted_count,
            ik_foot_drift_max_m: (max_drift * 10000.0).round() / 10000.0,
            ik_clamp_frames: clamp_frames,
            ground_penetration_max_m: (max_ground_pen * 10000.0).round() / 10000.0,
            seam_jump_ratio: (seam_ratio * 100.0).round() / 100.0,
            contralateral_walk_ok: contralateral_ok,
            issues,
        });
    }

    RigQaReport {
        schema: "aetheria.rig_qa.v1".to_string(),
        status: overall.to_string(),
        duration_sec: dur,
        sample_fps: fps,
        total_frames,
        actors: actor_reports,
    }
}

/// Calls `qa_channels::evaluate_channel_qa` (M3 `qaV2` numerical feedback without altering legacy `qa`).
pub fn evaluate_rig_channel_qa(
    scene: &RigScene,
    sample_fps: Option<u32>,
) -> crate::qa_channels::ChannelQaReport {
    crate::qa_channels::evaluate_channel_qa(scene, sample_fps)
}

/// Renders a tiled contact-travel QA review PNG with planted-foot contact markers
/// (green = planted ground-locked foot, amber = airborne swinging foot).
pub fn render_travel_qa_strip_png(
    scene: &mut RigScene,
    renderer: &mut RigRenderer,
    t_start: f32,
    t_end: f32,
    cols: u32,
    rows: u32,
    tile_w: u32,
    tile_h: u32,
) -> Result<Vec<u8>, String> {
    let cols = cols.clamp(2, 8);
    let rows = rows.clamp(1, 4);
    let tile_w = tile_w.clamp(160, 640);
    let tile_h = tile_h.clamp(90, 480);
    let total = (cols * rows) as usize;
    let t0 = t_start.max(0.0);
    let t1 = t_end.max(t0 + 0.1);

    let out_w = cols * tile_w;
    let out_h = rows * tile_h;
    let mut sheet = vec![0u8; (out_w * out_h * 4) as usize];

    for idx in 0..total {
        let frac = if total > 1 {
            idx as f32 / (total - 1) as f32
        } else {
            0.0
        };
        let t = t0 + (t1 - t0) * frac;
        let rgba = scene.render_frame_rgba(renderer, t, tile_w, tile_h)?;
        let projected = scene.evaluate_projected_joints(t, tile_w, tile_h);

        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let ox = col * tile_w;
        let oy = row * tile_h;

        // Blit tile
        for y in 0..tile_h {
            let src_start = (y * tile_w * 4) as usize;
            let dst_start = (((oy + y) * out_w + ox) * 4) as usize;
            let row_bytes = (tile_w * 4) as usize;
            sheet[dst_start..dst_start + row_bytes]
                .copy_from_slice(&rgba[src_start..src_start + row_bytes]);
        }

        // Overlay planted-foot contact markers (FootL / FootR)
        for rig in &projected {
            for dot in &rig.dots {
                if dot.id == "FootL" || dot.id == "FootR" {
                    let cx = (ox as f32 + dot.screen[0] * tile_w as f32).round() as i32;
                    let cy = (oy as f32 + dot.screen[1] * tile_h as f32).round() as i32;
                    let planted = dot.world_pos[1] <= scene.props_rig().ankle_height + 0.014;
                    let color = if planted {
                        [34u8, 197, 94, 255] // green = planted
                    } else {
                        [245u8, 158, 11, 255] // amber = swing
                    };
                    draw_marker_circle(&mut sheet, out_w, out_h, cx, cy, 4, color);
                }
            }
        }
    }

    crate::encode_rgba_png(out_w, out_h, sheet)
}

fn draw_marker_circle(buf: &mut [u8], w: u32, h: u32, cx: i32, cy: i32, r: i32, rgba: [u8; 4]) {
    let r_out = r + 1;
    for dy in -r_out..=r_out {
        for dx in -r_out..=r_out {
            let d2 = dx * dx + dy * dy;
            if d2 > r_out * r_out {
                continue;
            }
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                continue;
            }
            let px = if d2 <= r * r { rgba } else { [20, 20, 20, 255] };
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            buf[i..i + 4].copy_from_slice(&px);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::demo_12s_film_spec;
    use crate::schema::ManualPoseKeyframe;

    #[test]
    fn demo_12s_passes_rig_motion_qa_with_zero_slip_and_contralateral_walk() {
        let scene = RigScene::new(demo_12s_film_spec(), None).expect("demo scene");
        let report = evaluate_rig_motion_qa(&scene, Some(24));
        assert_eq!(report.actors.len(), 1);
        let a = &report.actors[0];
        assert!(
            a.ik_foot_drift_max_m < 0.005,
            "expected <5mm foot drift, got {:.4}m",
            a.ik_foot_drift_max_m
        );
        assert!(
            a.ground_penetration_max_m < 0.003,
            "expected zero ground penetration, got {:.4}m",
            a.ground_penetration_max_m
        );
        assert!(a.contralateral_walk_ok, "expected contralateral walk OK");
        assert_ne!(report.status, "fail", "issues: {:?}", a.issues);
    }

    #[test]
    fn qa_detects_unreachable_ik_clamp_failure() {
        let mut spec = demo_12s_film_spec();
        spec.timeline.truncate(1);
        spec.actors[0].manual_poses.push(ManualPoseKeyframe {
            t: 0.0,
            hand_r: Some([3.5, 2.5, 0.0]), // impossibly far 3.5m reach -> guaranteed IK clamp
            ..Default::default()
        });
        spec.actors[0].manual_poses.push(ManualPoseKeyframe {
            t: 1.5,
            hand_r: Some([3.5, 2.5, 0.0]),
            ..Default::default()
        });
        let scene = RigScene::new(spec, None).expect("scene");
        let report = evaluate_rig_motion_qa(&scene, Some(12));
        assert_eq!(report.status, "fail");
        assert!(report.actors[0].ik_clamp_frames > 5);
    }

    #[test]
    fn aria_joy_dance_passes_rig_motion_qa_and_intact_limbs() {
        use crate::schema::{ActorSpec, CameraBeat, RigFilmSpec, TimelineBeat};
        let spec = RigFilmSpec {
            version: 1,
            mode: "3d-stickman".into(),
            width: 720,
            height: 1280,
            fps: 30,
            actors: vec![ActorSpec {
                id: "aria".into(),
                preset: "aria".into(),
                scale: 1.0,
                ..Default::default()
            }],
            timeline: vec![TimelineBeat {
                t: [0.0, 3.0],
                actor: "aria".into(),
                base: "joy_dance".into(),
                upper: None,
                upper_weight: None,
                yaw: None,
                yaw_to: None,
                move_to: None,
                path_points: None,
                orient_to_path: None,
                target_prop: None,
                expr: Some("senang".into()),
                look_at: None,
                bvh: None,
                clip_id: None,
                motion_clip: None,
                ease: None,
                speaking: None,
                hand_pose: Some("open".into()),
                hand_l_pose: None,
                ..Default::default()
            }],
            camera: vec![CameraBeat {
                t: [0.0, 3.0],
                mode: "track".into(),
                target: Some("aria".into()),
                target_pos: None,
                eye_pos: None,
                dist: Some(2.75),
                dist_to: None,
                height: Some(0.20),
                angle_deg: Some(8.0),
                angle_to_deg: None,
                fov: Some(36.0),
                roll_deg: None,
                shake: None,
                ease: None,
                ..Default::default()
            }],
            ..Default::default()
        };
        let scene = RigScene::new(spec, None).expect("aria joy_dance scene");
        let prop_map = HashMap::new();
        let actor = &scene.spec.actors[0];
        let a_props = scene.actor_props(actor);
        for f in 0..90 {
            let t = f as f32 / 30.0;
            let (_tl, pose) = scene.eval_actor_pose_public(actor, &prop_map, t);
            let skel = WorldSkeleton::solve(&pose, a_props, actor.scale);
            for b in [
                BoneId::Pelvis,
                BoneId::Head,
                BoneId::ThighL,
                BoneId::ShinL,
                BoneId::FootL,
                BoneId::ThighR,
                BoneId::ShinR,
                BoneId::FootR,
                BoneId::HandL,
                BoneId::HandR,
            ] {
                assert!(
                    skel.bone_pos(b).is_finite(),
                    "non-finite {:?} at frame {} t={:.3}",
                    b,
                    f,
                    t
                );
            }
            let hl = skel
                .bone_pos(BoneId::ThighL)
                .distance(skel.bone_pos(BoneId::ShinL));
            let sl = skel
                .bone_pos(BoneId::ShinL)
                .distance(skel.bone_pos(BoneId::FootL));
            let hr = skel
                .bone_pos(BoneId::ThighR)
                .distance(skel.bone_pos(BoneId::ShinR));
            let sr = skel
                .bone_pos(BoneId::ShinR)
                .distance(skel.bone_pos(BoneId::FootR));
            assert!(
                (hl - a_props.thigh_len).abs() < 0.005 && (sl - a_props.shin_len).abs() < 0.005,
                "left leg bone collapse at f={} t={:.3}: ({:.4}, {:.4})",
                f,
                t,
                hl,
                sl
            );
            assert!(
                (hr - a_props.thigh_len).abs() < 0.005 && (sr - a_props.shin_len).abs() < 0.005,
                "right leg bone collapse at f={} t={:.3}: ({:.4}, {:.4})",
                f,
                t,
                hr,
                sr
            );
        }
        let report = evaluate_rig_motion_qa(&scene, Some(30));
        assert_eq!(
            report.status, "pass",
            "issues: {:?}",
            report.actors[0].issues
        );
        assert!(
            report.actors[0].seam_jump_ratio <= 6.5,
            "expected smooth joy_dance without seam jump, got {:.2}x",
            report.actors[0].seam_jump_ratio
        );
    }
}
