use geometry::core::PolyMesh;
use geometry::measure::{measure_section, MeasureAxis};
use glam::Vec3;
use image::{ImageBuffer, Rgba, RgbaImage};
use llm_runtime::tool::rig_studio::execute_rig_studio;
use render_gpu::camera::Camera3D;
use render_gpu::renderer::RigRenderer;
use scene_core::construction::{
    plan_and_build, ComponentNode, ConstructionIr, GeometryIntent, LoftSectionSpec, MaterialSpec,
    PrimitiveKind, SpatialRelation,
};
use scene_core::unified_scene::UnifiedScene;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchSliceGt {
    z_frac: f64,
    width_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchGroundTruth {
    reference_height_m: f64,
    aspect_ratio: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    depth_ratio: Option<f64>,
    slice_widths: Vec<BenchSliceGt>,
    landmarks: BTreeMap<String, [f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchTolerances {
    aspect_ratio: f64,
    slice_width: f64,
    landmark: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchCase {
    id: String,
    shape: String,
    category: String,
    condition: String,
    image: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    side_image: Option<String>,
    ground_truth_source: String,
    ground_truth: BenchGroundTruth,
    tolerance: BenchTolerances,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PerceptionManifest {
    version: u32,
    tolerance_policy: String,
    real_photo_status: String,
    engine_rendered_cases: Vec<BenchCase>,
    real_photo_cases: Vec<BenchCase>,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("core dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn manifest_path() -> PathBuf {
    repo_root().join("benchmarks/perception/manifest.json")
}

fn make_material(color: [f64; 3], roughness: f64) -> BTreeMap<String, MaterialSpec> {
    let mut m = BTreeMap::new();
    m.insert(
        "surface".to_string(),
        MaterialSpec {
            color,
            metallic: 0.0,
            roughness,
            alpha: 1.0,
            double_sided: false,
        },
    );
    m
}

fn make_head_form_ir(width_ratio: f64, jaw_width: f64) -> ConstructionIr {
    ConstructionIr {
        object_id: "bench_head_form".into(),
        description: "Procedural head form benchmark subject".into(),
        unit: "m".into(),
        materials: make_material([0.82, 0.69, 0.58], 0.68),
        components: vec![ComponentNode {
            id: "subject".into(),
            role: "subject".into(),
            parent: None,
            geometry: GeometryIntent::ParametricSpec {
                builder: "head_form".into(),
                spec: json!({
                    "height": 0.24,
                    "width_ratio": width_ratio,
                    "depth_ratio": 0.80,
                    "jaw_width": jaw_width,
                    "sub": 4
                }),
                include_attachments: None,
            },
            modifiers: vec![],
            placement: SpatialRelation::default(),
            material: Some("surface".into()),
            rig_group: None,
        }],
        ..ConstructionIr::default()
    }
}

fn make_tapered_vessel_ir(mid_rx: f64) -> ConstructionIr {
    ConstructionIr {
        object_id: "bench_tapered_vessel".into(),
        description: "Non-organic tapered ceramic vessel loft".into(),
        unit: "m".into(),
        materials: make_material([0.42, 0.62, 0.78], 0.45),
        components: vec![ComponentNode {
            id: "vessel".into(),
            role: "vessel".into(),
            parent: None,
            geometry: GeometryIntent::Loft {
                sections: vec![
                    LoftSectionSpec::Ellipse { z: 0.0, rx: 0.14, ry: 0.14, cx: 0.0, cy: 0.0 },
                    LoftSectionSpec::Ellipse { z: 0.25, rx: 0.22, ry: 0.22, cx: 0.0, cy: 0.0 },
                    LoftSectionSpec::Ellipse { z: 0.50, rx: mid_rx, ry: mid_rx, cx: 0.0, cy: 0.0 },
                    LoftSectionSpec::Ellipse { z: 0.75, rx: 0.20, ry: 0.20, cx: 0.0, cy: 0.0 },
                    LoftSectionSpec::Ellipse { z: 1.00, rx: 0.12, ry: 0.12, cx: 0.0, cy: 0.0 },
                ],
                segments: Some(28),
                thickness: None,
                smooth: Some(false),
            },
            modifiers: vec![],
            placement: SpatialRelation::default(),
            material: Some("surface".into()),
            rig_group: None,
        }],
        ..ConstructionIr::default()
    }
}

fn make_stepped_pylon_ir() -> ConstructionIr {
    ConstructionIr {
        object_id: "bench_stepped_pylon".into(),
        description: "Non-organic hard-surface stepped mechanical pylon".into(),
        unit: "m".into(),
        materials: make_material([0.66, 0.52, 0.36], 0.55),
        components: vec![
            ComponentNode {
                id: "plinth".into(),
                role: "plinth".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.60, 0.40, 0.25],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.125] },
                material: Some("surface".into()),
                rig_group: None,
            },
            ComponentNode {
                id: "shaft".into(),
                role: "shaft".into(),
                parent: Some("plinth".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.26, 0.26, 0.45],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.475] },
                material: Some("surface".into()),
                rig_group: None,
            },
            ComponentNode {
                id: "cap".into(),
                role: "cap".into(),
                parent: Some("shaft".into()),
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [0.48, 0.32, 0.30],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute { position: [0.0, 0.0, 0.85] },
                material: Some("surface".into()),
                rig_group: None,
            },
        ],
        ..ConstructionIr::default()
    }
}

fn compute_mesh_ground_truth(ir: &ConstructionIr) -> BenchGroundTruth {
    let (_, session) = plan_and_build(ir).expect("plan_and_build for mesh ground truth");
    let merged: PolyMesh = session.scene.merged_scene_mesh().expect("merged mesh");
    let bb = merged.aabb();
    let height = (bb.max.z - bb.min.z).max(1e-6);
    let width = (bb.max.x - bb.min.x).max(1e-6);
    let r4 = |v: f64| (v * 10000.0).round() / 10000.0;
    let aspect_ratio = r4(width / height);

    let mut slice_widths = Vec::new();
    for z_frac in [0.25_f64, 0.50_f64, 0.75_f64] {
        let sec = measure_section(&merged, MeasureAxis::Z, z_frac).expect("measure_section");
        slice_widths.push(BenchSliceGt {
            z_frac,
            width_ratio: r4(sec.span(MeasureAxis::X) / height),
        });
    }

    let mid_sec = measure_section(&merged, MeasureAxis::Z, 0.50).expect("mid section");
    let mut landmarks = BTreeMap::new();
    landmarks.insert("top".into(), [0.5, 1.0]);
    landmarks.insert("bottom".into(), [0.5, 0.0]);
    landmarks.insert(
        "mid_l".into(),
        [r4((mid_sec.min.x - bb.min.x) / width), 0.5],
    );
    landmarks.insert(
        "mid_r".into(),
        [r4((mid_sec.max.x - bb.min.x) / width), 0.5],
    );

    BenchGroundTruth {
        reference_height_m: r4(height),
        aspect_ratio,
        depth_ratio: None,
        slice_widths,
        landmarks,
    }
}

fn render_ir_png(
    renderer: &mut RigRenderer,
    ir: &ConstructionIr,
    eye: Vec3,
    target: Vec3,
    bg: [f32; 4],
    light: Vec3,
    out_path: &Path,
) {
    let scene = UnifiedScene::from_construction_ir(ir).expect("unified scene");
    let cam = Camera3D {
        eye,
        target,
        ..Camera3D::default()
    };
    let (_, rgba) = scene
        .render_frame_rgba(renderer, 480, 480, &cam, 0.0, bg, light.normalize())
        .expect("render png");
    let img: RgbaImage = ImageBuffer::from_raw(480, 480, rgba).expect("rgba image");
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).expect("create render parent");
    }
    img.save(out_path).expect("save benchmark png");
}

