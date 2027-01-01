use scene_core::construction::{
    plan_and_build, ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec, PackRef,
    PrimitiveKind, RoleBinding, SpatialRelation, ToleranceLevel,
};
use std::collections::BTreeMap;

fn mat_map(entries: &[(&str, [f64; 3], f64, f64)]) -> BTreeMap<String, MaterialSpec> {
    let mut m = BTreeMap::new();
    for &(name, color, metallic, roughness) in entries {
        m.insert(
            name.to_string(),
            MaterialSpec {
                color,
                metallic,
                roughness,
                alpha: 1.0,
                double_sided: false,
            },
        );
    }
    m
}

fn box_part(id: &str, role: &str, dims: [f64; 3], pos: [f64; 3], mat: &str) -> ComponentNode {
    ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: None,
        geometry: GeometryIntent::Primitive {
            primitive: PrimitiveKind::Box,
            dims,
            segments: None,
        },
        modifiers: vec![],
        placement: SpatialRelation::Absolute { position: pos },
        material: Some(mat.into()),
        rig_group: None,
    }
}

fn cyl_part(id: &str, role: &str, r: f64, h: f64, pos: [f64; 3], mat: &str) -> ComponentNode {
    ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: None,
        geometry: GeometryIntent::Primitive {
            primitive: PrimitiveKind::Cylinder,
            dims: [r * 2.0, r * 2.0, h],
            segments: Some(16),
        },
        modifiers: vec![],
        placement: SpatialRelation::Absolute { position: pos },
        material: Some(mat.into()),
        rig_group: None,
    }
}

fn sphere_part(id: &str, role: &str, r: f64, pos: [f64; 3], mat: &str) -> ComponentNode {
    ComponentNode {
        id: id.into(),
        role: role.into(),
        parent: None,
        geometry: GeometryIntent::Primitive {
            primitive: PrimitiveKind::Sphere,
            dims: [r * 2.0, r * 2.0, r * 2.0],
            segments: Some(16),
        },
        modifiers: vec![],
        placement: SpatialRelation::Absolute { position: pos },
        material: Some(mat.into()),
        rig_group: None,
    }
}

