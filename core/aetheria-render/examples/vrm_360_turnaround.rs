//! Renders an 8-angle 360° turnaround (standard MToon vs Painterly NPR) + 4-frame walk strip
//! for any `.vrm` or `.glb` humanoid anime character loaded into `aetheria-render`.
//!
//! Run:
//!   cargo run -p aetheria-render --example vrm_360_turnaround -- --model scratch/vrm_test/Seed-san.vrm

use aetheria_render::part_attach::fnv1a_64;
use aetheria_render::{
    emit_gltf_actor, ensure_shared_meshes, ActorSpec, BoneId, Camera3D, CameraBeat, FaceState,
    LoadedGltfModel, RenderProfile, RigFilmSpec, RigProportions, RigRenderer, RigScene,
    SkeletonPose, StageSpec, TimelineBeat, Viseme, WorldSkeleton,
};
use glam::{EulerRot, Quat, Vec3};
use image::{ImageBuffer, Rgba, RgbaImage};
use std::f32::consts::TAU;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

const TILE_W: u32 = 448;
const TILE_H: u32 = 672;
const BG_PAPER: [f32; 4] = [0.875, 0.835, 0.695, 1.0];

fn render_turnaround_sheet(
    model: &LoadedGltfModel,
    renderer: &mut RigRenderer,
    painterly: f32,
    out_path: &PathBuf,
) -> Result<(Vec<String>, f64), String> {
    renderer.set_painterly_strength(painterly);
    let props = RigProportions::anime_hero();
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.92, 2.75),
        target: Vec3::new(0.0, 0.82, 0.0),
        fov_deg: 34.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.55, 0.78, 0.55).normalize();
    let yaws = [0.0f32, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];
    let face = FaceState {
        expr: "neutral".into(),
        mouth_open: 0.0,
        viseme: Viseme::Rest,
        ..Default::default()
    };

    let mut sheet = RgbaImage::from_pixel(TILE_W * 4, TILE_H * 2, Rgba([235, 229, 207, 255]));
    let mut hashes = Vec::new();
    let mut total_ms = 0.0;

    for (idx, &yaw) in yaws.iter().enumerate() {
        let mut pose = SkeletonPose::default();
        pose.root_yaw_rad = yaw.to_radians();
        // Relaxed natural anime A-pose (arms gently lowered to sides from VRM T-pose)
        pose.set_rot(
            BoneId::UpperArmL,
            Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, -1.10),
        );
        pose.set_rot(
            BoneId::UpperArmR,
            Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, 1.10),
        );
        pose.set_rot(
            BoneId::ForeArmL,
            Quat::from_euler(EulerRot::YXZ, 0.0, -0.15, -0.06),
        );
        pose.set_rot(
            BoneId::ForeArmR,
            Quat::from_euler(EulerRot::YXZ, 0.0, -0.15, 0.06),
        );
        let skel = WorldSkeleton::solve(&pose, props, 1.0);

        let t0 = Instant::now();
        let mut items = Vec::new();
        emit_gltf_actor(
            "vrm_actor",
            model,
            &skel,
            Vec3::ZERO,
            Vec3::ZERO,
            yaw,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &face,
            renderer,
            &mut items,
        );
        let rgba = renderer.render_frame_rgba(TILE_W, TILE_H, BG_PAPER, light_dir, &cam, &items)?;
        total_ms += t0.elapsed().as_secs_f64() * 1000.0;
        hashes.push(format!("{:016x}", fnv1a_64(&rgba)));

        let tile: RgbaImage = ImageBuffer::from_raw(TILE_W, TILE_H, rgba)
            .ok_or_else(|| "Bad tile RGBA".to_string())?;
        let col = (idx % 4) as u32;
        let row = (idx / 4) as u32;
        image::imageops::overlay(
            &mut sheet,
            &tile,
            (col * TILE_W) as i64,
            (row * TILE_H) as i64,
        );
    }

    sheet
        .save(out_path)
        .map_err(|e| format!("Failed saving {}: {}", out_path.display(), e))?;
    Ok((hashes, total_ms / yaws.len() as f64))
}