#[test]
fn perception_benchmark_manifest_loads_and_validates_schema() {
    let mp = manifest_path();
    assert!(
        mp.is_file(),
        "benchmarks/perception/manifest.json missing at {}",
        mp.display()
    );
    let raw = std::fs::read_to_string(&mp).expect("read manifest.json");
    let manifest: PerceptionManifest = serde_json::from_str(&raw).expect("parse manifest.json");
    assert_eq!(manifest.version, 1);
    assert!(
        manifest.engine_rendered_cases.len() >= 4,
        "expected >=4 engine-rendered cases, found {}",
        manifest.engine_rendered_cases.len()
    );
    let mut shapes = std::collections::BTreeSet::new();
    let mut has_non_organic = false;
    for c in &manifest.engine_rendered_cases {
        shapes.insert(c.shape.as_str());
        if c.category != "organic" {
            has_non_organic = true;
        }
        let img_abs = repo_root().join("benchmarks/perception").join(&c.image);
        assert!(
            img_abs.is_file(),
            "manifest image missing: {}",
            img_abs.display()
        );
        assert!(!c.ground_truth.slice_widths.is_empty());
        assert!(c.ground_truth.aspect_ratio > 0.0);
    }
    assert!(
        shapes.len() >= 3,
        "expected >=3 distinct shapes, found {:?}",
        shapes
    );
    assert!(has_non_organic, "expected at least one non-organic shape");
    for c in &manifest.real_photo_cases {
        let img_abs = repo_root().join("benchmarks/perception").join(&c.image);
        assert!(
            img_abs.is_file(),
            "real_photo_cases image missing: {}",
            img_abs.display()
        );
        if let Some(side) = &c.side_image {
            let side_abs = repo_root().join("benchmarks/perception").join(side);
            assert!(
                side_abs.is_file(),
                "real_photo_cases side_image missing: {}",
                side_abs.display()
            );
        }
        assert!(!c.ground_truth.slice_widths.is_empty());
        assert!(c.ground_truth.aspect_ratio > 0.0);
    }
}