fn build_table_ir(leg_fr_h: f64, top_gap: f64) -> ConstructionIr {
    let leg_h = 0.72;
    let mut role_map = BTreeMap::new();
    role_map.insert("top".into(), RoleBinding::Single("tabletop".into()));
    role_map.insert("leg_fl".into(), RoleBinding::Single("leg_fl".into()));
    role_map.insert("leg_fr".into(), RoleBinding::Single("leg_fr".into()));
    role_map.insert("leg_bl".into(), RoleBinding::Single("leg_bl".into()));
    role_map.insert("leg_br".into(), RoleBinding::Single("leg_br".into()));
    role_map.insert(
        "legs".into(),
        RoleBinding::Group(vec![
            "leg_fl".into(),
            "leg_fr".into(),
            "leg_bl".into(),
            "leg_br".into(),
        ]),
    );

    ConstructionIr {
        object_id: "oak_table".into(),
        description: "Four-legged hard-surface table".into(),
        overall_bounds: Some([1.40, 0.80, 0.77]),
        overall_bounds_tolerance: Some([0.85, 1.15]),
        materials: mat_map(&[("oak", [0.58, 0.39, 0.22], 0.05, 0.55)]),
        packs: vec![PackRef {
            name: "table".into(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: vec![
            box_part("leg_fl", "leg", [0.06, 0.06, leg_h], [-0.58, -0.30, leg_h * 0.5], "oak"),
            box_part("leg_fr", "leg", [0.06, 0.06, leg_fr_h], [0.58, -0.30, leg_fr_h * 0.5], "oak"),
            box_part("leg_bl", "leg", [0.06, 0.06, leg_h], [-0.58, 0.30, leg_h * 0.5], "oak"),
            box_part("leg_br", "leg", [0.06, 0.06, leg_h], [0.58, 0.30, leg_h * 0.5], "oak"),
            box_part(
                "tabletop",
                "top",
                [1.40, 0.80, 0.05],
                [0.0, 0.0, leg_h + 0.025 + top_gap],
                "oak",
            ),
        ],
        ..ConstructionIr::default()
    }
}

fn build_skeleton_ir(left_rib_count: usize, humerus_l_len: f64, clav_l_gap: f64) -> ConstructionIr {
    let mut comps = Vec::new();
    let mut ribs_l_names = Vec::new();
    let mut ribs_r_names = Vec::new();

    comps.push(sphere_part("cranium", "head", 0.115, [0.0, 0.0, 1.635], "bone"));
    comps.push(cyl_part("spine", "spine", 0.022, 0.62, [0.0, 0.03, 1.18], "bone"));
    comps.push(box_part("sternum", "sternum", [0.045, 0.022, 0.20], [0.0, -0.075, 1.32], "bone"));
    comps.push(box_part("pelvis", "pelvis", [0.28, 0.12, 0.14], [0.0, 0.0, 0.89], "bone"));

    for i in 0..left_rib_count {
        let name = format!("rib_l_{i}");
        let z = 1.12 + (i as f64) * 0.024;
        comps.push(box_part(&name, "rib", [0.13, 0.014, 0.014], [-0.085, -0.03, z], "bone"));
        ribs_l_names.push(name);
    }
    for i in 0..12 {
        let name = format!("rib_r_{i}");
        let z = 1.12 + (i as f64) * 0.024;
        comps.push(box_part(&name, "rib", [0.13, 0.014, 0.014], [0.085, -0.03, z], "bone"));
        ribs_r_names.push(name);
    }

    comps.push(box_part(
        "clavicle_l",
        "clavicle",
        [0.14, 0.018, 0.018],
        [-0.09 - clav_l_gap, -0.065, 1.42],
        "bone",
    ));
    comps.push(box_part(
        "clavicle_r",
        "clavicle",
        [0.14, 0.018, 0.018],
        [0.09, -0.065, 1.42],
        "bone",
    ));

    let hum_top = 1.41;
    let hum_r_len = 0.33;
    comps.push(cyl_part(
        "humerus_l",
        "arm",
        0.020,
        humerus_l_len,
        [-0.21, 0.0, hum_top - humerus_l_len * 0.5],
        "bone",
    ));
    comps.push(cyl_part(
        "humerus_r",
        "arm",
        0.020,
        hum_r_len,
        [0.21, 0.0, hum_top - hum_r_len * 0.5],
        "bone",
    ));

    comps.push(cyl_part("femur_l", "leg", 0.025, 0.44, [-0.10, 0.0, 0.65], "bone"));
    comps.push(cyl_part("femur_r", "leg", 0.025, 0.44, [0.10, 0.0, 0.65], "bone"));
    comps.push(cyl_part("tibia_l", "leg", 0.022, 0.43, [-0.10, 0.0, 0.215], "bone"));
    comps.push(cyl_part("tibia_r", "leg", 0.022, 0.43, [0.10, 0.0, 0.215], "bone"));

    let mut role_map = BTreeMap::new();
    for &r in &[
        "cranium",
        "sternum",
        "pelvis",
        "clavicle_l",
        "clavicle_r",
        "humerus_l",
        "humerus_r",
        "femur_l",
        "femur_r",
        "tibia_l",
        "tibia_r",
    ] {
        role_map.insert(r.into(), RoleBinding::Single(r.into()));
    }
    role_map.insert("ribs_l".into(), RoleBinding::Group(ribs_l_names));
    role_map.insert("ribs_r".into(), RoleBinding::Group(ribs_r_names));

    ConstructionIr {
        object_id: "anatomical_skeleton".into(),
        description: "Proportional skeletal rig assembly".into(),
        overall_bounds: Some([0.46, 0.24, 1.75]),
        overall_bounds_tolerance: Some([0.80, 1.25]),
        materials: mat_map(&[("bone", [0.88, 0.84, 0.74], 0.04, 0.62)]),
        packs: vec![PackRef {
            name: "skeleton".into(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: comps,
        ..ConstructionIr::default()
    }
}

fn build_humanoid_ir(arm_l_len: f64, arm_r_len: f64) -> ConstructionIr {
    let mut role_map = BTreeMap::new();
    for &r in &["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"] {
        role_map.insert(r.into(), RoleBinding::Single(r.into()));
    }

    ConstructionIr {
        object_id: "generic_humanoid".into(),
        description: "Generic parametric humanoid assembly".into(),
        overall_bounds: Some([0.56, 0.26, 1.75]),
        overall_bounds_tolerance: Some([0.75, 1.30]),
        materials: mat_map(&[
            ("skin", [0.80, 0.60, 0.48], 0.02, 0.55),
            ("suit", [0.22, 0.34, 0.52], 0.05, 0.72),
        ]),
        packs: vec![PackRef {
            name: "humanoid".into(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: vec![
            sphere_part("head", "head", 0.115, [0.0, 0.0, 1.635], "skin"),
            box_part("torso", "torso", [0.42, 0.22, 0.64], [0.0, 0.0, 1.16], "suit"),
            cyl_part("arm_l", "arm", 0.045, arm_l_len, [-0.26, 0.0, 1.44 - arm_l_len * 0.5], "suit"),
            cyl_part("arm_r", "arm", 0.045, arm_r_len, [0.26, 0.0, 1.44 - arm_r_len * 0.5], "suit"),
            cyl_part("leg_l", "leg", 0.065, 0.84, [-0.11, 0.0, 0.42], "suit"),
            cyl_part("leg_r", "leg", 0.065, 0.84, [0.11, 0.0, 0.42], "suit"),
        ],
        ..ConstructionIr::default()
    }
}

fn build_quadruped_ir(leg_fl_h: f64, leg_fl_z0: f64) -> ConstructionIr {
    let leg_h = 0.58;
    let mut role_map = BTreeMap::new();
    for &r in &["head", "torso", "leg_fl", "leg_fr", "leg_bl", "leg_br"] {
        role_map.insert(r.into(), RoleBinding::Single(r.into()));
    }
    role_map.insert(
        "legs".into(),
        RoleBinding::Group(vec![
            "leg_fl".into(),
            "leg_fr".into(),
            "leg_bl".into(),
            "leg_br".into(),
        ]),
    );

    ConstructionIr {
        object_id: "generic_quadruped".into(),
        description: "Generic four-legged quadruped assembly".into(),
        overall_bounds: Some([0.42, 1.38, 1.14]),
        overall_bounds_tolerance: Some([0.75, 1.30]),
        materials: mat_map(&[("coat", [0.46, 0.34, 0.24], 0.02, 0.78)]),
        packs: vec![PackRef {
            name: "quadruped".into(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: vec![
            box_part("torso", "torso", [0.34, 1.05, 0.36], [0.0, 0.0, 0.76], "coat"),
            sphere_part("head", "head", 0.12, [0.0, -0.60, 0.96], "coat"),
            cyl_part("leg_fl", "leg", 0.045, leg_fl_h, [-0.14, -0.40, leg_fl_z0 + leg_fl_h * 0.5], "coat"),
            cyl_part("leg_fr", "leg", 0.045, leg_h, [0.14, -0.40, leg_h * 0.5], "coat"),
            cyl_part("leg_bl", "leg", 0.045, leg_h, [-0.14, 0.40, leg_h * 0.5], "coat"),
            cyl_part("leg_br", "leg", 0.045, leg_h, [0.14, 0.40, leg_h * 0.5], "coat"),
        ],
        ..ConstructionIr::default()
    }
}

#[test]
fn table_pack_valid_passes_and_corrupted_fails_with_measured_vs_target() {
    let good = build_table_ir(0.72, 0.0);
    let (res_ok, _) = plan_and_build(&good).expect("valid table build");
    assert!(res_ok.overall_passed, "valid table failed: {:#?}", res_ok.constraint_results);
    assert!(res_ok.warnings.is_empty());

    let broken = build_table_ir(0.52, 0.08);
    let (res_bad, _) = plan_and_build(&broken).expect("broken table build");
    assert!(!res_bad.overall_passed);
    let ratio_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("leg_fr_vs_fl_height"))
        .expect("leg_fr_vs_fl_height");
    assert!(!ratio_r.passed);
    assert!((ratio_r.measured - (0.52 / 0.72)).abs() <= 1e-4);
    assert!(ratio_r.error < -0.20);
    let att_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("leg_fl_to_top"))
        .expect("leg_fl_to_top");
    assert!(!att_r.passed);
    assert!((att_r.measured - 0.08).abs() <= 1e-3);
}

#[test]
fn skeleton_pack_valid_passes_and_missing_rib_and_oversized_humerus_fail() {
    let good = build_skeleton_ir(12, 0.33, 0.0);
    let (res_ok, _) = plan_and_build(&good).expect("valid skeleton build");
    assert!(res_ok.overall_passed, "valid skeleton failed: {:#?}", res_ok.constraint_results);

    let broken = build_skeleton_ir(11, 0.66, 0.09);
    let (res_bad, _) = plan_and_build(&broken).expect("broken skeleton build");
    assert!(!res_bad.overall_passed);

    let rib_c = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("rib_count_l"))
        .expect("rib_count_l");
    assert!(!rib_c.passed);
    assert_eq!(rib_c.measured, 11.0);
    assert_eq!(rib_c.target_min, 12.0);
    assert_eq!(rib_c.error, -1.0);

    let hum_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("humerus_to_height"))
        .expect("humerus_to_height");
    assert!(!hum_r.passed);
    assert!(hum_r.measured > 0.35);

    let clav_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("clavicle_l_sternum"))
        .expect("clavicle_l_sternum");
    assert!(!clav_r.passed);
    assert!(clav_r.measured > 0.05);
}

#[test]
fn humanoid_pack_valid_passes_and_double_length_arm_fails() {
    let good = build_humanoid_ir(0.66, 0.66);
    let (res_ok, _) = plan_and_build(&good).expect("valid humanoid build");
    assert!(res_ok.overall_passed, "valid humanoid failed: {:#?}", res_ok.constraint_results);

    let broken = build_humanoid_ir(1.32, 0.66);
    let (res_bad, _) = plan_and_build(&broken).expect("broken humanoid build");
    assert!(!res_bad.overall_passed);

    let arm_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("arm_to_height"))
        .expect("arm_to_height");
    assert!(!arm_r.passed);
    assert!(arm_r.measured > 0.70, "expected arm ratio > 0.70, got {}", arm_r.measured);
    assert!(arm_r.error > 0.25);

    let sym_r = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("symmetry:arm_l:arm_r"))
        .expect("arm symmetry");
    assert!(!sym_r.passed);
    assert!(sym_r.measured > 0.50);
}

#[test]
fn quadruped_pack_valid_passes_and_floating_short_leg_fails() {
    let good = build_quadruped_ir(0.58, 0.0);
    let (res_ok, _) = plan_and_build(&good).expect("valid quadruped build");
    assert!(res_ok.overall_passed, "valid quadruped failed: {:#?}", res_ok.constraint_results);

    let broken = build_quadruped_ir(0.32, 0.14);
    let (res_bad, _) = plan_and_build(&broken).expect("broken quadruped build");
    assert!(!res_bad.overall_passed);

    let gnd = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("grounded:leg_fl"))
        .expect("grounded leg_fl");
    assert!(!gnd.passed);
    assert!((gnd.measured - 0.14).abs() <= 1e-3);

    let att = res_bad
        .constraint_results
        .iter()
        .find(|r| r.id.contains("leg_fl_to_torso"))
        .expect("leg_fl_to_torso");
    assert!(!att.passed);
    assert!(att.measured > 0.10);
}

#[test]
fn iterative_llm_correction_loop_converges_without_loosening_tolerances() {
    let mut leg_fr_h = 0.50_f64;
    let mut top_gap = 0.09_f64;
    let mut rounds = 0usize;
    loop {
        rounds += 1;
        let ir = build_table_ir(leg_fr_h, top_gap);
        let orig_packs = ir.packs.clone();
        let (res, _) = plan_and_build(&ir).expect("loop table build");
        assert_eq!(ir.packs, orig_packs);
        assert!(res.warnings.is_empty());
        if res.overall_passed {
            break;
        }
        assert!(rounds < 5, "table loop did not converge within 5 rounds: {:#?}", res.constraint_results);
        for cr in &res.constraint_results {
            if cr.passed {
                continue;
            }
            if cr.id.contains("leg_fr_vs_fl_height") {
                let target_mid = 0.5 * (cr.target_min + cr.target_max);
                leg_fr_h *= target_mid / cr.measured.max(1e-6);
            } else if cr.id.contains("leg_fl_to_top") {
                top_gap = (top_gap - cr.measured).max(0.0);
            }
        }
    }
    assert!(rounds >= 2 && rounds <= 5, "expected multi-round table convergence, got {rounds}");

    let mut left_ribs = 11usize;
    let mut hum_len = 0.66_f64;
    let mut clav_gap = 0.09_f64;
    let mut sk_rounds = 0usize;
    loop {
        sk_rounds += 1;
        let ir = build_skeleton_ir(left_ribs, hum_len, clav_gap);
        let (res, _) = plan_and_build(&ir).expect("loop skeleton build");
        assert!(res.warnings.is_empty());
        if res.overall_passed {
            break;
        }
        assert!(sk_rounds < 5, "skeleton loop did not converge within 5 rounds: {:#?}", res.constraint_results);
        for cr in &res.constraint_results {
            if cr.passed {
                continue;
            }
            if cr.id.contains("rib_count_l") && cr.error < 0.0 {
                left_ribs += (-cr.error).round() as usize;
            } else if cr.id.contains("humerus_to_height") {
                let target_mid = 0.5 * (cr.target_min + cr.target_max);
                hum_len *= target_mid / cr.measured.max(1e-6);
            } else if cr.id.contains("clavicle_l_sternum") {
                clav_gap = (clav_gap - cr.measured).max(0.0);
            }
        }
    }
    assert!(sk_rounds >= 2 && sk_rounds <= 5, "expected multi-round skeleton convergence, got {sk_rounds}");

    let mut arm_l = 1.32_f64;
    let mut arm_r = 0.66_f64;
    let mut h_rounds = 0usize;
    loop {
        h_rounds += 1;
        let ir = build_humanoid_ir(arm_l, arm_r);
        let (res, _) = plan_and_build(&ir).expect("loop humanoid build");
        assert!(res.warnings.is_empty());
        if res.overall_passed {
            break;
        }
        assert!(h_rounds < 5, "humanoid loop did not converge within 5 rounds: {:#?}", res.constraint_results);
        for cr in &res.constraint_results {
            if cr.passed {
                continue;
            }
            if cr.id.contains("arm_to_height") {
                let target_mid = 0.5 * (cr.target_min + cr.target_max);
                arm_l *= target_mid / cr.measured.max(1e-6);
                arm_r = arm_l;
            }
        }
    }
    assert!(h_rounds >= 2 && h_rounds <= 5, "expected multi-round humanoid convergence, got {h_rounds}");

    let mut q_leg_fl_h = 0.32_f64;
    let mut q_leg_fl_z = 0.14_f64;
    let mut q_rounds = 0usize;
    loop {
        q_rounds += 1;
        let ir = build_quadruped_ir(q_leg_fl_h, q_leg_fl_z);
        let orig_packs = ir.packs.clone();
        let (res, _) = plan_and_build(&ir).expect("loop quadruped build");
        assert_eq!(ir.packs, orig_packs);
        assert!(res.warnings.is_empty());
        if res.overall_passed {
            break;
        }
        assert!(q_rounds < 5, "quadruped loop did not converge within 5 rounds: {:#?}", res.constraint_results);
        for cr in &res.constraint_results {
            if cr.passed {
                continue;
            }
            if cr.id.contains("grounded:leg_fl") {
                q_leg_fl_z = (q_leg_fl_z - cr.measured).max(0.0);
            } else if cr.id.contains("leg_fl_to_torso") {
                q_leg_fl_h += cr.measured;
            }
        }
    }
    assert!(q_rounds >= 2 && q_rounds <= 5, "expected multi-round quadruped convergence, got {q_rounds}");
}

#[test]
#[ignore]
fn render_prompt46_before_after_evidence() {
    use glam::Vec3;
    use image::{ImageBuffer, Rgba, RgbaImage};
    use render_gpu::camera::Camera3D;
    use render_gpu::renderer::RigRenderer;
    use scene_core::unified_scene::UnifiedScene;

    let out_dir = std::env::var("AETHERIA_P46_RENDER_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("p46_evidence"));
    std::fs::create_dir_all(&out_dir).expect("create render dir");

    let mut renderer = RigRenderer::new().expect("headless wgpu RigRenderer");
    let bg = [0.11, 0.13, 0.17, 1.0];
    let light = Vec3::new(0.55, 0.85, 0.45).normalize();
    let w = 640u32;
    let h = 480u32;

    let cases: Vec<(&str, ConstructionIr, ConstructionIr, Vec3, Vec3)> = vec![
        (
            "table",
            build_table_ir(0.50, 0.09),
            build_table_ir(0.72, 0.0),
            Vec3::new(1.55, 1.15, 1.75),
            Vec3::new(0.0, 0.40, 0.0),
        ),
        (
            "skeleton",
            build_skeleton_ir(11, 0.66, 0.09),
            build_skeleton_ir(12, 0.31, 0.0),
            Vec3::new(0.85, 0.95, 2.85),
            Vec3::new(0.0, 0.88, 0.0),
        ),
        (
            "humanoid",
            build_humanoid_ir(1.32, 0.66),
            build_humanoid_ir(0.66, 0.66),
            Vec3::new(0.80, 0.95, 2.95),
            Vec3::new(0.0, 0.88, 0.0),
        ),
        (
            "quadruped",
            build_quadruped_ir(0.32, 0.14),
            build_quadruped_ir(0.58, 0.0),
            Vec3::new(1.45, 0.95, 1.65),
            Vec3::new(0.0, 0.48, 0.0),
        ),
    ];

    for (name, before_ir, after_ir, eye, target) in cases {
        let cam = Camera3D {
            eye,
            target,
            ..Camera3D::default()
        };
        let s_before = UnifiedScene::from_construction_ir(&before_ir).expect("before scene");
        let s_after = UnifiedScene::from_construction_ir(&after_ir).expect("after scene");

        let res_before = s_before.construction_result.as_ref().expect("before result");
        let res_after = s_after.construction_result.as_ref().expect("after result");

        println!("=== CATEGORY: {name} ===");
        println!(
            "BEFORE overall_passed={} ({}/{} passed)",
            res_before.overall_passed,
            res_before.constraint_results.iter().filter(|r| r.passed).count(),
            res_before.constraint_results.len()
        );
        for r in &res_before.constraint_results {
            println!(
                "  BEFORE | {} | {} | measured={:.4} | target=[{:.4}, {:.4}] | err={:+.4} | passed={}",
                r.id, r.kind, r.measured, r.target_min, r.target_max, r.error, r.passed
            );
        }
        println!(
            "AFTER overall_passed={} ({}/{} passed)",
            res_after.overall_passed,
            res_after.constraint_results.iter().filter(|r| r.passed).count(),
            res_after.constraint_results.len()
        );
        for r in &res_after.constraint_results {
            println!(
                "  AFTER  | {} | {} | measured={:.4} | target=[{:.4}, {:.4}] | err={:+.4} | passed={}",
                r.id, r.kind, r.measured, r.target_min, r.target_max, r.error, r.passed
            );
        }

        let (_, rgba_b) = s_before
            .render_frame_rgba(&mut renderer, w, h, &cam, 0.0, bg, light)
            .expect("render before");
        let (_, rgba_a) = s_after
            .render_frame_rgba(&mut renderer, w, h, &cam, 0.0, bg, light)
            .expect("render after");

        let img_b: RgbaImage = ImageBuffer::from_raw(w, h, rgba_b).expect("before img");
        let img_a: RgbaImage = ImageBuffer::from_raw(w, h, rgba_a).expect("after img");

        img_b
            .save(out_dir.join(format!("p46_{name}_before.png")))
            .expect("save before png");
        img_a
            .save(out_dir.join(format!("p46_{name}_after.png")))
            .expect("save after png");

        let divider = 6u32;
        let mut combined = RgbaImage::new(w * 2 + divider, h);
        for y in 0..h {
            for x in 0..w {
                combined.put_pixel(x, y, *img_b.get_pixel(x, y));
                combined.put_pixel(w + divider + x, y, *img_a.get_pixel(x, y));
            }
            for dx in 0..divider {
                combined.put_pixel(w + dx, y, Rgba([88, 96, 112, 255]));
            }
        }
        combined
            .save(out_dir.join(format!("p46_{name}_compare.png")))
            .expect("save compare png");
    }
}