fn render_walk_strip(
    model: &LoadedGltfModel,
    renderer: &mut RigRenderer,
    out_path: &PathBuf,
) -> Result<(), String> {
    renderer.set_painterly_strength(0.55);
    let props = RigProportions::anime_hero();
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.92, 2.85),
        target: Vec3::new(0.0, 0.82, 0.0),
        fov_deg: 34.0,
        ..Default::default()
    };
    let light_dir = Vec3::new(0.55, 0.78, 0.55).normalize();
    let face = FaceState {
        expr: "happy".into(),
        mouth_open: 0.25,
        viseme: Viseme::A,
        ..Default::default()
    };

    let mut strip = RgbaImage::from_pixel(TILE_W * 4, TILE_H, Rgba([235, 229, 207, 255]));
    for (idx, &phase_frac) in [0.0f32, 0.25, 0.50, 0.75].iter().enumerate() {
        let phase = phase_frac * TAU;
        let yaw = 35.0f32;
        let mut pose = SkeletonPose::default();
        pose.root_yaw_rad = yaw.to_radians();
        pose.set_rot(
            BoneId::UpperArmL,
            Quat::from_euler(EulerRot::YXZ, 0.0, -phase.sin() * 0.35, -1.12),
        );
        pose.set_rot(
            BoneId::UpperArmR,
            Quat::from_euler(EulerRot::YXZ, 0.0, phase.sin() * 0.35, 1.12),
        );
        pose.set_rot(
            BoneId::ForeArmL,
            Quat::from_euler(EulerRot::YXZ, 0.0, -0.30, 0.08),
        );
        pose.set_rot(
            BoneId::ForeArmR,
            Quat::from_euler(EulerRot::YXZ, 0.0, -0.30, -0.08),
        );
        pose.set_rot(BoneId::ThighL, Quat::from_rotation_x(phase.sin() * 0.42));
        pose.set_rot(
            BoneId::ShinL,
            Quat::from_rotation_x((-phase.sin()).max(0.0) * 0.50),
        );
        pose.set_rot(BoneId::ThighR, Quat::from_rotation_x(-phase.sin() * 0.42));
        pose.set_rot(
            BoneId::ShinR,
            Quat::from_rotation_x((phase.sin()).max(0.0) * 0.50),
        );

        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        let mut items = Vec::new();
        emit_gltf_actor(
            "vrm_actor",
            model,
            &skel,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            yaw,
            1.0,
            phase_frac,
            phase_frac,
            "walk",
            None,
            &face,
            renderer,
            &mut items,
        );
        let rgba = renderer.render_frame_rgba(TILE_W, TILE_H, BG_PAPER, light_dir, &cam, &items)?;
        let tile: RgbaImage = ImageBuffer::from_raw(TILE_W, TILE_H, rgba)
            .ok_or_else(|| "Bad walk tile".to_string())?;
        image::imageops::overlay(&mut strip, &tile, (idx as u32 * TILE_W) as i64, 0);
    }

    strip
        .save(out_path)
        .map_err(|e| format!("Failed saving {}: {}", out_path.display(), e))?;
    Ok(())
}