#[test]
#[ignore]
fn generate_perception_benchmark_dataset() {
    let bench_dir = repo_root().join("benchmarks/perception");
    let renders_dir = bench_dir.join("renders");
    std::fs::create_dir_all(&renders_dir).expect("create renders dir");

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");

    let head_ir = make_head_form_ir(0.74, 0.70);
    let head_gt = compute_mesh_ground_truth(&head_ir);

    let vessel_ir = make_tapered_vessel_ir(0.30);
    let vessel_gt = compute_mesh_ground_truth(&vessel_ir);

    let pylon_ir = make_stepped_pylon_ir();
    let pylon_gt = compute_mesh_ground_truth(&pylon_ir);

    let default_tol = BenchTolerances {
        aspect_ratio: 0.08,
        slice_width: 0.08,
        landmark: 0.08,
    };

    let specs = vec![
        (
            "head_front_dark",
            "head_form",
            "organic",
            "front_level_dark_bg_key_left",
            &head_ir,
            &head_gt,
            Vec3::new(0.0, 0.0, 0.62),
            Vec3::new(0.0, 0.0, 0.0),
            [0.08, 0.10, 0.14, 1.0],
            Vec3::new(0.45, 0.65, 0.75),
        ),
        (
            "head_3q_light",
            "head_form",
            "organic",
            "three_quarter_light_bg_rim_right",
            &head_ir,
            &head_gt,
            Vec3::new(0.28, 0.08, 0.56),
            Vec3::new(0.0, 0.0, 0.0),
            [0.84, 0.86, 0.90, 1.0],
            Vec3::new(-0.50, 0.85, 0.35),
        ),
        (
            "vessel_front_dark",
            "tapered_vessel",
            "non_organic_loft",
            "front_level_navy_bg_top_key",
            &vessel_ir,
            &vessel_gt,
            Vec3::new(0.0, 0.50, 2.35),
            Vec3::new(0.0, 0.50, 0.0),
            [0.05, 0.07, 0.11, 1.0],
            Vec3::new(0.30, 0.85, 0.55),
        ),
        (
            "vessel_elev_warm",
            "tapered_vessel",
            "non_organic_loft",
            "elevated_warm_bg_side_raking",
            &vessel_ir,
            &vessel_gt,
            Vec3::new(0.45, 0.85, 2.25),
            Vec3::new(0.0, 0.50, 0.0),
            [0.76, 0.74, 0.70, 1.0],
            Vec3::new(0.90, 0.30, 0.20),
        ),
        (
            "pylon_front_neutral",
            "stepped_pylon",
            "non_organic_cad",
            "front_level_neutral_bg_left_key",
            &pylon_ir,
            &pylon_gt,
            Vec3::new(0.0, 0.50, 2.35),
            Vec3::new(0.0, 0.50, 0.0),
            [0.18, 0.20, 0.24, 1.0],
            Vec3::new(-0.60, 0.60, 0.65),
        ),
        (
            "pylon_3q_bright",
            "stepped_pylon",
            "non_organic_cad",
            "elevated_3q_bright_bg_low_fill",
            &pylon_ir,
            &pylon_gt,
            Vec3::new(0.85, 0.80, 2.15),
            Vec3::new(0.0, 0.50, 0.0),
            [0.88, 0.89, 0.91, 1.0],
            Vec3::new(0.35, 0.25, 0.90),
        ),
    ];

    let mut cases = Vec::new();
    for (id, shape, category, condition, ir, gt, eye, target, bg, light) in specs {
        let rel_img = format!("renders/{id}.png");
        render_ir_png(
            &mut renderer,
            ir,
            eye,
            target,
            bg,
            light,
            &bench_dir.join(&rel_img),
        );
        cases.push(BenchCase {
            id: id.to_string(),
            shape: shape.to_string(),
            category: category.to_string(),
            condition: condition.to_string(),
            image: rel_img,
            side_image: None,
            ground_truth_source: "geometry::measure on 3D PolyMesh (not image pixels)".into(),
            ground_truth: gt.clone(),
            tolerance: default_tol.clone(),
        });
    }

    let manifest = PerceptionManifest {
        version: 1,
        tolerance_policy: "Confirmed baseline thresholds (0.08 across aspect_ratio, slice_width, landmark; confirmed by Julio on 2027-01-02)".into(),
        real_photo_status: "0, menunggu gambar dari Julio".into(),
        engine_rendered_cases: cases,
        real_photo_cases: vec![],
    };

    let out_json = serde_json::to_string_pretty(&manifest).expect("serialize manifest");
    std::fs::write(manifest_path(), format!("{out_json}\n")).expect("write manifest.json");
    println!(
        "Generated {} engine-rendered perception benchmark cases into {}",
        manifest.engine_rendered_cases.len(),
        bench_dir.display()
    );
}

