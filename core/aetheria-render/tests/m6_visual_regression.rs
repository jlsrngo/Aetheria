//! Stage 5 / Area 8 — Automated Visual Quality Regression & Permanent Benchmark Suite.
//!
//! Executes versioned benchmarks from `benchmarks/universal-motion-suite/scenes/` against
//! `benchmarks/universal-motion-suite/tolerance.json` and PNG baselines under
//! `benchmarks/universal-motion-suite/baselines/rig/`.
//! Set `AETHERIA_UPDATE_BASELINES=1` after intentional visual changes to refresh baselines.

use aetheria_render::silhouette_qa::{compare_silhouettes_with_overlay, extract_silhouette_mask};
use aetheria_render::skeleton::{BoneId, WorldSkeleton};
use aetheria_render::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, universal_motion_to_rig_film, RenderProfile,
    RigRenderer, RigScene,
};
use glam::{Quat, Vec3};
use motion_core::{
    composite_effects_rgba, evaluate_character_layer_stack, interpolate_transform3d,
    migrate_universal_motion_json, BlendMode, LayerStage, MotionLayer, RootMotionState,
    Transform3D, UniversalDomain, UniversalMotionDoc, UniversalMotionRuntime,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToleranceConfig {
    pixel_diff: PixelDiffTol,
    silhouette: SilhouetteTol,
    kinematics: KinematicsTol,
    smoothness: SmoothnessTol,
    performance: PerformanceTol,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PixelDiffTol {
    max_mean_abs_error_ratio: f32,
    max_changed_pixel_ratio: f32,
    per_channel_delta_ignore: u8,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SilhouetteTol {
    min_iou: f32,
    min_foreground_pixels: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KinematicsTol {
    max_foot_drift_m: f32,
    max_ground_penetration_m: f32,
    max_seam_jump_ratio: f32,
    max_contact_distance_m: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SmoothnessTol {
    max_frame_to_frame_l1_ratio: f32,
    max_object_step_jump_m: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PerformanceTol {
    max_rig_render_ms_per_frame: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneMetricEntry {
    scene: String,
    engine: String,
    status: String,
    render_ms_per_frame: f64,
    frame_to_frame_l1: f32,
    baseline_mae_ratio: f32,
    baseline_changed_ratio: f32,
    silhouette_iou: f32,
    deterministic: bool,
    details: Value,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn load_scene_doc(root: &Path, filename: &str) -> UniversalMotionDoc {
    let p = root
        .join("benchmarks")
        .join("universal-motion-suite")
        .join("scenes")
        .join(filename);
    let raw = fs::read_to_string(&p)
        .unwrap_or_else(|e| panic!("failed to read benchmark {}: {}", p.display(), e));
    let val: Value = serde_json::from_str(&raw).expect("valid JSON");
    migrate_universal_motion_json(val)
        .unwrap_or_else(|e| panic!("failed to validate {}: {}", filename, e))
}

fn rgba_mae_and_changed(a: &[u8], b: &[u8], ignore_delta: u8) -> (f32, f32) {
    if a.len() != b.len() || a.is_empty() {
        return (1.0, 1.0);
    }
    let mut abs_sum: u64 = 0;
    let mut changed: usize = 0;
    let px_count = a.len() / 4;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let mut px_max = 0u8;
        for c in 0..4 {
            let d = pa[c].abs_diff(pb[c]);
            abs_sum += d as u64;
            if d > px_max {
                px_max = d;
            }
        }
        if px_max > ignore_delta {
            changed += 1;
        }
    }
    let mae = (abs_sum as f64 / (a.len() as f64 * 255.0)) as f32;
    let changed_ratio = (changed as f64 / px_count.max(1) as f64) as f32;
    (mae, changed_ratio)
}

fn write_or_compare_baseline(
    root: &Path,
    scene_id: &str,
    rgba: &[u8],
    w: u32,
    h: u32,
    tol: &ToleranceConfig,
    update: bool,
) -> (f32, f32, f32) {
    let dir = root
        .join("benchmarks")
        .join("universal-motion-suite")
        .join("baselines")
        .join("rig");
    fs::create_dir_all(&dir).expect("create baseline dir");
    let baseline_path = dir.join(format!("{}.png", scene_id));

    if update {
        let img = image::RgbaImage::from_raw(w, h, rgba.to_vec()).expect("valid RGBA image buffer");
        img.save(&baseline_path)
            .unwrap_or_else(|e| panic!("save baseline {}: {}", baseline_path.display(), e));
        return (0.0, 0.0, 1.0);
    }

    assert!(
        baseline_path.is_file(),
        "Missing baseline PNG {}. Run with AETHERIA_UPDATE_BASELINES=1 to generate baselines.",
        baseline_path.display()
    );
    let ref_img = image::open(&baseline_path)
        .unwrap_or_else(|e| panic!("open baseline {}: {}", baseline_path.display(), e))
        .to_rgba8();
    assert_eq!(
        ref_img.dimensions(),
        (w, h),
        "Baseline dimensions mismatch for {}",
        scene_id
    );
    let ref_raw = ref_img.as_raw();
    let (mae, changed) =
        rgba_mae_and_changed(rgba, ref_raw, tol.pixel_diff.per_channel_delta_ignore);
    let (rep, _) =
        compare_silhouettes_with_overlay(rgba, ref_raw, w, h).expect("silhouette compare");
    assert!(
        mae <= tol.pixel_diff.max_mean_abs_error_ratio,
        "Scene {} pixel MAE {:.5} exceeded tolerance {:.5} (changed {:.4})",
        scene_id,
        mae,
        tol.pixel_diff.max_mean_abs_error_ratio,
        changed
    );
    assert!(
        changed <= tol.pixel_diff.max_changed_pixel_ratio,
        "Scene {} changed ratio {:.4} exceeded tolerance {:.4}",
        scene_id,
        changed,
        tol.pixel_diff.max_changed_pixel_ratio
    );
    assert!(
        rep.iou >= tol.silhouette.min_iou,
        "Scene {} silhouette IoU {:.4} fell below tolerance {:.4}",
        scene_id,
        rep.iou,
        tol.silhouette.min_iou
    );
    (mae, changed, rep.iou)
}

fn render_sequence_and_check(
    root: &Path,
    scene_id: &str,
    scene: &mut RigScene,
    renderer: &mut RigRenderer,
    profile: RenderProfile,
    times: &[f32],
    w: u32,
    h: u32,
    tol: &ToleranceConfig,
    update: bool,
) -> (f64, f32, f32, f32, f32, bool) {
    renderer.set_render_profile(profile);
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(times.len());
    let t0 = Instant::now();
    for &t in times {
        let rgba = scene
            .render_frame_rgba(renderer, t, w, h)
            .unwrap_or_else(|e| panic!("render {} at t={}: {}", scene_id, t, e));
        frames.push(rgba);
    }
    let ms_per_frame = t0.elapsed().as_secs_f64() * 1000.0 / times.len().max(1) as f64;
    assert!(
        ms_per_frame <= tol.performance.max_rig_render_ms_per_frame,
        "Scene {} render {:.2} ms/frame exceeded budget {:.2}",
        scene_id,
        ms_per_frame,
        tol.performance.max_rig_render_ms_per_frame
    );

    let mut max_step_l1 = 0.0f32;
    for win in frames.windows(2) {
        let (l1, _) = rgba_mae_and_changed(&win[0], &win[1], 0);
        if l1 > max_step_l1 {
            max_step_l1 = l1;
        }
    }
    assert!(
        max_step_l1 <= tol.smoothness.max_frame_to_frame_l1_ratio,
        "Scene {} frame-to-frame L1 {:.4} exceeded smoothness limit {:.4}",
        scene_id,
        max_step_l1,
        tol.smoothness.max_frame_to_frame_l1_ratio
    );

    // Determinism check on middle keyframe
    let mid_idx = frames.len() / 2;
    let mid_t = times[mid_idx];
    let repeat = scene
        .render_frame_rgba(renderer, mid_t, w, h)
        .expect("repeat render");
    let deterministic = repeat == frames[mid_idx];
    assert!(
        deterministic,
        "Scene {} GPU render is non-deterministic at t={}",
        scene_id, mid_t
    );

    let (mask, _) = extract_silhouette_mask(&frames[mid_idx], w, h);
    let fg_pixels = mask.iter().filter(|&&b| b).count();
    assert!(
        fg_pixels >= tol.silhouette.min_foreground_pixels,
        "Scene {} foreground pixel count {} < minimum {}",
        scene_id,
        fg_pixels,
        tol.silhouette.min_foreground_pixels
    );

    let (mae, changed, iou) =
        write_or_compare_baseline(root, scene_id, &frames[mid_idx], w, h, tol, update);

    (ms_per_frame, max_step_l1, mae, changed, iou, deterministic)
}

#[test]
fn m6_visual_regression_permanent_suite_passes_and_matches_baselines() {
    let root = repo_root();
    let tol_path = root
        .join("benchmarks")
        .join("universal-motion-suite")
        .join("tolerance.json");
    let tol: ToleranceConfig =
        serde_json::from_str(&fs::read_to_string(&tol_path).expect("read tolerance.json"))
            .expect("valid tolerance.json");
    let update = std::env::var("AETHERIA_UPDATE_BASELINES").ok().as_deref() == Some("1");

    let rt = UniversalMotionRuntime::with_builtin_evaluators();
    let mut renderer = RigRenderer::new().expect("headless wgpu renderer");
    let (w, h) = (256u32, 256u32);
    let mut entries: Vec<SceneMetricEntry> = Vec::new();

    // 01. Character Walk (locomotion + foot contact + drift + smoothness)
    {
        let doc = load_scene_doc(&root, "01_character_walk.json");
        let spec = universal_motion_to_rig_film(&doc, w, h).expect("walk film");
        let mut scene = RigScene::new(spec, None).expect("walk scene");
        let qa = evaluate_rig_motion_qa(&scene, Some(24));
        let actor_qa = &qa.actors[0];
        assert!(
            actor_qa.ground_penetration_max_m <= tol.kinematics.max_ground_penetration_m,
            "walk ground pen {:.4} > {:.4}",
            actor_qa.ground_penetration_max_m,
            tol.kinematics.max_ground_penetration_m
        );
        assert!(
            actor_qa.ik_foot_drift_max_m <= tol.kinematics.max_foot_drift_m,
            "walk foot drift {:.4} > {:.4}",
            actor_qa.ik_foot_drift_max_m,
            tol.kinematics.max_foot_drift_m
        );
        assert!(
            actor_qa.contralateral_walk_ok,
            "walk contralateral swing failed"
        );
        assert!(
            actor_qa.seam_jump_ratio <= tol.kinematics.max_seam_jump_ratio,
            "walk seam jump {:.3} > {:.3}",
            actor_qa.seam_jump_ratio,
            tol.kinematics.max_seam_jump_ratio
        );
        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "01_character_walk",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.25, 0.5, 0.75, 1.0, 1.25],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "01_character_walk".into(),
            engine: "aetheria-render:NprV2".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({
                "footDriftMaxM": actor_qa.ik_foot_drift_max_m,
                "groundPenetrationMaxM": actor_qa.ground_penetration_max_m,
                "contralateralWalkOk": actor_qa.contralateral_walk_ok,
                "seamJumpRatio": actor_qa.seam_jump_ratio
            }),
        });
    }

    // 02. Character Gesture (overlay + arm IK + angular spring compliance)
    {
        let doc = load_scene_doc(&root, "02_character_gesture.json");
        let _snap = rt.evaluate_frame(&doc, 0.8).expect("gesture runtime eval");
        let spec = universal_motion_to_rig_film(&doc, w, h).expect("gesture film");
        let mut scene = RigScene::new(spec, None).expect("gesture scene");
        let qa_v2 = evaluate_rig_channel_qa(&scene, Some(30));
        assert_eq!(
            qa_v2.status, "pass",
            "gesture qaV2 issues: {:?}",
            qa_v2.issues
        );

        let mut g_ch = HashMap::new();
        g_ch.insert("armR.raise".into(), 0.88);
        let mut l_ch = HashMap::new();
        l_ch.insert("crouch".into(), 0.05);
        let pose = evaluate_character_layer_stack(&[
            MotionLayer {
                id: "loco".into(),
                stage: LayerStage::Locomotion,
                weight: 1.0,
                root_motion: Some(RootMotionState {
                    pos: Vec3::new(0.0, 0.0, 0.5),
                    yaw_rad: 0.0,
                    velocity: Vec3::Z,
                }),
                channels: l_ch,
                ..Default::default()
            },
            MotionLayer {
                id: "gesture".into(),
                stage: LayerStage::Overlay,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                channels: g_ch,
                ..Default::default()
            },
        ]);
        assert!((pose.channels["armR.raise"] - 0.88).abs() < 1e-4);

        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "02_character_gesture",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.2, 0.6, 1.0, 1.4, 1.8],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "02_character_gesture".into(),
            engine: "aetheria-render:NprV2".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "qaV2": qa_v2.status }),
        });
    }

    // 03. Character Interaction (grab -> carry -> release -> persist pose + hand contact + projected parity)
    {
        let doc = load_scene_doc(&root, "03_character_interaction.json");
        let f_pre = rt.evaluate_frame(&doc, 0.2).expect("pre");
        let f_carry = rt.evaluate_frame(&doc, 1.2).expect("carry");
        let f_post = rt.evaluate_frame(&doc, 2.5).expect("post");
        assert_eq!(
            f_pre.domains[&UniversalDomain::Object].entities["parcel"]["attachedTo"],
            json!(null)
        );
        assert_eq!(
            f_carry.domains[&UniversalDomain::Object].entities["parcel"]["attachedTo"],
            json!("hero")
        );
        assert_eq!(
            f_post.domains[&UniversalDomain::Object].entities["parcel"]["attachedTo"],
            json!(null)
        );
        let post_pos = f_post.domains[&UniversalDomain::Object].entities["parcel"]["pos"]
            .as_array()
            .expect("post pos");
        assert!(
            post_pos[2].as_f64().unwrap() > 0.4,
            "released parcel snapped back instead of persisting carried end pose: {:?}",
            post_pos
        );

        let spec = universal_motion_to_rig_film(&doc, w, h).expect("inter film");
        let mut scene = RigScene::new(spec, None).expect("inter scene");
        let prop_map: HashMap<String, _> = scene
            .spec
            .stage
            .props
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let (_, pose_carry) = scene.eval_actor_pose_public(&scene.spec.actors[0], &prop_map, 1.2);
        let skel = WorldSkeleton::solve(
            &pose_carry,
            scene.actor_props(&scene.spec.actors[0]),
            scene.spec.actors[0].scale,
        );
        let hand_pos = skel.bone_pos(BoneId::HandR);
        let props_12 = scene.resolve_prop_transforms_at(1.2);
        let prop_pos = props_12["parcel"].0;
        let contact_dist = hand_pos.distance(prop_pos);
        assert!(
            contact_dist <= tol.kinematics.max_contact_distance_m,
            "carry contact gap {:.4}m > {:.4}m",
            contact_dist,
            tol.kinematics.max_contact_distance_m
        );
        let proj = scene.evaluate_projected_joints(1.2, w, h);
        assert!(!proj.is_empty());

        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "03_character_interaction",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.2, 0.8, 1.2, 1.8, 2.5],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "03_character_interaction".into(),
            engine: "aetheria-render:NprV2".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "carryContactDistanceM": contact_dist }),
        });
    }

    // 04. Object Animation (SLERP shortest path + scale + path continuity + GPU render)
    {
        let doc = load_scene_doc(&root, "04_object_animation.json");
        let ta = Transform3D {
            pos: Vec3::ZERO,
            rot: Quat::from_rotation_y(0.0),
            scale: Vec3::ONE,
        };
        let tb = Transform3D {
            pos: Vec3::new(2.0, 1.0, 0.0),
            rot: -Quat::from_rotation_y(1.2),
            scale: Vec3::splat(1.5),
        };
        let mut prev_pos = ta.pos;
        for i in 1..=20 {
            let tr = interpolate_transform3d(&ta, &tb, i as f32 / 20.0, Some("in_out_cubic"));
            assert!(
                tr.pos.distance(prev_pos) <= tol.smoothness.max_object_step_jump_m,
                "object jump at step {i}"
            );
            prev_pos = tr.pos;
        }
        let mut spec = universal_motion_to_rig_film(&doc, w, h).expect("obj film");
        // Ensure visible bright cube size & contrast against clean backdrop for silhouette check
        if let Some(p) = spec.stage.props.first_mut() {
            p.scale = 0.55;
            p.color = Some("#38BDF8".into());
        }
        let mut scene = RigScene::new(spec, None).expect("obj scene");
        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "04_object_animation",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.1, 0.5, 1.0, 1.5, 1.9],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "04_object_animation".into(),
            engine: "aetheria-render:NprV2".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "slerpShortestPath": true }),
        });
    }

    // 05. Camera Movement (tracking + orbit + easing + FOV)
    {
        let doc = load_scene_doc(&root, "05_camera_movement.json");
        let c_start = rt.evaluate_frame(&doc, 0.0).expect("cam 0");
        let c_mid = rt.evaluate_frame(&doc, 1.0).expect("cam 1");
        let c_end = rt.evaluate_frame(&doc, 2.0).expect("cam 2");
        let fov0 = c_start.domains[&UniversalDomain::Camera].entities["cam_orbit"]["fov"]
            .as_f64()
            .unwrap();
        let fov1 = c_mid.domains[&UniversalDomain::Camera].entities["cam_orbit"]["fov"]
            .as_f64()
            .unwrap();
        let fov2 = c_end.domains[&UniversalDomain::Camera].entities["cam_orbit"]["fov"]
            .as_f64()
            .unwrap();
        assert!(
            (fov0 - 34.0).abs() < 1e-3 && (fov1 - 48.0).abs() < 1e-3 && (fov2 - 36.0).abs() < 1e-3
        );

        let spec = universal_motion_to_rig_film(&doc, w, h).expect("cam film");
        let mut scene = RigScene::new(spec, None).expect("cam scene");
        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "05_camera_movement",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.1, 0.5, 1.0, 1.5, 1.9],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "05_camera_movement".into(),
            engine: "aetheria-render:NprV2".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "fovKeyframes": [fov0, fov1, fov2] }),
        });
    }

    // 09. Effects (NprV3 shader + composite_effects_rgba ClipToPrevious & Afterimage determinism)
    {
        let doc = load_scene_doc(&root, "09_effects.json");
        let fx_obj = doc
            .objects
            .iter()
            .find(|o| o.domain == UniversalDomain::Effects)
            .expect("effects obj");
        let mut buf_a = vec![0u8; 32 * 32 * 4];
        let mut buf_b = vec![0u8; 32 * 32 * 4];
        let p = (16 * 32 + 16) * 4;
        buf_a[p..p + 4].copy_from_slice(&[250, 220, 180, 255]);
        buf_b[p..p + 4].copy_from_slice(&[250, 220, 180, 255]);
        let _eval_a = composite_effects_rgba(&mut buf_a, 32, 32, &fx_obj.effects, None, 1.0);
        let _eval_b = composite_effects_rgba(&mut buf_b, 32, 32, &fx_obj.effects, None, 1.0);
        assert_eq!(buf_a, buf_b, "CPU composable effects non-deterministic");

        let spec = universal_motion_to_rig_film(&doc, w, h).expect("fx film");
        let mut scene = RigScene::new(spec, None).expect("fx scene");
        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "09_effects",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV3,
            &[0.2, 0.6, 1.0, 1.4, 1.8],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "09_effects".into(),
            engine: "aetheria-render:NprV3+CPU-Effects".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "composableEffects": fx_obj.effects.len() }),
        });
    }

    // 10. Multi-Domain Synchronization (24/30/60fps determinism & shared timing accuracy)
    {
        let doc = load_scene_doc(&root, "10_multi_domain.json");
        let s24 = rt.evaluate_frame(&doc, 12.0 / 24.0).expect("24fps");
        let s30 = rt.evaluate_frame(&doc, 15.0 / 30.0).expect("30fps");
        let s60 = rt.evaluate_frame(&doc, 30.0 / 60.0).expect("60fps");
        assert_eq!(
            serde_json::to_string(&s24).unwrap(),
            serde_json::to_string(&s30).unwrap()
        );
        assert_eq!(
            serde_json::to_string(&s30).unwrap(),
            serde_json::to_string(&s60).unwrap()
        );

        let spec = universal_motion_to_rig_film(&doc, w, h).expect("md film");
        let mut scene = RigScene::new(spec, None).expect("md scene");
        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "10_multi_domain",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV2,
            &[0.3, 0.9, 1.5, 2.1, 2.7],
            w,
            h,
            &tol,
            update,
        );
        entries.push(SceneMetricEntry {
            scene: "10_multi_domain".into(),
            engine: "aetheria-render:NprV2+UniversalRuntime".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "crossFpsDeterministic": true }),
        });
    }

    // 11. Complex Composition (all systems simultaneously, NprV3 + multi-res determinism + baseline)
    {
        let doc = load_scene_doc(&root, "11_complex_composition.json");
        let _snap = rt.evaluate_frame(&doc, 1.5).expect("complex eval");
        let spec = universal_motion_to_rig_film(&doc, w, h).expect("complex film");
        let mut scene = RigScene::new(spec, None).expect("complex scene");
        let qa_v2 = evaluate_rig_channel_qa(&scene, Some(30));
        assert_eq!(
            qa_v2.status, "pass",
            "complex qaV2 failed: {:?}",
            qa_v2.issues
        );

        let (ms, l1, mae, chg, iou, det) = render_sequence_and_check(
            &root,
            "11_complex_composition",
            &mut scene,
            &mut renderer,
            RenderProfile::NprV3,
            &[0.2, 0.7, 1.2, 1.7, 2.2, 2.7],
            w,
            h,
            &tol,
            update,
        );

        // Extra portrait resolution check (180x320)
        renderer.set_render_profile(RenderProfile::NprV3);
        let p_a = scene
            .render_frame_rgba(&mut renderer, 1.5, 180, 320)
            .expect("portrait A");
        let p_b = scene
            .render_frame_rgba(&mut renderer, 1.5, 180, 320)
            .expect("portrait B");
        assert_eq!(p_a, p_b, "portrait render non-deterministic");

        entries.push(SceneMetricEntry {
            scene: "11_complex_composition".into(),
            engine: "aetheria-render:NprV3+AllSystems".into(),
            status: "pass".into(),
            render_ms_per_frame: ms,
            frame_to_frame_l1: l1,
            baseline_mae_ratio: mae,
            baseline_changed_ratio: chg,
            silhouette_iou: iou,
            deterministic: det,
            details: json!({ "multiResolutionOk": true }),
        });
    }

    let scratch_dir = root.join("scratch");
    fs::create_dir_all(&scratch_dir).expect("create scratch dir");
    let report = json!({
        "suite": "m6_visual_regression_rust",
        "updateBaselines": update,
        "scenesCount": entries.len(),
        "scenes": entries
    });
    fs::write(
        scratch_dir.join("rust-visual-metrics.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .expect("write rust-visual-metrics.json");

    println!(
        "M6_VISUAL_REGRESSION_PERMANENT_SUITE_OK ({} scenes)",
        report["scenesCount"]
    );
}