fn render_motion_video(
    model_path: &PathBuf,
    out_mp4: &PathBuf,
    out_strip: &PathBuf,
    ref_match: bool,
    bvh_file: Option<&str>,
    control_rig_demo: bool,
    markers_file: Option<&str>,
) -> Result<(), String> {
    let parent = model_path
        .parent()
        .ok_or_else(|| "Model has no parent dir".to_string())?
        .to_path_buf();
    let fname = model_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Bad model filename".to_string())?
        .to_string();

    let w: u32 = 540;
    let h: u32 = 960;
    let fps: u32 = if ref_match { 30 } else { 60 };
    let total_frames: u32 = fps * 6; // 6.0 seconds

    let spec = RigFilmSpec {
        version: 1,
        mode: "3d-stickman".into(),
        width: w,
        height: h,
        fps,
        anime_stepped_fps: None,
        render_profile: None,
        painterly_strength: None,
        npr_v3_settings: None,
        audio: None,
        stage: if bvh_file.is_some() || control_rig_demo || markers_file.is_some() {
            StageSpec {
                preset: Some("studio_putih".into()),
                backdrop_25d: None,
                backdrop_layers: Vec::new(),
                sky_top: Some("#36454E".into()),
                sky_bottom: Some("#556A73".into()),
                ground_color: Some("#4C5D66".into()),
                props: Vec::new(),
                ..Default::default()
            }
        } else {
            StageSpec {
                preset: Some("taman_ghibli_sore".into()),
                backdrop_25d: None,
                backdrop_layers: Vec::new(),
                sky_top: None,
                sky_bottom: None,
                ground_color: None,
                props: Vec::new(),
                ..Default::default()
            }
        },
        actors: vec![ActorSpec {
            id: "hero".into(),
            preset: "aria".into(),
            start_pos: [0.0, 0.0, -0.6],
            start_yaw: 0.0,
            scale: 1.0,
            style_override: None,
            hide_mannequin_body: true,
            pointers: Vec::new(),
            attachments: Vec::new(),
            manual_poses: Vec::new(),
            spring_bones: Vec::new(),
            proportions: Some("anime_hero".into()),
            model_path: Some(fname),
            model_animation: None,
            control_rig_keys: if let Some(mp_str) = markers_file {
                let raw = std::fs::read_to_string(mp_str)
                    .map_err(|e| format!("read markers '{mp_str}': {e}"))?;
                serde_json::from_str::<Vec<aetheria_render::ControlRigKeyframe>>(&raw)
                    .map_err(|e| format!("parse control rig keyframes '{mp_str}': {e}"))?
            } else if control_rig_demo {
                use aetheria_render::{ArmControl, ControlRigKeyframe, ControlRigPose, LegControl};
                vec![
                    // 0.0s: Confident standing idle
                    ControlRigKeyframe {
                        t: 0.0,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            arm_l: ArmControl {
                                bend: 0.14,
                                out: 0.06,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                bend: 0.14,
                                out: 0.06,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    // 1.1s: Wide outward step + deep squat crouch + expressive pointing gesture
                    ControlRigKeyframe {
                        t: 1.1,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            crouch: 0.72,
                            lean_forward: 0.30,
                            hip_sway: -0.45,
                            chest_twist: 0.35,
                            head_yaw: -12.0,
                            arm_l: ArmControl {
                                raise: 0.55,
                                forward: 0.75,
                                out: 0.25,
                                bend: 0.30,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                raise: 0.25,
                                forward: 0.35,
                                out: -0.25,
                                bend: 0.65,
                                ..Default::default()
                            },
                            leg_l: LegControl {
                                out: 0.48,
                                forward: 0.12,
                                lift: 0.0,
                                turn_deg: 20.0,
                            },
                            leg_r: LegControl {
                                out: 0.28,
                                forward: -0.08,
                                lift: 0.0,
                                turn_deg: 12.0,
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    // 2.3s: Full 90-deg turn left + high knee march + arm across chest (anti-clipped!)
                    ControlRigKeyframe {
                        t: 2.3,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            turn_yaw_deg: -90.0,
                            crouch: 0.18,
                            lean_forward: 0.35,
                            head_yaw: 22.0,
                            arm_l: ArmControl {
                                raise: 0.45,
                                forward: 0.65,
                                out: -0.30,
                                bend: 0.78,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                raise: 0.15,
                                forward: -0.35,
                                out: 0.15,
                                bend: 0.35,
                                ..Default::default()
                            },
                            leg_l: LegControl {
                                forward: 0.52,
                                out: 0.05,
                                lift: 0.58,
                                turn_deg: 0.0,
                            },
                            leg_r: LegControl {
                                forward: -0.15,
                                out: 0.05,
                                lift: 0.0,
                                turn_deg: 0.0,
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    // 3.6s: Smooth 180-deg sweep to +90-deg right + wide open arms + head look back at camera
                    ControlRigKeyframe {
                        t: 3.6,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            turn_yaw_deg: 85.0,
                            crouch: 0.35,
                            lean_side: 0.28,
                            chest_twist: -0.45,
                            head_yaw: -48.0,
                            head_roll: 10.0,
                            arm_l: ArmControl {
                                raise: 0.60,
                                forward: 0.10,
                                out: 0.85,
                                bend: 0.22,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                raise: 0.55,
                                forward: 0.15,
                                out: 0.80,
                                bend: 0.25,
                                ..Default::default()
                            },
                            leg_l: LegControl {
                                forward: -0.18,
                                out: 0.20,
                                lift: 0.0,
                                turn_deg: 15.0,
                            },
                            leg_r: LegControl {
                                forward: 0.28,
                                out: 0.25,
                                lift: 0.0,
                                turn_deg: 20.0,
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    // 4.9s: Turn back to front + celebratory high wave + lively hip sway
                    ControlRigKeyframe {
                        t: 4.9,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            turn_yaw_deg: 0.0,
                            crouch: 0.10,
                            lean_side: -0.22,
                            hip_sway: 0.40,
                            head_roll: -10.0,
                            arm_l: ArmControl {
                                raise: 0.95,
                                forward: 0.15,
                                out: 0.45,
                                bend: 0.52,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                raise: 0.20,
                                forward: 0.20,
                                out: 0.35,
                                bend: 0.45,
                                ..Default::default()
                            },
                            leg_l: LegControl {
                                out: 0.22,
                                forward: 0.05,
                                lift: 0.0,
                                turn_deg: 10.0,
                            },
                            leg_r: LegControl {
                                out: 0.22,
                                forward: -0.05,
                                lift: 0.0,
                                turn_deg: 10.0,
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    // 6.0s: Relaxed upbeat finish
                    ControlRigKeyframe {
                        t: 6.0,
                        ease: Some("in_out_cubic".into()),
                        pose: ControlRigPose {
                            turn_yaw_deg: 0.0,
                            crouch: 0.05,
                            arm_l: ArmControl {
                                raise: 0.85,
                                forward: 0.15,
                                out: 0.35,
                                bend: 0.42,
                                ..Default::default()
                            },
                            arm_r: ArmControl {
                                raise: 0.15,
                                forward: 0.25,
                                out: 0.20,
                                bend: 0.35,
                                ..Default::default()
                            },
                            leg_l: LegControl {
                                out: 0.18,
                                lift: 0.0,
                                ..Default::default()
                            },
                            leg_r: LegControl {
                                out: 0.18,
                                lift: 0.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                ]
            } else {
                Vec::new()
            },
            ..Default::default()
        }],
        timeline: if control_rig_demo || markers_file.is_some() {
            vec![TimelineBeat {
                t: [0.0, 6.0],
                actor: "hero".into(),
                base: "idle".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(0.0),
                yaw_to: Some(0.0),
                move_to: None,
                path_points: None,
                orient_to_path: None,
                bvh: None,
                clip_id: None,
                motion_clip: None,
                target_prop: None,
                expr: Some("neutral".into()),
                speaking: Some(false),
                hand_pose: None,
                hand_l_pose: None,
                hand_r_pose: None,
                look_at: None,
                ease: Some("in_out_sine".into()),
                ..Default::default()
            }]
        } else if ref_match || bvh_file.is_some() {
            vec![TimelineBeat {
                t: [0.0, 6.0],
                actor: "hero".into(),
                base: "joy_dance".into(),
                upper: None,
                upper_weight: None,
                yaw: Some(0.0),
                yaw_to: Some(0.0),
                move_to: None,
                path_points: None,
                orient_to_path: None,
                bvh: bvh_file.map(str::to_string),
                clip_id: None,
                motion_clip: None,
                target_prop: None,
                expr: Some("neutral".into()),
                speaking: Some(true),
                hand_pose: None,
                hand_l_pose: None,
                hand_r_pose: None,
                look_at: None,
                ease: Some("in_out_sine".into()),
                ..Default::default()
            }]
        } else {
            vec![
                TimelineBeat {
                    t: [0.0, 1.9],
                    actor: "hero".into(),
                    base: "idle".into(),
                    upper: Some("wave".into()),
                    upper_weight: Some(1.0),
                    yaw: Some(-6.0),
                    yaw_to: Some(16.0),
                    move_to: None,
                    path_points: None,
                    orient_to_path: None,
                    bvh: None,
                    clip_id: None,
                    motion_clip: None,
                    target_prop: None,
                    expr: Some("neutral".into()),
                    speaking: None,
                    hand_pose: None,
                    hand_l_pose: None,
                    hand_r_pose: None,
                    look_at: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
                TimelineBeat {
                    t: [1.9, 4.4],
                    actor: "hero".into(),
                    base: "walk".into(),
                    upper: None,
                    upper_weight: None,
                    yaw: Some(16.0),
                    yaw_to: Some(16.0),
                    move_to: Some([0.38, 0.0, 0.55]),
                    path_points: None,
                    orient_to_path: Some(true),
                    bvh: None,
                    clip_id: None,
                    motion_clip: None,
                    target_prop: None,
                    expr: Some("neutral".into()),
                    speaking: None,
                    hand_pose: None,
                    hand_l_pose: None,
                    hand_r_pose: None,
                    look_at: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
                TimelineBeat {
                    t: [4.4, 6.0],
                    actor: "hero".into(),
                    base: "idle".into(),
                    upper: Some("talk_gesture".into()),
                    upper_weight: Some(0.65),
                    yaw: Some(16.0),
                    yaw_to: Some(-8.0),
                    move_to: None,
                    path_points: None,
                    orient_to_path: None,
                    bvh: None,
                    clip_id: None,
                    motion_clip: None,
                    target_prop: None,
                    expr: Some("neutral".into()),
                    speaking: Some(true),
                    hand_pose: None,
                    hand_l_pose: None,
                    hand_r_pose: None,
                    look_at: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
            ]
        },
        camera: if bvh_file.is_some() || control_rig_demo || markers_file.is_some() {
            vec![CameraBeat {
                t: [0.0, 6.0],
                mode: "static".into(),
                target: None,
                target_pos: Some([0.0, 0.85, -0.6]),
                eye_pos: Some([0.0, 0.90, 2.55]),
                dist: None,
                dist_to: None,
                height: None,
                angle_deg: None,
                angle_to_deg: None,
                fov: Some(34.0),
                roll_deg: None,
                shake: None,
                ease: None,
                ..Default::default()
            }]
        } else if ref_match {
            vec![
                CameraBeat {
                    t: [0.0, 3.75],
                    mode: "orbit".into(),
                    target: Some("hero".into()),
                    target_pos: None,
                    eye_pos: None,
                    dist: Some(3.15),
                    dist_to: Some(2.95),
                    height: Some(0.10),
                    angle_deg: Some(0.0),
                    angle_to_deg: Some(4.0),
                    fov: Some(34.0),
                    roll_deg: None,
                    shake: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
                CameraBeat {
                    t: [3.75, 6.0],
                    mode: "orbit".into(),
                    target: Some("hero".into()),
                    target_pos: None,
                    eye_pos: None,
                    dist: Some(2.95),
                    dist_to: Some(2.38),
                    height: Some(0.16),
                    angle_deg: Some(4.0),
                    angle_to_deg: Some(-4.0),
                    fov: Some(33.0),
                    roll_deg: None,
                    shake: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
            ]
        } else {
            vec![
                CameraBeat {
                    t: [0.0, 4.4],
                    mode: "orbit".into(),
                    target: Some("hero".into()),
                    target_pos: None,
                    eye_pos: None,
                    dist: Some(3.05),
                    dist_to: Some(2.75),
                    height: Some(0.16),
                    angle_deg: Some(-18.0),
                    angle_to_deg: Some(46.0),
                    fov: Some(35.0),
                    roll_deg: None,
                    shake: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
                CameraBeat {
                    t: [4.4, 6.0],
                    mode: "orbit".into(),
                    target: Some("hero".into()),
                    target_pos: None,
                    eye_pos: None,
                    dist: Some(2.75),
                    dist_to: Some(2.58),
                    height: Some(0.14),
                    angle_deg: Some(46.0),
                    angle_to_deg: Some(14.0),
                    fov: Some(34.0),
                    roll_deg: None,
                    shake: None,
                    ease: Some("in_out_sine".into()),
                    ..Default::default()
                },
            ]
        },
        ..Default::default()
    };

    let mut scene = RigScene::new(spec, Some(parent))?;
    let mut renderer = RigRenderer::new()?;
    renderer.set_render_profile(RenderProfile::NprV2);
    renderer.set_painterly_strength(0.55);

    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", w, h),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-movflags",
            "+faststart",
        ])
        .arg(out_mp4)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed spawning ffmpeg: {}", e))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "No ffmpeg stdin".to_string())?;
    let strip_frames = [12u32, 38, 66, 98, 136, 166];
    let sw = 270u32;
    let sh = 480u32;
    let mut strip = RgbaImage::from_pixel(sw * 6, sh, Rgba([24, 24, 28, 255]));
    let t_start = Instant::now();

    for f in 0..total_frames {
        let t = f as f32 / fps as f32;
        let rgba = scene.render_frame_rgba(&mut renderer, t, w, h)?;
        stdin
            .write_all(&rgba)
            .map_err(|e| format!("ffmpeg write failed at frame {}: {}", f, e))?;

        if let Some(si) = strip_frames.iter().position(|&sf| sf == f) {
            let im: RgbaImage = ImageBuffer::from_raw(w, h, rgba).unwrap();
            let rs = image::imageops::resize(&im, sw, sh, image::imageops::FilterType::Triangle);
            image::imageops::overlay(&mut strip, &rs, (si as u32 * sw) as i64, 0);
        }
    }
    drop(stdin);
    let status = child
        .wait()
        .map_err(|e| format!("ffmpeg wait failed: {}", e))?;
    if !status.success() {
        return Err(format!("ffmpeg exited with {}", status));
    }

    strip
        .save(out_strip)
        .map_err(|e| format!("Failed saving motion strip: {}", e))?;
    let elapsed = t_start.elapsed().as_secs_f64();
    println!(
        "VIDEO_OK: {} ({} frames in {:.2}s, {:.1} ms/frame) | STRIP: {}",
        out_mp4.display(),
        total_frames,
        elapsed,
        (elapsed * 1000.0) / total_frames as f64,
        out_strip.display()
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut model_path: Option<PathBuf> = None;
    let mut video_mode = false;
    let mut ref_match = false;
    let mut bvh_file: Option<String> = None;
    let mut markers_file: Option<String> = None;
    let mut control_rig_demo = false;
    for i in 1..args.len() {
        if args[i] == "--model" {
            model_path = args.get(i + 1).map(PathBuf::from);
        } else if args[i] == "--video" {
            video_mode = true;
        } else if args[i] == "--ref-match" {
            video_mode = true;
            ref_match = true;
        } else if args[i] == "--bvh" {
            video_mode = true;
            ref_match = true;
            bvh_file = args.get(i + 1).cloned();
        } else if args[i] == "--markers" {
            video_mode = true;
            ref_match = true;
            markers_file = args.get(i + 1).cloned();
        } else if args[i] == "--control-rig" {
            video_mode = true;
            ref_match = true;
            control_rig_demo = true;
        }
    }
    let Some(mp) = model_path.filter(|p| p.exists()) else {
        eprintln!("[PERIKSA] --model <path.vrm|.glb> wajib diisi dan harus ada");
        std::process::exit(1);
    };

    if video_mode {
        let out_dir = PathBuf::from("scratch/vrm_test");
        std::fs::create_dir_all(&out_dir).expect("mkdir");
        let out_mp4 = out_dir.join(if markers_file.is_some() {
            "seed_san_markers_9x16.mp4"
        } else if control_rig_demo {
            "seed_san_control_rig_9x16.mp4"
        } else if bvh_file.is_some() {
            "seed_san_bvh_9x16.mp4"
        } else if ref_match {
            "seed_san_joy_dance_9x16.mp4"
        } else {
            "seed_san_motion_9x16.mp4"
        });
        let out_strip = out_dir.join("motion_strip.png");
        if let Err(e) = render_motion_video(
            &mp,
            &out_mp4,
            &out_strip,
            ref_match,
            bvh_file.as_deref(),
            control_rig_demo,
            markers_file.as_deref(),
        ) {
            eprintln!("{}", e);
            std::process::exit(1);
        }
        return;
    }

    let bytes = std::fs::read(&mp).expect("read model");
    let model = LoadedGltfModel::load_from_bytes(&bytes, "vrm_test").expect("parse VRM/GLB");

    let mut renderer = RigRenderer::new().expect("RigRenderer::new");
    ensure_shared_meshes(&mut renderer);

    let out_dir = PathBuf::from("scratch/vrm_test");
    std::fs::create_dir_all(&out_dir).expect("mkdir");

    let p_mtoon = out_dir.join("turnaround_mtoon.png");
    let p_paint = out_dir.join("turnaround_painterly.png");
    let p_walk = out_dir.join("walk_strip.png");
    let p_face = out_dir.join("face_closeup.png");

    let (h_mtoon, ms_mtoon) = {
        renderer.set_render_profile(RenderProfile::Legacy);
        render_turnaround_sheet(&model, &mut renderer, 0.0, &p_mtoon).expect("mtoon sheet")
    };
    let (h_paint, ms_paint) = {
        renderer.set_render_profile(RenderProfile::NprV2);
        render_turnaround_sheet(&model, &mut renderer, 0.55, &p_paint).expect("painterly sheet")
    };
    renderer.set_render_profile(RenderProfile::NprV2);
    render_walk_strip(&model, &mut renderer, &p_walk).expect("walk strip");

    // 3-angle face close-up strip (0°, 45°, 90°) to verify crisp eyes, lashes, nose, and mouth (Prompt 20 M0.3/G5)
    renderer.set_painterly_strength(0.45);
    let mut fpose = SkeletonPose::default();
    fpose.set_rot(
        BoneId::UpperArmL,
        Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, -1.10),
    );
    fpose.set_rot(
        BoneId::UpperArmR,
        Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, 1.10),
    );
    let fstate = FaceState {
        expr: "neutral".into(),
        mouth_open: 0.0,
        viseme: Viseme::Rest,
        ..Default::default()
    };
    let fcam = Camera3D {
        eye: Vec3::new(0.0, 1.46, 0.72),
        target: Vec3::new(0.0, 1.44, 0.0),
        fov_deg: 32.0,
        ..Default::default()
    };
    let face_yaws = [0.0f32, 45.0, 90.0];
    let mut face_strip = RgbaImage::from_pixel(
        512 * face_yaws.len() as u32,
        512,
        Rgba([235, 229, 207, 255]),
    );
    for (idx, &fyaw) in face_yaws.iter().enumerate() {
        let mut p = fpose.clone();
        p.root_yaw_rad = fyaw.to_radians();
        let fskel = WorldSkeleton::solve(&p, RigProportions::anime_hero(), 1.0);
        let mut fitems = Vec::new();
        emit_gltf_actor(
            "vrm_actor",
            &model,
            &fskel,
            Vec3::ZERO,
            Vec3::ZERO,
            fyaw,
            1.0,
            0.0,
            0.0,
            "idle",
            None,
            &fstate,
            &mut renderer,
            &mut fitems,
        );
        let frgba = renderer
            .render_frame_rgba(
                512,
                512,
                BG_PAPER,
                Vec3::new(0.45, 0.75, 0.65).normalize(),
                &fcam,
                &fitems,
            )
            .expect("face closeup");
        let tile = ImageBuffer::<Rgba<u8>, _>::from_raw(512, 512, frgba).unwrap();
        image::imageops::overlay(&mut face_strip, &tile, (idx as u32 * 512) as i64, 0);
    }
    face_strip.save(&p_face).expect("save face closeup strip");
    let inverted_tris = aetheria_render::count_model_inverted_triangles(&model);

    let report = serde_json::json!({
        "model": mp.display().to_string(),
        "adapter": renderer.adapter_summary(),
        "nodes": model.nodes.len(),
        "humanoidBonesMapped": model.humanoid_map.len(),
        "springChains": model.spring_chains.len(),
        "invertedTriangles": inverted_tris,
        "avgMsMtoon": ms_mtoon,
        "avgMsPainterly": ms_paint,
        "mtoonHashes": h_mtoon,
        "painterlyHashes": h_paint,
        "sheets": {
            "mtoon": p_mtoon.display().to_string(),
            "painterly": p_paint.display().to_string(),
            "walk": p_walk.display().to_string(),
            "faceCloseups": p_face.display().to_string()
        }
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