#[tokio::test]
#[ignore]
async fn run_perception_benchmark_and_critic_loop() {
    let bench_dir = repo_root().join("benchmarks/perception");
    let raw = std::fs::read_to_string(manifest_path()).expect("read manifest.json");
    let manifest: PerceptionManifest = serde_json::from_str(&raw).expect("parse manifest.json");

    let all_cases: Vec<&BenchCase> = manifest
        .engine_rendered_cases
        .iter()
        .chain(manifest.real_photo_cases.iter())
        .collect();
    assert!(
        !all_cases.is_empty(),
        "perception benchmark must execute > 0 cases"
    );

    println!(
        "PERCEPTION_BENCH_COUNTS | engine_rendered={} | real_photo={} ({})",
        manifest.engine_rendered_cases.len(),
        manifest.real_photo_cases.len(),
        manifest.real_photo_status
    );
    println!("| case | metric | measured | ground_truth | error | tol | status |");
    println!("|---|---|---:|---:|---:|---:|:---:|");

    let ws = bench_dir.to_string_lossy().to_string();
    let mut cases_run = 0usize;
    let mut total_checks = 0usize;
    let mut passed_checks = 0usize;

    for c in &all_cases {
        let fracs: Vec<f64> = c.ground_truth.slice_widths.iter().map(|s| s.z_frac).collect();
        let mut req = json!({
            "action": "measure_reference",
            "inputPath": c.image,
            "referenceHeightM": c.ground_truth.reference_height_m,
            "sliceFracs": fracs
        });
        if let Some(side) = &c.side_image {
            req["sideImagePath"] = json!(side);
        }
        let res = execute_rig_studio(&ws, &req).await;
        assert_eq!(res["ok"], true, "measure_reference failed on {}: {res:?}", c.id);
        cases_run += 1;

        let doc = &res["measureDoc"];
        let m_ar = doc["aspectRatio"].as_f64().unwrap_or(0.0);
        let ar_err = m_ar - c.ground_truth.aspect_ratio;
        let ar_ok = ar_err.abs() <= c.tolerance.aspect_ratio;
        total_checks += 1;
        if ar_ok {
            passed_checks += 1;
        }
        println!(
            "| {} | aspect_ratio | {:.4} | {:.4} | {:+.4} | {:.2} | {} |",
            c.id,
            m_ar,
            c.ground_truth.aspect_ratio,
            ar_err,
            c.tolerance.aspect_ratio,
            if ar_ok { "PASS" } else { "FAIL" }
        );

        if let Some(gt_dr) = c.ground_truth.depth_ratio {
            let m_dr = doc["depthRatio"].as_f64().unwrap_or(0.0);
            let dr_err = m_dr - gt_dr;
            let dr_ok = dr_err.abs() <= c.tolerance.aspect_ratio;
            total_checks += 1;
            if dr_ok {
                passed_checks += 1;
            }
            println!(
                "| {} | depth_ratio | {:.4} | {:.4} | {:+.4} | {:.2} | {} |",
                c.id,
                m_dr,
                gt_dr,
                dr_err,
                c.tolerance.aspect_ratio,
                if dr_ok { "PASS" } else { "FAIL" }
            );
        }

        let m_slices = doc["sliceWidths"].as_array().cloned().unwrap_or_default();
        for gt_s in &c.ground_truth.slice_widths {
            let found = m_slices
                .iter()
                .find(|s| {
                    s["zFrac"]
                        .as_f64()
                        .is_some_and(|z| (z - gt_s.z_frac).abs() < 1e-3)
                })
                .and_then(|s| s["widthRatio"].as_f64())
                .unwrap_or(0.0);
            let err = found - gt_s.width_ratio;
            let ok = err.abs() <= c.tolerance.slice_width;
            total_checks += 1;
            if ok {
                passed_checks += 1;
            }
            println!(
                "| {} | slice_w@{:.2} | {:.4} | {:.4} | {:+.4} | {:.2} | {} |",
                c.id,
                gt_s.z_frac,
                found,
                gt_s.width_ratio,
                err,
                c.tolerance.slice_width,
                if ok { "PASS" } else { "FAIL" }
            );
        }

        if let Some(mid_s) = m_slices.iter().find(|s| {
            s["zFrac"].as_f64().is_some_and(|z| (z - 0.50).abs() < 1e-3)
        }) {
            let mid_w = mid_s["widthRatio"].as_f64().unwrap_or(0.0);
            let mid_cx_off = mid_s["centerXOffset"].as_f64().unwrap_or(0.0);
            if m_ar > 1e-6 {
                let cx = 0.5 + mid_cx_off / m_ar;
                let hw = (mid_w / m_ar) * 0.5;
                let derived = [("mid_l", [cx - hw, 0.5]), ("mid_r", [cx + hw, 0.5])];
                for (lm_name, meas_pt) in derived {
                    if let Some(&gt_pt) = c.ground_truth.landmarks.get(lm_name) {
                        let dx = meas_pt[0] - gt_pt[0];
                        let dy = meas_pt[1] - gt_pt[1];
                        let dist = (dx * dx + dy * dy).sqrt();
                        let ok = dist <= c.tolerance.landmark;
                        total_checks += 1;
                        if ok {
                            passed_checks += 1;
                        }
                        println!(
                            "| {} | lm:{} | ({:.3},{:.3}) | ({:.3},{:.3}) | {:.4} | {:.2} | {} |",
                            c.id,
                            lm_name,
                            meas_pt[0],
                            meas_pt[1],
                            gt_pt[0],
                            gt_pt[1],
                            dist,
                            c.tolerance.landmark,
                            if ok { "PASS" } else { "FAIL" }
                        );
                    }
                }
            }
        }
    }

    assert!(cases_run > 0, "cases_run must be > 0");
    println!(
        "PERCEPTION_BENCH_SUMMARY | cases_run={} | checks_passed={}/{}",
        cases_run, passed_checks, total_checks
    );

    let tmp = std::env::temp_dir().join("aetheria_k3_critic_loop");
    let _ = std::fs::create_dir_all(&tmp);
    let tmp_ws = tmp.to_string_lossy().to_string();
    let mut renderer = RigRenderer::new().expect("headless RigRenderer for critic loop");

    let ref_vessel_src = bench_dir.join("renders/vessel_front_dark.png");
    std::fs::copy(&ref_vessel_src, tmp.join("ref_vessel.png")).expect("copy ref vessel");
    let v_eye = Vec3::new(0.0, 0.50, 2.35);
    let v_tgt = Vec3::new(0.0, 0.50, 0.0);
    let v_bg = [0.05, 0.07, 0.11, 1.0];
    let v_light = Vec3::new(0.30, 0.85, 0.55);

    let initial_mid_rx = 0.15_f64;
    let vessel_before_ir = make_tapered_vessel_ir(initial_mid_rx);
    render_ir_png(
        &mut renderer,
        &vessel_before_ir,
        v_eye,
        v_tgt,
        v_bg,
        v_light,
        &tmp.join("vessel_before.png"),
    );
    let crit_v_before = execute_rig_studio(
        &tmp_ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref_vessel.png",
            "renderPath": "vessel_before.png"
        }),
    )
    .await;
    let v_slice50_delta = crit_v_before["critic"]["sliceDeltas"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|s| s["zFrac"].as_f64().is_some_and(|z| (z - 0.50).abs() < 1e-3))
                .and_then(|s| s["delta"].as_f64())
        })
        .unwrap_or(0.0);
    let corrected_mid_rx = (initial_mid_rx - 0.5 * v_slice50_delta).clamp(0.05, 0.60);
    let vessel_after_ir = make_tapered_vessel_ir(corrected_mid_rx);
    render_ir_png(
        &mut renderer,
        &vessel_after_ir,
        v_eye,
        v_tgt,
        v_bg,
        v_light,
        &tmp.join("vessel_after.png"),
    );
    let crit_v_after = execute_rig_studio(
        &tmp_ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref_vessel.png",
            "renderPath": "vessel_after.png"
        }),
    )
    .await;

    println!(
        "CRITIC_LOOP | tapered_vessel | before: iou={:.3}, aspect_d={:+.3}, max_slice_err={:.3}, passed={} (mid_rx={:.3}) -> after(1 iter): iou={:.3}, aspect_d={:+.3}, max_slice_err={:.3}, passed={} (mid_rx={:.3})",
        crit_v_before["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
        crit_v_before["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
        crit_v_before["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
        crit_v_before["critic"]["passed"],
        initial_mid_rx,
        crit_v_after["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
        crit_v_after["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
        crit_v_after["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
        crit_v_after["critic"]["passed"],
        corrected_mid_rx
    );

    let ref_head_src = bench_dir.join("renders/head_front_dark.png");
    std::fs::copy(&ref_head_src, tmp.join("ref_head.png")).expect("copy ref head");
    let h_eye = Vec3::new(0.0, 0.0, 0.62);
    let h_tgt = Vec3::new(0.0, 0.0, 0.0);
    let h_bg = [0.08, 0.10, 0.14, 1.0];
    let h_light = Vec3::new(0.45, 0.65, 0.75);

    let init_wr = 1.12_f64;
    let init_jw = 0.98_f64;
    let head_before_ir = make_head_form_ir(init_wr, init_jw);
    render_ir_png(
        &mut renderer,
        &head_before_ir,
        h_eye,
        h_tgt,
        h_bg,
        h_light,
        &tmp.join("head_before.png"),
    );
    let crit_h_before = execute_rig_studio(
        &tmp_ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref_head.png",
            "renderPath": "head_before.png"
        }),
    )
    .await;
    let h_aspect_delta = crit_h_before["critic"]["aspectDelta"].as_f64().unwrap_or(0.0);
    let h_jaw_delta = crit_h_before["critic"]["sliceDeltas"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|s| s["zFrac"].as_f64().is_some_and(|z| (z - 0.30).abs() < 1e-3))
                .and_then(|s| s["delta"].as_f64())
        })
        .unwrap_or(0.0);
    let corr_wr = (init_wr - h_aspect_delta).clamp(0.45, 1.30);
    let corr_jw = (init_jw - h_jaw_delta).clamp(0.40, 1.05);
    let head_after_ir = make_head_form_ir(corr_wr, corr_jw);
    render_ir_png(
        &mut renderer,
        &head_after_ir,
        h_eye,
        h_tgt,
        h_bg,
        h_light,
        &tmp.join("head_after.png"),
    );
    let crit_h_after = execute_rig_studio(
        &tmp_ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref_head.png",
            "renderPath": "head_after.png"
        }),
    )
    .await;

    println!(
        "CRITIC_LOOP | head_form | before: iou={:.3}, aspect_d={:+.3}, max_slice_err={:.3}, passed={} (wr={:.3}, jw={:.3}) -> after(1 iter): iou={:.3}, aspect_d={:+.3}, max_slice_err={:.3}, passed={} (wr={:.3}, jw={:.3})",
        crit_h_before["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
        crit_h_before["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
        crit_h_before["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
        crit_h_before["critic"]["passed"],
        init_wr,
        init_jw,
        crit_h_after["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
        crit_h_after["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
        crit_h_after["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
        crit_h_after["critic"]["passed"],
        corr_wr,
        corr_jw
    );

    if let Ok(ev_dir) = std::env::var("AETHERIA_K3_EVIDENCE_DIR") {
        let ev = PathBuf::from(ev_dir);
        let _ = std::fs::create_dir_all(&ev);
        for (name, r_p, b_p, a_p) in [
            (
                "vessel",
                tmp.join("ref_vessel.png"),
                tmp.join("vessel_before.png"),
                tmp.join("vessel_after.png"),
            ),
            (
                "head",
                tmp.join("ref_head.png"),
                tmp.join("head_before.png"),
                tmp.join("head_after.png"),
            ),
        ] {
            let im_r = image::open(&r_p).expect("open r").to_rgba8();
            let im_b = image::open(&b_p).expect("open b").to_rgba8();
            let im_a = image::open(&a_p).expect("open a").to_rgba8();
            let (w, h) = im_r.dimensions();
            let d = 6u32;
            let mut strip = RgbaImage::from_pixel(w * 3 + d * 2, h, Rgba([88, 96, 112, 255]));
            for y in 0..h {
                for x in 0..w {
                    strip.put_pixel(x, y, *im_r.get_pixel(x, y));
                    strip.put_pixel(w + d + x, y, *im_b.get_pixel(x, y));
                    strip.put_pixel(w * 2 + d * 2 + x, y, *im_a.get_pixel(x, y));
                }
            }
            strip
                .save(ev.join(format!("k3_critic_{name}_ref_before_after.png")))
                .expect("save critic strip");
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
#[ignore]
async fn render_construction_ir_json_from_env() {
    let ir_path = std::env::var("AETHERIA_IR_JSON").expect("set AETHERIA_IR_JSON");
    let out_dir = PathBuf::from(std::env::var("AETHERIA_OUT_DIR").expect("set AETHERIA_OUT_DIR"));
    std::fs::create_dir_all(&out_dir).expect("create out_dir");

    let raw = std::fs::read_to_string(&ir_path).expect("read IR json");
    let ir: ConstructionIr = serde_json::from_str(&raw).expect("parse ConstructionIr json");
    let scene = UnifiedScene::from_construction_ir(&ir).expect("build UnifiedScene from IR");

    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut total_verts = 0usize;
    let mut total_faces = 0usize;
    for name in scene.session.part_names() {
        if let Ok(poly) = scene.session.get_poly_part(&name) {
            total_verts += poly.verts.len();
            total_faces += poly.faces.len();
            let bb = poly.aabb();
            min_z = min_z.min(bb.min.z);
            max_z = max_z.max(bb.max.z);
        }
    }
    let height = (max_z - min_z).max(0.1) as f32;
    let mid_y = ((min_z + max_z) * 0.5) as f32;
    let dist = height * 1.72;
    println!(
        "IR_BUILD_SUMMARY | parts={} verts={} faces={} z=[{:.3},{:.3}] height={:.3}",
        scene.session.part_names().len(),
        total_verts,
        total_faces,
        min_z,
        max_z,
        height
    );

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");
    let bg = [0.97_f32, 0.975, 0.985, 1.0];
    let views = [
        (
            "front",
            Vec3::new(0.0, mid_y, dist),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.35, 0.65, 0.72),
        ),
        (
            "back",
            Vec3::new(0.0, mid_y, -dist),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(-0.35, 0.65, -0.72),
        ),
        (
            "side",
            Vec3::new(dist, mid_y, 0.0),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.65, 0.65, 0.45),
        ),
        (
            "three_quarter",
            Vec3::new(dist * 0.56, mid_y + height * 0.14, dist * 0.84),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.45, 0.72, 0.65),
        ),
    ];

    for (label, eye, target, light) in views {
        let cam = Camera3D {
            eye,
            target,
            ..Camera3D::default()
        };
        let (_, rgba) = scene
            .render_frame_rgba(&mut renderer, 640, 640, &cam, 0.0, bg, light.normalize())
            .expect("render view");
        let img: RgbaImage = ImageBuffer::from_raw(640, 640, rgba).expect("rgba image");
        img.save(out_dir.join(format!("{label}.png")))
            .expect("save view png");
    }

    let ws = out_dir.to_string_lossy().to_string();
    for (env_key, render_file, tag) in [
        ("AETHERIA_REF_FRONT", "front.png", "FRONT"),
        ("AETHERIA_REF_SIDE", "side.png", "SIDE"),
    ] {
        if let Ok(ref_src) = std::env::var(env_key) {
            let ref_copy = format!("ref_{}.png", tag.to_ascii_lowercase());
            std::fs::copy(&ref_src, out_dir.join(&ref_copy)).expect("copy ref image");
            let crit = execute_rig_studio(
                &ws,
                &json!({
                    "action": "critique_render",
                    "referencePath": ref_copy,
                    "renderPath": render_file
                }),
            )
            .await;
            println!(
                "CRITIC_{tag} | iou={:.3} aspect_d={:+.3} max_slice_err={:.3} passed={} slices={}",
                crit["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
                crit["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
                crit["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
                crit["critic"]["passed"],
                crit["critic"]["sliceDeltas"]
            );
        }
    }
}

