    use super::prelude::*;
    use super::*;
    use crate::print::profiles::{get_material, get_printer};
    use crate::core::boolean::{boolean_op, BoolOp};
    use crate::core::curves::make_extrude_2d_with_holes;
    use crate::core::ops::shell_solid;
    use crate::core::primitives::{make_box, make_cone, make_cylinder, make_extrude_2d};

    #[test]
    fn test_clean_box_passes_all_checks() {
        let mut box_m = make_box(40.0, 40.0, 20.0, 1);
        box_m.translate(Vec3::new(0.0, 0.0, 10.0));
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let rep = audit_mesh(&box_m, p1s, pla, &DfmOptions::default());
        assert!(rep.printable, "issues: {:?}", rep.issues);
        assert_eq!(rep.face_severities.len(), box_m.faces.len());
        assert_eq!(rep.checks["watertight"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["build_volume"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["overhangs"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["floating_islands"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["bridges"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["wall_thickness"], DfmCheckStatus::Pass);
        assert_eq!(rep.checks["bed_adhesion"], DfmCheckStatus::Pass);
        assert_eq!(rep.stats.thin_wall_face_count, 0);
        assert!((rep.stats.bed_contact_area_mm2 - 1600.0).abs() < 1e-4);
        assert!(rep.face_severities.contains(&FaceSeverity::BedContact));
    }

    #[test]
    fn test_open_non_watertight_mesh_fails_only_boundary_faces() {
        let mut m = make_box(30.0, 30.0, 20.0, 1);
        m.faces.pop(); // remove one side face
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();
        let rep = audit_mesh(&m, p1s, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(rep.checks["watertight"], DfmCheckStatus::Fail);
        // Bottom face (index 1 in make_box) has boundary edge? Actually 4 faces share edges with popped face,
        // while the opposite face (index 4 in make_box, left/front depending on popped) has NO boundary edges!
        let ok_count = rep
            .face_severities
            .iter()
            .filter(|&&s| s != FaceSeverity::Critical)
            .count();
        assert!(ok_count >= 1, "only boundary faces should be Critical");
    }

    #[test]
    fn test_build_volume_and_exclusion_zones() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let a1_mini = get_printer("bambu_a1_mini").unwrap();
        let h2d_dual = get_printer("bambu_h2d_dual").unwrap();
        let pla = get_material("PLA").unwrap();

        let big = make_box(300.0, 300.0, 50.0, 1);
        let rep_mini = audit_mesh(&big, a1_mini, pla, &DfmOptions::default());
        assert!(!rep_mini.printable);
        assert_eq!(rep_mini.checks["build_volume"], DfmCheckStatus::Fail);

        // 250x250 centered on 256x256 P1S spans x: 3..253, y: 3..253 -> hits front-left 18x28 cutter zone!
        let hit_cutter = make_box(250.0, 250.0, 20.0, 1);
        let rep_cutter = audit_mesh(&hit_cutter, p1s, pla, &DfmOptions::default());
        assert!(!rep_cutter.printable);
        assert_eq!(rep_cutter.checks["build_volume"], DfmCheckStatus::Fail);
        assert!(rep_cutter
            .issues
            .iter()
            .any(|i| i.message.contains("exclusion zone")));

        // 280x280 centered in H2D dual (300x320 usable with [25, 0] offset) -> x: 35..315, clears both 0..25 and 325..350
        let ok_h2d = make_box(280.0, 280.0, 20.0, 1);
        let rep_h2d_ok = audit_mesh(&ok_h2d, h2d_dual, pla, &DfmOptions::default());
        assert_eq!(rep_h2d_ok.checks["build_volume"], DfmCheckStatus::Pass);

        let bad_h2d = make_box(310.0, 280.0, 20.0, 1);
        let rep_h2d_bad = audit_mesh(&bad_h2d, h2d_dual, pla, &DfmOptions::default());
        assert_eq!(rep_h2d_bad.checks["build_volume"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_overhangs_sine_convention_and_sls_skip() {
        let a1 = get_printer("bambu_a1").unwrap(); // 45 deg
        let mk4s = get_printer("prusa_mk4s").unwrap(); // 55 deg
        let fuse = get_printer("formlabs_fuse_1p").unwrap(); // SLS 90 deg
        let pla = get_material("PLA").unwrap(); // 50 deg -> effective min(45, 50) = 45 on A1, min(55, 50) = 50 on MK4S
        let pa12 = get_material("SLS_PA12").unwrap();

        // Inverted frustum flaring out by 70 deg from vertical: dr = h * tan(70 deg)
        let h = 20.0;
        let r_bot = 10.0;
        let r_top = r_bot + h * 70.0f64.to_radians().tan();
        let steep = make_cone(r_bot, r_top, h, 32, 1);

        let rep_a1 = audit_mesh(&steep, a1, pla, &DfmOptions::default());
        assert_eq!(rep_a1.checks["overhangs"], DfmCheckStatus::Fail);
        assert!(rep_a1.stats.overhang_area_mm2 > 100.0);

        // Gentle 35 deg flare passes A1 (45 deg limit)
        let r_top_gentle = r_bot + h * 35.0f64.to_radians().tan();
        let gentle = make_cone(r_bot, r_top_gentle, h, 32, 1);
        let rep_gentle = audit_mesh(&gentle, a1, pla, &DfmOptions::default());
        assert_eq!(rep_gentle.checks["overhangs"], DfmCheckStatus::Pass);

        // 48 deg flare fails A1 (45 deg) but passes MK4S with explicit 55 deg printer limit
        let r_top_48 = r_bot + h * 48.0f64.to_radians().tan();
        let mid_cone = make_cone(r_bot, r_top_48, h, 32, 1);
        let opts_55 = DfmOptions {
            overhang_deg: Some(55.0),
            ..Default::default()
        };
        assert_eq!(
            audit_mesh(&mid_cone, mk4s, pla, &opts_55).checks["overhangs"],
            DfmCheckStatus::Pass
        );

        // SLS skips overhang limits
        let rep_sls = audit_mesh(&steep, fuse, pa12, &DfmOptions::default());
        assert_eq!(rep_sls.checks["overhangs"], DfmCheckStatus::Pass);
    }

    #[test]
    fn test_floating_islands_and_nested_hole_detection() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // 1. Disconnected floating box above grounded box
        let mut grounded = make_box(40.0, 40.0, 20.0, 1);
        grounded.translate(Vec3::new(0.0, 0.0, 10.0));
        let mut floating = make_box(12.0, 12.0, 10.0, 2);
        floating.translate(Vec3::new(0.0, 0.0, 30.0)); // z: 25..35, detached
        let mut combined = grounded.clone();
        combined.append_mesh(&floating);
        let rep1 = audit_mesh(&combined, p1s, pla, &DfmOptions::default());
        assert!(!rep1.printable);
        assert_eq!(rep1.checks["floating_islands"], DfmCheckStatus::Fail);
        assert!(rep1.stats.floating_island_count >= 1);

        // 2. Floating cylinder INSIDE a hollow grounded tube's bore (must NOT be fooled by outer AABB!)
        let outer_tube = make_extrude_2d_with_holes(
            &[
                (-20.0, -20.0),
                (20.0, -20.0),
                (20.0, 20.0),
                (-20.0, 20.0),
            ],
            &[vec![
                (-10.0, -10.0),
                (10.0, -10.0),
                (10.0, 10.0),
                (-10.0, 10.0),
            ]],
            0.0,
            30.0,
            1,
        )
        .unwrap();
        let mut inner_float = make_cylinder(4.0, 10.0, 16, 2);
        inner_float.translate(Vec3::new(0.0, 0.0, 20.0)); // z: 15..25 inside the bore!
        let mut nested = outer_tube;
        nested.append_mesh(&inner_float);
        let rep2 = audit_mesh(&nested, p1s, pla, &DfmOptions::default());
        assert!(!rep2.printable);
        assert_eq!(rep2.checks["floating_islands"], DfmCheckStatus::Fail);

        // 3. Downward-pointing cone tip suspended above bed
        let mut base = make_box(40.0, 40.0, 5.0, 1);
        base.translate(Vec3::new(0.0, 0.0, 2.5));
        let mut inv_cone = make_cone(0.0, 8.0, 10.0, 16, 2);
        inv_cone.translate(Vec3::new(0.0, 0.0, 15.0)); // tip at z=10
        let mut with_tip = base;
        with_tip.append_mesh(&inv_cone);
        let rep3 = audit_mesh(&with_tip, p1s, pla, &DfmOptions::default());
        assert_eq!(rep3.checks["floating_islands"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_bridge_vs_unsupported_ceiling_and_cantilever() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap(); // max_bridge = 22 mm on P1S
        let form4 = get_printer("formlabs_form_4").unwrap();
        let resin = get_material("RESIN_STD").unwrap(); // max_bridge = 2.5 mm

        // Build a 12 mm U-arch: two 6x10x15 pillars at x=-9..-3 and x=3..9? Wait: gap 12 mm -> x=-12..-6 and x=6..12
        let make_u_arch = |gap: f64| -> PolyMesh {
            let pw = 6.0;
            let pd = 10.0;
            let ph = 15.0;
            let mut p1 = make_box(pw, pd, ph, 1);
            p1.translate(Vec3::new(-(gap * 0.5 + pw * 0.5), 0.0, ph * 0.5));
            let mut p2 = make_box(pw, pd, ph, 2);
            p2.translate(Vec3::new(gap * 0.5 + pw * 0.5, 0.0, ph * 0.5));
            let mut top = make_box(gap + 2.0 * pw, pd, 5.0, 3);
            top.translate(Vec3::new(0.0, 0.0, ph + 2.5));
            let u1 = boolean_op(&p1, &p2, BoolOp::Union, None, 4).unwrap();
            boolean_op(&u1, &top, BoolOp::Union, None, 5).unwrap()
        };

        let arch_12 = make_u_arch(12.0);
        let rep_12 = audit_mesh(&arch_12, p1s, pla, &DfmOptions::default());
        assert!(rep_12.printable, "12mm bridge should pass PLA: {:?}", rep_12.issues);
        assert_eq!(rep_12.checks["bridges"], DfmCheckStatus::Pass);
        assert!(rep_12.stats.bridge_face_count > 0);

        // Same 12 mm bridge fails on Form 4 resin (2.5 mm limit)
        let rep_12_resin = audit_mesh(&arch_12, form4, resin, &DfmOptions::default());
        assert_eq!(rep_12_resin.checks["bridges"], DfmCheckStatus::Fail);

        // 40 mm bridge fails on P1S PLA (22 mm limit)
        let arch_40 = make_u_arch(40.0);
        let rep_40 = audit_mesh(&arch_40, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_40.checks["bridges"], DfmCheckStatus::Fail);

        // Single-sided cantilever lip
        let mut col = make_box(15.0, 20.0, 25.0, 1);
        col.translate(Vec3::new(0.0, 0.0, 12.5));
        let mut lip = make_box(12.0, 20.0, 4.0, 2);
        lip.translate(Vec3::new(13.5, 0.0, 23.0)); // sticks out 12 mm on +X side only
        let canti = boolean_op(&col, &lip, BoolOp::Union, None, 3).unwrap();
        let rep_canti = audit_mesh(&canti, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_canti.checks["bridges"], DfmCheckStatus::Fail);
        assert!(rep_canti.stats.unsupported_ceiling_count > 0);
    }

    #[test]
    fn test_wall_thickness_and_90_deg_corner_guard() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // Shelled box with 0.35 mm wall (< 0.5 * 0.84 = 0.42 mm -> Critical)
        let mut b = make_box(20.0, 20.0, 20.0, 1);
        b.translate(Vec3::new(0.0, 0.0, 10.0));
        let shelled = shell_solid(&b, 0.35, true, 2).unwrap();
        let rep_thin = audit_mesh(&shelled, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_thin.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert_eq!(rep_thin.checks["floating_islands"], DfmCheckStatus::Pass);
        assert!(rep_thin.stats.thin_wall_face_count > 0);
        assert!(rep_thin.stats.min_wall_measured_mm.unwrap() < 0.5);

        // Skipping wall thickness leaves check Skipped
        let opts = DfmOptions {
            skip_wall_thickness: true,
            ..Default::default()
        };
        let rep_skip = audit_mesh(&shelled, p1s, pla, &opts);
        assert_eq!(rep_skip.checks["wall_thickness"], DfmCheckStatus::Skipped);
    }

    #[test]
    fn test_bed_adhesion_slender_tower_and_tipping_com() {
        let a1 = get_printer("bambu_a1").unwrap(); // bedslinger -> H/W > 3.0 warn
        let pla = get_material("PLA").unwrap();

        let mut tower = make_box(10.0, 10.0, 80.0, 1);
        tower.translate(Vec3::new(0.0, 0.0, 40.0));
        let rep_tower = audit_mesh(&tower, a1, pla, &DfmOptions::default());
        assert_eq!(rep_tower.checks["bed_adhesion"], DfmCheckStatus::Warn);
        assert!((rep_tower.stats.height_to_width_ratio - 8.0).abs() < 1e-3);

        // Skewed L-shape whose CoM projects outside its 10x10 mm foot
        let mut foot = make_box(10.0, 10.0, 10.0, 1);
        foot.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut arm = make_box(60.0, 10.0, 10.0, 2);
        arm.translate(Vec3::new(25.0, 0.0, 15.0)); // x: -5..55 -> CoM well past x=5!
        let tip_l = boolean_op(&foot, &arm, BoolOp::Union, None, 3).unwrap();
        let rep_tip = audit_mesh(&tip_l, a1, pla, &DfmOptions::default());
        assert!(!rep_tip.printable);
        assert_eq!(rep_tip.checks["bed_adhesion"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_audit_scene_multi_part_clearance() {
        let fuse = get_printer("formlabs_fuse_1p").unwrap(); // min_clearance = 0.50 mm
        let pa12 = get_material("SLS_PA12").unwrap();

        let mut scene_tight = Scene::new();
        let mut a = make_box(20.0, 20.0, 20.0, 1);
        a.translate(Vec3::new(-10.05, 0.0, 10.0)); // x: -20.05 .. -0.05
        let mut b = make_box(20.0, 20.0, 20.0, 2);
        b.translate(Vec3::new(10.05, 0.0, 10.0)); // x: 0.05 .. 20.05 -> gap 0.10 mm < 0.25 (0.5*0.50)
        scene_tight.set_part("left", a).unwrap();
        scene_tight.set_part("right", b).unwrap();

        let rep_tight = audit_scene(&scene_tight, fuse, pa12, &DfmOptions::default());
        assert!(!rep_tight.printable);
        assert_eq!(rep_tight.checks["clearance"], DfmCheckStatus::Fail);
        assert!((rep_tight.stats.min_part_clearance_mm.unwrap() - 0.10).abs() < 1e-3);

        let mut scene_ok = Scene::new();
        let mut a2 = make_box(20.0, 20.0, 20.0, 1);
        a2.translate(Vec3::new(-10.4, 0.0, 10.0));
        let mut b2 = make_box(20.0, 20.0, 20.0, 2);
        b2.translate(Vec3::new(10.4, 0.0, 10.0)); // gap 0.80 mm >= 0.50 mm
        scene_ok.set_part("left", a2).unwrap();
        scene_ok.set_part("right", b2).unwrap();

        let rep_ok = audit_scene(&scene_ok, fuse, pa12, &DfmOptions::default());
        assert!(rep_ok.printable, "issues: {:?}", rep_ok.issues);
        assert_eq!(rep_ok.checks["clearance"], DfmCheckStatus::Pass);
        assert!((rep_ok.stats.min_part_clearance_mm.unwrap() - 0.80).abs() < 1e-3);
    }

    #[test]
    fn test_ams_swaps_and_purge_mass_comparison() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let xl = get_printer("prusa_xl").unwrap();
        let pla = get_material("PLA").unwrap();

        // Build a 2-color mesh with alternating mat_id=0 and mat_id=1 across stacked bands
        let mut m = make_box(20.0, 20.0, 5.0, 1);
        m.translate(Vec3::new(0.0, 0.0, 2.5));
        for band in 1..6 {
            let mut b = make_box(20.0, 20.0, 5.0, band + 1);
            b.translate(Vec3::new(0.0, 0.0, 2.5 + (band as f64) * 5.0));
            let mat = (band % 2) as u16;
            for f in &mut b.faces {
                f.mat_id = mat;
            }
            m.append_mesh(&b);
        }
        // Ensure at least 2 materials exist in palette
        if m.materials.len() < 2 {
            m.materials.resize_with(2, Default::default);
        }

        let rep_p1s = audit_mesh(&m, p1s, pla, &DfmOptions::default());
        let rep_xl = audit_mesh(&m, xl, pla, &DfmOptions::default());
        assert_eq!(rep_p1s.stats.unique_materials, 2);
        assert!(rep_p1s.stats.ams_swap_count >= 5);
        assert!(rep_p1s.stats.purge_mass_g > rep_xl.stats.purge_mass_g * 5.0);

        // Also test incompatible material (PLA on MSLA)
        let mars = get_printer("elegoo_mars_5_ultra").unwrap();
        let rep_bad = audit_mesh(&m, mars, pla, &DfmOptions::default());
        assert!(!rep_bad.printable);
        assert_eq!(rep_bad.checks["material_and_swaps"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_collinear_bed_hull_safety() {
        // Construct a wedge whose lowest Z vertices form a single line (2 vertices) -> no panic, finite stats
        let mut m = PolyMesh::new();
        let v0 = m.add_vert(Vec3::new(-10.0, 0.0, 0.0));
        let v1 = m.add_vert(Vec3::new(10.0, 0.0, 0.0));
        let v2 = m.add_vert(Vec3::new(-10.0, -5.0, 20.0));
        let v3 = m.add_vert(Vec3::new(10.0, -5.0, 20.0));
        let v4 = m.add_vert(Vec3::new(-10.0, 5.0, 20.0));
        let v5 = m.add_vert(Vec3::new(10.0, 5.0, 20.0));
        m.add_face(vec![v0, v1, v3, v2], 1, None);
        m.add_face(vec![v1, v0, v4, v5], 1, None);
        m.add_face(vec![v2, v3, v5, v4], 1, None);
        m.add_face(vec![v0, v2, v4], 1, None);
        m.add_face(vec![v1, v5, v3], 1, None);
        m.ensure_outward_winding();

        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();
        let rep = audit_mesh(&m, p1s, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(rep.checks["bed_adhesion"], DfmCheckStatus::Fail);
        assert!(rep.stats.height_to_width_ratio.is_finite());
    }

    #[test]
    fn test_closed_hollow_box_ceiling_bridge() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut outer = make_box(16.0, 30.0, 20.0, 1);
        outer.translate(Vec3::new(0.0, 0.0, 10.0));
        // Closed hollow box with 2 mm walls -> 12x26 inner cavity -> closed perimeter support -> min caliper width 12 <= 22 mm
        let hollow = shell_solid(&outer, 2.0, false, 2).unwrap();
        let rep = audit_mesh(&hollow, p1s, pla, &DfmOptions::default());
        assert!(rep.printable, "closed 12mm ceiling should bridge cleanly: {:?}", rep.issues);
        assert_eq!(rep.checks["bridges"], DfmCheckStatus::Pass);
        assert!(rep.stats.bridge_face_count > 0);
    }

    #[test]
    fn test_intersecting_parts_clearance_fail() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut scene = Scene::new();
        let mut a = make_box(20.0, 20.0, 20.0, 1);
        a.translate(Vec3::new(0.0, 0.0, 10.0));
        let mut b = make_box(20.0, 20.0, 20.0, 2);
        b.translate(Vec3::new(10.0, 0.0, 10.0)); // overlaps by 10 mm
        scene.set_part("a", a).unwrap();
        scene.set_part("b", b).unwrap();

        let rep = audit_scene(&scene, p1s, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(rep.checks["clearance"], DfmCheckStatus::Fail);
        assert_eq!(rep.stats.min_part_clearance_mm, Some(0.0));
    }

    #[test]
    fn test_sculta_lang_meters_to_mm_audit_and_json_roundtrip() {
        use crate::print::units::{resolve_unit_scale, scale_scene_to_mm, scene_aabb, UnitMode};
        use crate::lang::{eval_script, Dialect};

        let mut scene = Scene::new();
        eval_script(
            &mut scene,
            Dialect::Pipe,
            "bracket = box(0.04, 0.04, 0.02) | align(z, min, 0) | cut(cyl(0.006, 0.05))",
        )
        .unwrap();
        let unit = resolve_unit_scale(UnitMode::Auto, None, true, &scene_aabb(&scene)).unwrap();
        assert_eq!(unit.scale_to_mm, 1000.0);
        let mm_scene = scale_scene_to_mm(&scene, unit.scale_to_mm);

        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();
        let rep = audit_scene(&mm_scene, p1s, pla, &DfmOptions::default());
        assert!(rep.printable, "bracket issues: {:?}", rep.issues);
        assert!((rep.stats.size_mm[0] - 40.0).abs() < 1e-3);
        assert!((rep.stats.size_mm[2] - 20.0).abs() < 1e-3);

        let json = serde_json::to_string(&rep).unwrap();
        let roundtrip: DfmReport = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip.printer_id, "bambu_p1s");
        assert!(roundtrip.printable);
        assert!(roundtrip.stats.volume_mm3 > 0.0 && roundtrip.stats.volume_mm3.is_finite());
        assert!(roundtrip.stats.height_to_width_ratio.is_finite());
    }

    #[test]
    fn test_annular_flange_and_hollow_pipe_flange_dfm() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // 1. Solid stem (r=3, z=0..10) + mushroom cap (r=10, z=10..15)
        let mut stem = make_cylinder(3.0, 10.0, 32, 1);
        stem.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut cap = make_cylinder(10.0, 5.0, 32, 2);
        cap.translate(Vec3::new(0.0, 0.0, 12.5));
        let mushroom = boolean_op(&stem, &cap, BoolOp::Union, None, 3).unwrap();
        let rep_mush = audit_mesh(&mushroom, p1s, pla, &DfmOptions::default());
        assert!(!rep_mush.printable);
        assert_eq!(rep_mush.checks["bridges"], DfmCheckStatus::Fail);
        assert!(rep_mush.stats.unsupported_ceiling_count > 0);

        // 2. Hollow pipe (r_in=2, r_out=3, z=0..10) with outward flange (r_in=2, r_out=10, z=10..15)
        let mut bore = make_cylinder(2.0, 20.0, 32, 4);
        bore.translate(Vec3::new(0.0, 0.0, 7.5));
        let hollow_flange = boolean_op(&mushroom, &bore, BoolOp::Difference, None, 5).unwrap();
        let rep_pipe = audit_mesh(&hollow_flange, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_pipe.checks["floating_islands"],
            DfmCheckStatus::Pass,
            "connected hollow flanged pipe must not trigger false floating island: {:?}",
            rep_pipe.issues
        );
        assert_eq!(rep_pipe.checks["bridges"], DfmCheckStatus::Fail);
        assert!(rep_pipe.stats.unsupported_ceiling_count > 0);
    }

    #[test]
    fn test_l_corner_cantilever_fails_while_u_alcove_bridges() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // L-shaped two-wall corner cantilever: 20x20 roof supported on x=0..4 and y=0..4 only
        let mut wx = make_box(4.0, 20.0, 15.0, 1);
        wx.translate(Vec3::new(2.0, 10.0, 7.5));
        let mut wy = make_box(20.0, 4.0, 15.0, 2);
        wy.translate(Vec3::new(10.0, 2.0, 7.5));
        let walls = boolean_op(&wx, &wy, BoolOp::Union, None, 3).unwrap();
        let mut roof = make_box(20.0, 20.0, 4.0, 4);
        roof.translate(Vec3::new(10.0, 10.0, 17.0));
        let l_canti = boolean_op(&walls, &roof, BoolOp::Union, None, 5).unwrap();
        let rep_l = audit_mesh(&l_canti, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_l.checks["bridges"], DfmCheckStatus::Fail);
        assert!(rep_l.stats.unsupported_ceiling_count > 0);

        // 3-sided U-shaped alcove helper (open on +Y side)
        let make_u_alcove = |gap_x: f64| -> PolyMesh {
            let wt = 4.0;
            let depth = 10.0;
            let h = 15.0;
            let total_x = gap_x + 2.0 * wt;
            let mut left = make_box(wt, depth + wt, h, 1);
            left.translate(Vec3::new(-(gap_x * 0.5 + wt * 0.5), 0.5 * (depth + wt), h * 0.5));
            let mut right = make_box(wt, depth + wt, h, 2);
            right.translate(Vec3::new(gap_x * 0.5 + wt * 0.5, 0.5 * (depth + wt), h * 0.5));
            let mut back = make_box(total_x, wt, h, 3);
            back.translate(Vec3::new(0.0, wt * 0.5, h * 0.5));
            let u1 = boolean_op(&left, &right, BoolOp::Union, None, 4).unwrap();
            let u2 = boolean_op(&u1, &back, BoolOp::Union, None, 5).unwrap();
            let mut top = make_box(total_x, depth + wt, 4.0, 6);
            top.translate(Vec3::new(0.0, 0.5 * (depth + wt), h + 2.0));
            boolean_op(&u2, &top, BoolOp::Union, None, 7).unwrap()
        };

        let alcove_10 = make_u_alcove(10.0);
        let rep_u10 = audit_mesh(&alcove_10, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_u10.checks["bridges"],
            DfmCheckStatus::Pass,
            "10mm U-alcove should bridge: {:?}",
            rep_u10.issues
        );
        assert!(rep_u10.stats.bridge_face_count > 0);

        let alcove_40 = make_u_alcove(40.0);
        let rep_u40 = audit_mesh(&alcove_40, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_u40.checks["bridges"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_extruded_2d_e_arch_and_multi_pillar_bridges() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // 1. Extruded 2D E-arch rotated upright: 4 mm opening + 40 mm opening
        let profile = vec![
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 15.0),
            (8.0, 15.0),
            (8.0, 0.0),
            (12.0, 0.0),
            (12.0, 15.0),
            (52.0, 15.0),
            (52.0, 0.0),
            (56.0, 0.0),
            (56.0, 20.0),
            (0.0, 20.0),
        ];
        let mut e_arch = make_extrude_2d(&profile, 0.0, 10.0, 1).unwrap();
        for v in &mut e_arch.verts {
            *v = Vec3::new(v.x, -v.z, v.y);
        }
        let rep_e = audit_mesh(&e_arch, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_e.checks["bridges"], DfmCheckStatus::Fail);
        let bridge_meas = rep_e
            .issues
            .iter()
            .filter(|i| i.check == "bridges")
            .filter_map(|i| i.measured_value)
            .fold(0.0f64, f64::max);
        assert!(bridge_meas > 35.0, "expected ~40mm span, got {bridge_meas}");

        // Helper for multi-pillar deck: pillars at given (x_center, width)
        let make_deck = |pillars: &[(f64, f64)]| -> PolyMesh {
            let ph = 15.0;
            let pd = 10.0;
            let mut acc: Option<PolyMesh> = None;
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            for (idx, &(cx, w)) in pillars.iter().enumerate() {
                min_x = min_x.min(cx - 0.5 * w);
                max_x = max_x.max(cx + 0.5 * w);
                let mut p = make_box(w, pd, ph, (idx + 1) as u32);
                p.translate(Vec3::new(cx, 0.0, ph * 0.5));
                acc = Some(match acc {
                    None => p,
                    Some(prev) => boolean_op(&prev, &p, BoolOp::Union, None, 10).unwrap(),
                });
            }
            let mut top = make_box(max_x - min_x, pd, 4.0, 20);
            top.translate(Vec3::new(0.5 * (min_x + max_x), 0.0, ph + 2.0));
            boolean_op(&acc.unwrap(), &top, BoolOp::Union, None, 21).unwrap()
        };

        // 2. 3-pillar wide deck (4 mm + 40 mm gaps) -> Fail
        let deck_3_wide = make_deck(&[(-22.0, 4.0), (-14.0, 4.0), (30.0, 4.0)]);
        assert_eq!(
            audit_mesh(&deck_3_wide, p1s, pla, &DfmOptions::default()).checks["bridges"],
            DfmCheckStatus::Fail
        );

        // 3. 4-pillar twin-pier bridge (4 mm + 40 mm + 4 mm gaps) -> Fail
        let deck_4_twin = make_deck(&[(-28.0, 4.0), (-20.0, 4.0), (20.0, 4.0), (28.0, 4.0)]);
        assert_eq!(
            audit_mesh(&deck_4_twin, p1s, pla, &DfmOptions::default()).checks["bridges"],
            DfmCheckStatus::Fail
        );

        // 4. 3-pillar equal-span deck (12 mm + 12 mm gaps) -> Pass
        let deck_3_ok = make_deck(&[(-16.0, 4.0), (0.0, 4.0), (16.0, 4.0)]);
        let rep_ok = audit_mesh(&deck_3_ok, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_ok.checks["bridges"],
            DfmCheckStatus::Pass,
            "12mm+12mm equal-span deck should pass: {:?}",
            rep_ok.issues
        );
    }

    #[test]
    fn test_concave_l_shape_clears_p1s_cutter_zone() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // 250x250x20 concave L-shape with front-left (-125..0, -125..0) omitted
        let outer = vec![
            (0.0, -125.0),
            (125.0, -125.0),
            (125.0, 125.0),
            (-125.0, 125.0),
            (-125.0, 0.0),
            (0.0, 0.0),
        ];
        let l_mesh = make_extrude_2d(&outer, 0.0, 20.0, 1).unwrap();
        let rep = audit_mesh(&l_mesh, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep.checks["build_volume"],
            DfmCheckStatus::Pass,
            "concave L-shape outside cutter box must pass: {:?}",
            rep.issues
        );
        assert!(rep.printable, "issues: {:?}", rep.issues);
    }

    #[test]
    fn test_audit_scene_per_part_tipping_not_masked() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut foot = make_box(10.0, 10.0, 10.0, 1);
        foot.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut arm = make_box(60.0, 10.0, 10.0, 2);
        arm.translate(Vec3::new(25.0, 0.0, 15.0));
        let mut tipper = boolean_op(&foot, &arm, BoolOp::Union, None, 3).unwrap();
        tipper.translate(Vec3::new(-50.0, 0.0, 0.0));

        let mut anchor = make_box(40.0, 40.0, 20.0, 4);
        anchor.translate(Vec3::new(50.0, 0.0, 10.0));

        let mut scene = Scene::new();
        scene.set_part("tipping_bracket", tipper).unwrap();
        scene.set_part("wide_anchor", anchor).unwrap();

        let rep = audit_scene(&scene, p1s, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(rep.checks["bed_adhesion"], DfmCheckStatus::Fail);
        assert!(
            rep.issues
                .iter()
                .any(|i| i.check == "bed_adhesion" && i.message.contains("tipping_bracket")),
            "expected issue citing tipping_bracket, got {:?}",
            rep.issues
        );
    }

    #[test]
    fn test_audit_scene_plate_center_false_h2d_dual() {
        let h2d_dual = get_printer("bambu_h2d_dual").unwrap();
        let pla = get_material("PLA").unwrap();
        let opts = DfmOptions {
            plate_center_xy: false,
            ..Default::default()
        };

        // 1. Positive-quadrant parts inside usable [25..325, 0..320] -> Pass
        let mut ok_scene = Scene::new();
        let mut a = make_box(40.0, 40.0, 20.0, 1);
        a.translate(Vec3::new(55.0, 40.0, 10.0)); // x: 35..75, y: 20..60
        let mut b = make_box(40.0, 40.0, 20.0, 2);
        b.translate(Vec3::new(285.0, 260.0, 10.0)); // x: 265..305, y: 240..280
        ok_scene.set_part("left_ok", a).unwrap();
        ok_scene.set_part("right_ok", b).unwrap();
        let rep_ok = audit_scene(&ok_scene, h2d_dual, pla, &opts);
        assert_eq!(
            rep_ok.checks["build_volume"],
            DfmCheckStatus::Pass,
            "issues: {:?}",
            rep_ok.issues
        );

        // 2. Part placed in left nozzle exclusion zone x=5..20 -> Fail
        let mut bad_scene = Scene::new();
        let mut c = make_box(15.0, 40.0, 20.0, 1);
        c.translate(Vec3::new(12.5, 40.0, 10.0)); // x: 5..20
        let mut d = make_box(40.0, 40.0, 20.0, 2);
        d.translate(Vec3::new(285.0, 40.0, 10.0));
        bad_scene.set_part("in_ez", c).unwrap();
        bad_scene.set_part("ok", d).unwrap();
        let rep_bad = audit_scene(&bad_scene, h2d_dual, pla, &opts);
        assert_eq!(rep_bad.checks["build_volume"], DfmCheckStatus::Fail);
        assert!(rep_bad
            .issues
            .iter()
            .any(|i| i.message.contains("left_nozzle_only_zone")));

        // 3. Asymmetric negative-X, positive-Y scene (x=-20..+240, y=20..60) -> centered on X, fits [25..325]
        let mut asym_scene = Scene::new();
        let mut e = make_box(40.0, 40.0, 20.0, 1);
        e.translate(Vec3::new(0.0, 40.0, 10.0)); // x: -20..+20
        let mut f = make_box(40.0, 40.0, 20.0, 2);
        f.translate(Vec3::new(220.0, 40.0, 10.0)); // x: 200..240
        asym_scene.set_part("neg_x", e).unwrap();
        asym_scene.set_part("pos_x", f).unwrap();
        let rep_asym = audit_scene(&asym_scene, h2d_dual, pla, &opts);
        assert_eq!(
            rep_asym.checks["build_volume"],
            DfmCheckStatus::Pass,
            "asymmetric scene should center X cleanly: {:?}",
            rep_asym.issues
        );
    }

    #[test]
    fn test_sls_exempt_from_bed_adhesion_tipping() {
        let fuse = get_printer("formlabs_fuse_1p").unwrap();
        let pa12 = get_material("SLS_PA12").unwrap();
        let a1 = get_printer("bambu_a1").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut foot = make_box(10.0, 10.0, 10.0, 1);
        foot.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut arm = make_box(60.0, 10.0, 10.0, 2);
        arm.translate(Vec3::new(25.0, 0.0, 15.0));
        let tip_l = boolean_op(&foot, &arm, BoolOp::Union, None, 3).unwrap();

        // FDM still fails tipping
        assert_eq!(
            audit_mesh(&tip_l, a1, pla, &DfmOptions::default()).checks["bed_adhesion"],
            DfmCheckStatus::Fail
        );

        // SLS powder bed is exempt from bed_adhesion tipping
        let rep_sls = audit_mesh(&tip_l, fuse, pa12, &DfmOptions::default());
        assert!(rep_sls.printable, "SLS issues: {:?}", rep_sls.issues);
        assert_eq!(rep_sls.checks["bed_adhesion"], DfmCheckStatus::Pass);
        assert!(!rep_sls.issues.iter().any(|i| i.check == "bed_adhesion"));
    }

    #[test]
    fn test_tall_thin_angled_wall_no_false_island() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // 120 mm tall, 1.0 mm horizontal width, ~35 deg angled continuous wall (dz_step = 2.5 mm)
        let wall_35 = vec![(0.0, 0.0), (1.0, 0.0), (85.0, 120.0), (84.0, 120.0)];
        let mut m35 = make_extrude_2d(&wall_35, 0.0, 20.0, 1).unwrap();
        for v in &mut m35.verts {
            *v = Vec3::new(v.x, -v.z, v.y);
        }
        let rep35 = audit_mesh(&m35, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep35.checks["floating_islands"],
            DfmCheckStatus::Pass,
            "35-deg tall thin continuous wall should not trigger false island: {:?}",
            rep35.issues
        );
        assert_eq!(rep35.stats.floating_island_count, 0);

        // 80 mm tall, 0.85 mm width, 45 deg angled continuous wall
        let wall_45 = vec![(0.0, 0.0), (0.85, 0.0), (80.85, 80.0), (80.0, 80.0)];
        let mut m45 = make_extrude_2d(&wall_45, 0.0, 20.0, 1).unwrap();
        for v in &mut m45.verts {
            *v = Vec3::new(v.x, -v.z, v.y);
        }
        let rep45 = audit_mesh(&m45, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep45.checks["floating_islands"],
            DfmCheckStatus::Pass,
            "45-deg tall thin continuous wall should not trigger false island: {:?}",
            rep45.issues
        );
        assert_eq!(rep45.stats.floating_island_count, 0);
    }

    #[test]
    fn test_oob_vertex_index_returns_fail_without_panic() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut m = PolyMesh::new();
        m.add_vert(Vec3::new(0.0, 0.0, 0.0));
        m.add_vert(Vec3::new(10.0, 0.0, 0.0));
        m.add_vert(Vec3::new(0.0, 10.0, 0.0));
        m.add_face(vec![0, 1, 99], 1, None);

        let rep = audit_mesh(&m, p1s, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(rep.checks["watertight"], DfmCheckStatus::Fail);
        assert_eq!(rep.face_severities, vec![FaceSeverity::Critical]);
    }

    #[test]
    fn test_razor_thin_wall_and_off_centroid_thin_region() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        // Case A: 0.005 mm razor-thin wall on 200x200 plate (eps_offset would have skipped it)
        let mut razor = make_box(0.005, 200.0, 200.0, 1);
        razor.translate(Vec3::new(0.0, 0.0, 100.0));
        let rep_razor = audit_mesh(&razor, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_razor.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_razor.stats.min_wall_measured_mm.unwrap() < 0.01);

        // Case B: 100x100x10 plate with off-centroid 20x20x9.6 pocket at (25, 25) leaving 0.4 mm floor
        let mut plate = make_box(100.0, 100.0, 10.0, 1);
        plate.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut pocket = make_box(20.0, 20.0, 9.6, 2);
        pocket.translate(Vec3::new(25.0, 25.0, 5.2)); // z: 0.4 .. 10.0
        let pocketed = boolean_op(&plate, &pocket, BoolOp::Difference, None, 3).unwrap();
        let fi_bot = (0..pocketed.faces.len())
            .find(|&fi| {
                pocketed.face_normal(fi).z < -0.95 && pocketed.face_centroid(fi).z < 0.01
            })
            .expect("expected single bottom face at z=0");
        let rep_pocket = audit_mesh(&pocketed, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_pocket.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_pocket.stats.min_wall_measured_mm.unwrap() < 0.5);
        assert_eq!(rep_pocket.face_severities[fi_bot], FaceSeverity::Critical);

        // Case C: Solid 90-deg box and 35-deg flared cone pass wall_thickness with 0 thin faces
        let mut solid_box = make_box(100.0, 100.0, 20.0, 1);
        solid_box.translate(Vec3::new(0.0, 0.0, 10.0));
        let rep_solid = audit_mesh(&solid_box, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_solid.checks["wall_thickness"], DfmCheckStatus::Pass);
        assert_eq!(rep_solid.stats.thin_wall_face_count, 0);

        let r_top_gentle = 10.0 + 20.0 * 35.0f64.to_radians().tan();
        let gentle_cone = make_cone(10.0, r_top_gentle, 20.0, 32, 1);
        let rep_cone = audit_mesh(&gentle_cone, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_cone.checks["wall_thickness"], DfmCheckStatus::Pass);
        assert_eq!(rep_cone.stats.thin_wall_face_count, 0);
    }

    #[test]
    fn test_stl_reimported_cones_chamfers_and_slivers_wall_thickness() {
        use crate::print::orient::auto_orient;
        use crate::print::units::scale_mesh_to_mm;
        use crate::core::export::export_mesh_bytes;
        use crate::core::import::import_mesh_bytes;
        use crate::lang::{eval_script, Dialect};

        let x1c = get_printer("bambu_x1c").unwrap();
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let stl_roundtrip = |m: &PolyMesh| -> PolyMesh {
            let bytes = export_mesh_bytes(m, "stl").expect("export stl");
            import_mesh_bytes(&bytes, "stl").expect("reimport stl")
        };

        // (a) overhang_cone (r=10->40, h=20) -> auto_orient -> STL export -> re-import -> Pass
        let overhang_cone = make_cone(10.0, 40.0, 20.0, 32, 1);
        let ori = auto_orient(&overhang_cone, x1c, pla, &DfmOptions::default()).unwrap();
        assert!(ori.rotated_from_input);
        let cone_stl = stl_roundtrip(&ori.mesh);
        let rep_cone_stl = audit_mesh(&cone_stl, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_cone_stl.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "oriented cone STL should pass wall_thickness: {:?}",
            rep_cone_stl.issues
        );
        assert_eq!(rep_cone_stl.stats.thin_wall_face_count, 0);
        assert!(rep_cone_stl.stats.min_wall_measured_mm.unwrap() > 1.0);

        // (b) gentle_cone (35 deg), 33.7 deg cone (r=16->4, h=8), and 45 deg cone exported to STL -> Pass
        let r_top_gentle = 10.0 + 20.0 * 35.0f64.to_radians().tan();
        let gentle_stl = stl_roundtrip(&make_cone(10.0, r_top_gentle, 20.0, 32, 1));
        let rep_gentle = audit_mesh(&gentle_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_gentle.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "gentle_cone STL failed: {:?}",
            rep_gentle.issues
        );
        assert_eq!(rep_gentle.stats.thin_wall_face_count, 0);

        let cone_33_stl = stl_roundtrip(&make_cone(16.0, 4.0, 8.0, 32, 1));
        let rep_33 = audit_mesh(&cone_33_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_33.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "33.7-deg cone STL failed: {:?}",
            rep_33.issues
        );
        assert_eq!(rep_33.stats.thin_wall_face_count, 0);

        let cone_45_stl = stl_roundtrip(&make_cone(20.0, 5.0, 15.0, 32, 1));
        let rep_45 = audit_mesh(&cone_45_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_45.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "45-deg cone STL failed: {:?}",
            rep_45.issues
        );
        assert_eq!(rep_45.stats.thin_wall_face_count, 0);

        // (c) functional_bracket.sculta (PolyMesh & STL round-trip) -> Fail (< 0.05 mm sliver)
        let bracket_script = "\
bracket = box(0.060, 0.040, 0.006, z0=0)
  | add(box(0.060, 0.006, 0.030, at=(0, -0.017, 0), z0=0.004))
  | add(box(0.006, 0.024, 0.020, at=(0, -0.005, 0), z0=0.004))
  | cut(cyl(0.0022, 0.020, at=[(-0.022, 0.010, 0), (0.022, 0.010, 0), (-0.022, -0.004, 0), (0.022, -0.004, 0)]))
  | cut(cyl(0.005, 0.020, axis=y, at=(0, -0.017, 0.020)))
  | mat(\"petg_black\", color=(0.15, 0.15, 0.17))";
        let mut sc = Scene::new();
        eval_script(&mut sc, Dialect::Pipe, bracket_script).expect("eval bracket");
        let bracket_mm = scale_mesh_to_mm(sc.get_part("bracket").unwrap(), 1000.0);
        let rep_bracket = audit_mesh(&bracket_mm, x1c, pla, &DfmOptions::default());
        assert_eq!(rep_bracket.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_bracket.stats.min_wall_measured_mm.unwrap() < 0.05);

        let bracket_stl = stl_roundtrip(&bracket_mm);
        let rep_bracket_stl = audit_mesh(&bracket_stl, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_bracket_stl.checks["wall_thickness"],
            DfmCheckStatus::Fail
        );
        assert!(rep_bracket_stl.stats.min_wall_measured_mm.unwrap() < 0.05);

        // (d) 15-deg razor blade STL, 0.4 mm flush tab STL, shell(0.35) STL, pocket(0.4) STL, box(0.005) STL -> all Fail
        let half_w = 20.0 * 7.5f64.to_radians().tan();
        let razor_blade = make_extrude_2d(&[(-half_w, 0.0), (half_w, 0.0), (0.0, 20.0)], 0.0, 20.0, 1).unwrap();
        let razor_blade_stl = stl_roundtrip(&razor_blade);
        let rep_blade = audit_mesh(&razor_blade_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(
            rep_blade.checks["wall_thickness"],
            DfmCheckStatus::Fail,
            "15-deg razor blade STL should fail wall_thickness"
        );
        assert!(rep_blade.stats.min_wall_measured_mm.unwrap() < 0.42);

        let mut base_plate = make_box(40.0, 40.0, 20.0, 1);
        base_plate.translate(Vec3::new(0.0, 0.0, 10.0));
        let mut flush_tab = make_box(0.4, 20.0, 10.0, 2);
        flush_tab.translate(Vec3::new(0.0, 0.0, 25.0));
        let tabbed = boolean_op(&base_plate, &flush_tab, BoolOp::Union, None, 3).unwrap();
        let tab_stl = stl_roundtrip(&tabbed);
        let rep_tab = audit_mesh(&tab_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_tab.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_tab.stats.min_wall_measured_mm.unwrap() < 0.45);

        let mut shell_src = make_box(20.0, 20.0, 20.0, 1);
        shell_src.translate(Vec3::new(0.0, 0.0, 10.0));
        let shelled_stl = stl_roundtrip(&shell_solid(&shell_src, 0.35, true, 2).unwrap());
        let rep_shell = audit_mesh(&shelled_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_shell.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_shell.stats.min_wall_measured_mm.unwrap() < 0.42);

        let mut plate = make_box(100.0, 100.0, 10.0, 1);
        plate.translate(Vec3::new(0.0, 0.0, 5.0));
        let mut pocket = make_box(20.0, 20.0, 9.6, 2);
        pocket.translate(Vec3::new(25.0, 25.0, 5.2));
        let pocket_stl = stl_roundtrip(&boolean_op(&plate, &pocket, BoolOp::Difference, None, 3).unwrap());
        let rep_pocket_stl = audit_mesh(&pocket_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_pocket_stl.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_pocket_stl.stats.min_wall_measured_mm.unwrap() < 0.45);

        let mut razor_box = make_box(0.005, 40.0, 40.0, 1);
        razor_box.translate(Vec3::new(0.0, 0.0, 20.0));
        let razor_box_stl = stl_roundtrip(&razor_box);
        let rep_razor_box = audit_mesh(&razor_box_stl, p1s, pla, &DfmOptions::default());
        assert_eq!(rep_razor_box.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_razor_box.stats.min_wall_measured_mm.unwrap() < 0.01);

        // (e) 36.87-deg V-groove block: valid orientation passes, while flip_winding() fails watertight AND wall_thickness
        let mut v_groove = make_extrude_2d(
            &[
                (0.0, 0.0),
                (20.0, 0.0),
                (20.0, 20.0),
                (10.4, 20.0),
                (10.0, 18.8),
                (9.6, 20.0),
                (0.0, 20.0),
            ],
            0.0,
            20.0,
            1,
        )
        .unwrap();
        let rep_groove_ok = audit_mesh(&v_groove, x1c, pla, &DfmOptions::default());
        assert_eq!(rep_groove_ok.checks["watertight"], DfmCheckStatus::Pass);
        assert_eq!(rep_groove_ok.checks["wall_thickness"], DfmCheckStatus::Pass);

        v_groove.flip_winding();
        let rep_inv = audit_mesh(&v_groove, x1c, pla, &DfmOptions::default());
        assert_eq!(rep_inv.checks["watertight"], DfmCheckStatus::Fail);
        assert_eq!(rep_inv.checks["wall_thickness"], DfmCheckStatus::Fail);
    }

    #[test]
    fn test_blunt_razor_wedges_pointed_cones_pyramids_and_small_chamfers() {
        use crate::core::export::export_mesh_bytes;
        use crate::core::import::import_mesh_bytes;
        use crate::lang::{eval_script, Dialect};

        let x1c = get_printer("bambu_x1c").unwrap();
        let pla = get_material("PLA").unwrap();

        let stl_roundtrip = |m: &PolyMesh| -> PolyMesh {
            let bytes = export_mesh_bytes(m, "stl").expect("export stl");
            import_mesh_bytes(&bytes, "stl").expect("reimport stl")
        };

        // 1. Blunt < 20 deg wedges (0.1 mm, 0.2 mm, 0.5 mm flat tips on 15 deg & 19 deg)
        for deg in [15.0f64, 19.0] {
            for tip in [0.1f64, 0.2, 0.5] {
                let h = 19.25;
                let half_base = 0.5 * tip + h * (deg * 0.5).to_radians().tan();
                let half_tip = 0.5 * tip;
                let mut wedge = make_extrude_2d(
                    &[
                        (-half_base, 0.0),
                        (half_base, 0.0),
                        (half_tip, h),
                        (-half_tip, h),
                    ],
                    0.0,
                    20.0,
                    1,
                )
                .unwrap();
                for v in &mut wedge.verts {
                    *v = Vec3::new(v.x, -v.z, v.y);
                }
                let wedge_stl = stl_roundtrip(&wedge);
                let rep = audit_mesh(&wedge_stl, x1c, pla, &DfmOptions::default());
                let expected = if tip < 0.42 {
                    DfmCheckStatus::Fail
                } else {
                    DfmCheckStatus::Warn
                };
                assert_eq!(
                    rep.checks["wall_thickness"], expected,
                    "blunt {deg} deg / {tip} mm wedge STL: {:?}",
                    rep.issues
                );
                assert!(
                    rep.stats.min_wall_measured_mm.unwrap() < tip + 0.1,
                    "blunt {deg} deg / {tip} mm measured {:?}",
                    rep.stats.min_wall_measured_mm
                );
                assert!(rep.stats.thin_wall_face_count > 0);
            }
        }

        // 2. Pointed < 20 deg cone (11.4 deg apex) & pyramid (15.2 deg apex) -> Fail
        let pointed_11 = stl_roundtrip(&make_cone(2.0, 0.0, 20.0, 32, 1));
        let rep_11 = audit_mesh(&pointed_11, x1c, pla, &DfmOptions::default());
        assert_eq!(rep_11.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_11.stats.min_wall_measured_mm.unwrap() < 0.2);

        let pyramid_15 = stl_roundtrip(&make_cone(2.828, 0.0, 15.0, 4, 1));
        let rep_pyr = audit_mesh(&pyramid_15, x1c, pla, &DfmOptions::default());
        assert_eq!(rep_pyr.checks["wall_thickness"], DfmCheckStatus::Fail);
        assert!(rep_pyr.stats.min_wall_measured_mm.unwrap() < 0.2);

        // 3. Broad solid cones (33.7 deg pointed, 40->10, 16->4 at 32/128/256 segs) -> Pass
        let pointed_33 = stl_roundtrip(&make_cone(10.0, 0.0, 15.0, 32, 1));
        let rep_33 = audit_mesh(&pointed_33, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_33.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "33.7 deg solid cone should pass: {:?}",
            rep_33.issues
        );
        assert_eq!(rep_33.stats.thin_wall_face_count, 0);

        for segs in [32usize, 128, 256] {
            let c = make_cone(8.0, 2.0, 8.0, segs, 1);
            let rep_c = audit_mesh(&c, x1c, pla, &DfmOptions::default());
            assert_eq!(
                rep_c.checks["wall_thickness"],
                DfmCheckStatus::Pass,
                "cone 16->4 h8 ({segs} segs) should pass: {:?}",
                rep_c.issues
            );
            assert_eq!(rep_c.stats.thin_wall_face_count, 0);
        }

        // 4. Small 0.2 mm & 0.5 mm 45 deg chamfers on a 40x40x20 solid block -> Pass
        for bevel_mm in [0.2f64, 0.5] {
            let script = format!(
                "b = box(40, 40, 20) | align(z, min, 0) | bevel(top_rim, {bevel_mm})"
            );
            let mut sc = Scene::new();
            eval_script(&mut sc, Dialect::Pipe, &script).expect("eval chamfer");
            let m = stl_roundtrip(sc.get_part("b").unwrap());
            let rep_ch = audit_mesh(&m, x1c, pla, &DfmOptions::default());
            assert_eq!(
                rep_ch.checks["wall_thickness"],
                DfmCheckStatus::Pass,
                "{bevel_mm}mm 45-deg chamfer on 40x40x20 block should pass: {:?}",
                rep_ch.issues
            );
            assert_eq!(rep_ch.stats.thin_wall_face_count, 0);
        }
    }

    #[test]
    fn test_wide_planform_spearheads_fail_while_broad_pyramid_passes() {
        use crate::core::export::export_mesh_bytes;
        use crate::core::import::import_mesh_bytes;

        let x1c = get_printer("bambu_x1c").unwrap();
        let pla = get_material("PLA").unwrap();

        let make_rect_pyramid = |hx: f64, hy: f64, h: f64| -> PolyMesh {
            let mut m = PolyMesh::new();
            let v0 = m.add_vert(Vec3::new(-hx, -hy, 0.0));
            let v1 = m.add_vert(Vec3::new(hx, -hy, 0.0));
            let v2 = m.add_vert(Vec3::new(hx, hy, 0.0));
            let v3 = m.add_vert(Vec3::new(-hx, hy, 0.0));
            let apex = m.add_vert(Vec3::new(0.0, 0.0, h));
            m.add_face(vec![v0, v3, v2, v1], 1, None); // bottom (-Z)
            m.add_face(vec![v0, v1, apex], 1, None); // -Y
            m.add_face(vec![v1, v2, apex], 1, None); // +X
            m.add_face(vec![v2, v3, apex], 1, None); // +Y
            m.add_face(vec![v3, v0, apex], 1, None); // -X
            m.ensure_outward_winding();
            m
        };

        let stl_roundtrip = |m: &PolyMesh| -> PolyMesh {
            let bytes = export_mesh_bytes(m, "stl").expect("export stl");
            import_mesh_bytes(&bytes, "stl").expect("reimport stl")
        };

        // Wide-planform >= 60 deg spearheads with < 20 deg (14.8 deg) X-thickness taper -> Fail
        for (label, hy) in [
            ("spearhead_14.8deg_x_61deg_y", 11.8f64),
            ("spearhead_14.8deg_x_74deg_y", 15.0f64),
            ("spearhead_14.8deg_x_112deg_y", 30.0f64),
        ] {
            let pyr = make_rect_pyramid(2.6, hy, 20.0);
            for (kind, m) in [("polymesh", pyr.clone()), ("stl", stl_roundtrip(&pyr))] {
                let rep = audit_mesh(&m, x1c, pla, &DfmOptions::default());
                assert_eq!(
                    rep.checks["wall_thickness"],
                    DfmCheckStatus::Fail,
                    "{label} ({kind}) should fail wall_thickness: {:?}",
                    rep.issues
                );
                assert!(
                    rep.stats.min_wall_measured_mm.unwrap() < 0.25,
                    "{label} ({kind}) expected < 0.25 mm, got {:?}",
                    rep.stats.min_wall_measured_mm
                );
                assert!(
                    rep.stats.thin_wall_face_count >= 2,
                    "{label} ({kind}) expected >= 2 thin faces"
                );
            }
        }

        // Broad wide-planform pyramid (53.1 deg X-taper, 73.7 deg Y-planform) -> Pass
        let broad_pyr = stl_roundtrip(&make_rect_pyramid(10.0, 15.0, 20.0));
        let rep_broad = audit_mesh(&broad_pyr, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_broad.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "broad 53.1 deg rectangular pyramid should pass: {:?}",
            rep_broad.issues
        );
        assert_eq!(rep_broad.stats.thin_wall_face_count, 0);

        // Thin solid frustum cone_40_38_h1.33 -> Pass
        let cone_h133 = make_cone(20.0, 19.0, 1.33, 32, 1);
        let rep_h133 = audit_mesh(&cone_h133, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_h133.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "cone_40_38_h1.33 solid should pass: {:?}",
            rep_h133.issues
        );
        assert_eq!(rep_h133.stats.thin_wall_face_count, 0);
    }

    #[test]
    fn test_wide_planform_chisel_and_rounded_spearheads_fail() {
        use crate::core::export::export_mesh_bytes;
        use crate::core::import::import_mesh_bytes;

        let x1c = get_printer("bambu_x1c").unwrap();
        let pla = get_material("PLA").unwrap();
        let fuse = get_printer("formlabs_fuse_1p").unwrap();
        let pa12 = get_material("SLS_PA12").unwrap();

        let make_chisel_spearhead = |hx: f64, hy: f64, tip_w: f64, h: f64| -> PolyMesh {
            let tip_hx = 0.5 * tip_w;
            let mut m = PolyMesh::new();
            let v0 = m.add_vert(Vec3::new(-hx, -hy, 0.0));
            let v1 = m.add_vert(Vec3::new(hx, -hy, 0.0));
            let v2 = m.add_vert(Vec3::new(hx, hy, 0.0));
            let v3 = m.add_vert(Vec3::new(-hx, hy, 0.0));
            let tl = m.add_vert(Vec3::new(-tip_hx, 0.0, h));
            let tr = m.add_vert(Vec3::new(tip_hx, 0.0, h));
            m.add_face(vec![v0, v3, v2, v1], 1, None); // bottom (-Z)
            m.add_face(vec![v1, v2, tr], 1, None); // +X
            m.add_face(vec![v3, v0, tl], 1, None); // -X
            m.add_face(vec![v0, v1, tr, tl], 1, None); // -Y
            m.add_face(vec![v2, v3, tl, tr], 1, None); // +Y
            m.ensure_outward_winding();
            m
        };

        let make_rounded_chisel_spearhead = |hx: f64, hy: f64, tip_w: f64, h: f64| -> PolyMesh {
            let tip_hx = 0.5 * tip_w;
            let mut m = PolyMesh::new();
            let v0 = m.add_vert(Vec3::new(-hx, -hy, 0.0));
            let v1 = m.add_vert(Vec3::new(hx, -hy, 0.0));
            let v2 = m.add_vert(Vec3::new(hx, hy, 0.0));
            let v3 = m.add_vert(Vec3::new(-hx, hy, 0.0));
            let t0 = m.add_vert(Vec3::new(tip_hx, 0.0, h));
            let t1 = m.add_vert(Vec3::new(tip_hx / 3.0, 0.0, h + 0.045));
            let t2 = m.add_vert(Vec3::new(-tip_hx / 3.0, 0.0, h + 0.045));
            let t3 = m.add_vert(Vec3::new(-tip_hx, 0.0, h));
            m.add_face(vec![v0, v3, v2, v1], 1, None); // bottom (-Z)
            m.add_face(vec![v1, v2, t0], 1, None); // +X
            m.add_face(vec![v3, v0, t3], 1, None); // -X
            m.add_face(vec![v0, v1, t0], 1, None); // -Y cap fan
            m.add_face(vec![v0, t0, t1], 1, None);
            m.add_face(vec![v0, t1, t2], 1, None);
            m.add_face(vec![v0, t2, t3], 1, None);
            m.add_face(vec![v2, v3, t3], 1, None); // +Y cap fan
            m.add_face(vec![v2, t3, t2], 1, None);
            m.add_face(vec![v2, t2, t1], 1, None);
            m.add_face(vec![v2, t1, t0], 1, None);
            m.ensure_outward_winding();
            m
        };

        let stl_roundtrip = |m: &PolyMesh| -> PolyMesh {
            let bytes = export_mesh_bytes(m, "stl").expect("export stl");
            import_mesh_bytes(&bytes, "stl").expect("reimport stl")
        };

        for (label, hy, tip_w) in [
            ("chisel_74y_tip_0.001mm", 15.0f64, 0.001f64),
            ("chisel_74y_tip_0.2mm", 15.0f64, 0.2f64),
            ("chisel_74y_tip_0.35mm", 15.0f64, 0.35f64),
            ("chisel_112degY_tip_0.2mm", 30.0f64, 0.2f64),
        ] {
            let chisel = make_chisel_spearhead(2.6, hy, tip_w, 20.0);
            for (kind, m) in [("polymesh", chisel.clone()), ("stl", stl_roundtrip(&chisel))] {
                let rep = audit_mesh(&m, x1c, pla, &DfmOptions::default());
                assert_eq!(
                    rep.checks["wall_thickness"],
                    DfmCheckStatus::Fail,
                    "{label} ({kind}) should fail wall_thickness: {:?}",
                    rep.issues
                );
                assert!(
                    rep.stats.min_wall_measured_mm.unwrap() < 0.42,
                    "{label} ({kind}) expected < 0.42 mm, got {:?}",
                    rep.stats.min_wall_measured_mm
                );
                assert!(rep.stats.thin_wall_face_count >= 2);
            }
        }

        let rounded = make_rounded_chisel_spearhead(2.6, 15.0, 0.2, 20.0);
        for (kind, m) in [("polymesh", rounded.clone()), ("stl", stl_roundtrip(&rounded))] {
            let rep = audit_mesh(&m, x1c, pla, &DfmOptions::default());
            assert_eq!(
                rep.checks["wall_thickness"],
                DfmCheckStatus::Fail,
                "rounded_chisel_spearhead_0.2mm ({kind}) should fail wall_thickness: {:?}",
                rep.issues
            );
            assert!(rep.stats.min_wall_measured_mm.unwrap() < 0.42);
            assert!(rep.stats.thin_wall_face_count >= 2);
        }

        // SLS_PA12 on 0.1 mm chisel spearhead -> Fail
        let chisel_sls = stl_roundtrip(&make_chisel_spearhead(2.6, 15.0, 0.1, 20.0));
        let rep_sls = audit_mesh(&chisel_sls, fuse, pa12, &DfmOptions::default());
        assert_eq!(
            rep_sls.checks["wall_thickness"],
            DfmCheckStatus::Fail,
            "chisel_74y_0.1mm_SLS should fail wall_thickness: {:?}",
            rep_sls.issues
        );
        assert!(rep_sls.stats.min_wall_measured_mm.unwrap() < 0.335);

        // Broad 53.1-deg X-taper chisel pyramid (10 mm half-width, 0.2 mm ridge) -> Pass
        let broad_chisel = stl_roundtrip(&make_chisel_spearhead(10.0, 15.0, 0.2, 20.0));
        let rep_broad = audit_mesh(&broad_chisel, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_broad.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "broad 53.1-deg chisel pyramid should pass: {:?}",
            rep_broad.issues
        );
        assert_eq!(rep_broad.stats.thin_wall_face_count, 0);
    }

    #[test]
    fn test_audit_scene_oob_nan_and_empty_part_safety() {
        let p1s = get_printer("bambu_p1s").unwrap();
        let pla = get_material("PLA").unwrap();

        let mut valid_a = make_box(20.0, 20.0, 20.0, 1);
        valid_a.translate(Vec3::new(-20.0, 0.0, 10.0));
        let mut valid_b = make_box(20.0, 20.0, 20.0, 2);
        valid_b.translate(Vec3::new(20.0, 0.0, 10.0));

        // 1. OOB vertex index in scene part must not panic and must preserve clearance = Skipped
        let mut oob_a = valid_a.clone();
        oob_a.add_face(vec![0, 9999], 1, None);
        let mut scene_oob = Scene::new();
        scene_oob.strict_manifold = false;
        scene_oob.set_part("a", oob_a).unwrap();
        scene_oob.set_part("b", valid_b.clone()).unwrap();
        let rep_oob = audit_scene(&scene_oob, p1s, pla, &DfmOptions::default());
        assert!(!rep_oob.printable);
        assert_eq!(rep_oob.checks["watertight"], DfmCheckStatus::Fail);
        assert_eq!(rep_oob.checks["clearance"], DfmCheckStatus::Skipped);
        assert_eq!(rep_oob.checks["bed_adhesion"], DfmCheckStatus::Skipped);

        // 2. NaN vertex in scene part preserves clearance = Skipped (never overwrites with Fail)
        let mut nan_a = valid_a.clone();
        nan_a.verts[0].x = f64::NAN;
        let mut scene_nan = Scene::new();
        scene_nan.strict_manifold = false;
        scene_nan.set_part("a", nan_a).unwrap();
        scene_nan.set_part("b", valid_b).unwrap();
        let rep_nan = audit_scene(&scene_nan, p1s, pla, &DfmOptions::default());
        assert!(!rep_nan.printable);
        assert_eq!(rep_nan.checks["watertight"], DfmCheckStatus::Fail);
        assert_eq!(rep_nan.checks["clearance"], DfmCheckStatus::Skipped);
        assert_eq!(rep_nan.checks["bed_adhesion"], DfmCheckStatus::Skipped);

        // 3. Empty part in multi-part scene must fail watertight (printable = false), not silently pass
        let mut scene_empty = Scene::new();
        scene_empty.strict_manifold = false;
        scene_empty.set_part("a", valid_a).unwrap();
        scene_empty.set_part("b", PolyMesh::new()).unwrap();
        let rep_empty = audit_scene(&scene_empty, p1s, pla, &DfmOptions::default());
        assert!(!rep_empty.printable);
        assert_eq!(rep_empty.checks["watertight"], DfmCheckStatus::Fail);
        assert_eq!(rep_empty.checks["clearance"], DfmCheckStatus::Skipped);
        assert!(
            rep_empty
                .issues
                .iter()
                .any(|i| i.check == "watertight" && i.message.contains("'b'") || i.message.contains("empty")),
            "expected descriptive empty-part issue, got {:?}",
            rep_empty.issues
        );
    }

    #[test]
    fn test_two_pillar_plus_cantilever_fails_bridges() {
        use crate::lang::{eval_script, Dialect};

        let x1c = get_printer("bambu_x1c").unwrap();
        let pla = get_material("PLA").unwrap();

        let script = "\
p = box(0.010, 0.020, 0.020, at=(0.005, 0.010, 0.010))
  | add(box(0.010, 0.010, 0.020, at=(0.025, 0.010, 0.010)))
  | add(box(0.040, 0.020, 0.005, at=(0.020, 0.010, 0.0225)))";
        let mut sc = Scene::new();
        eval_script(&mut sc, Dialect::Pipe, script).unwrap();
        let mm = crate::print::units::scale_mesh_to_mm(sc.get_part("p").unwrap(), 1000.0);
        let rep = audit_mesh(&mm, x1c, pla, &DfmOptions::default());
        assert!(!rep.printable);
        assert_eq!(
            rep.checks["bridges"],
            DfmCheckStatus::Fail,
            "2-pillar + 10mm cantilever must fail bridges: {:?}",
            rep.issues
        );
        assert!(rep.stats.unsupported_ceiling_count > 0);
    }

    #[test]
    fn test_three_sided_sharp_needle_fails_while_broad_pyramid_passes() {
        use crate::core::export::export_mesh_bytes;
        use crate::core::import::import_mesh_bytes;

        let x1c = get_printer("bambu_x1c").unwrap();
        let pla = get_material("PLA").unwrap();

        // Sharp 3-sided needle (r_bot=5mm, r_top=0.1mm, h=40mm -> 0.2mm tip) -> Fail (both PolyMesh and STL)
        let needle = make_cone(5.0, 0.1, 40.0, 3, 1);
        let needle_stl = import_mesh_bytes(&export_mesh_bytes(&needle, "stl").unwrap(), "stl").unwrap();
        for (kind, m) in [("polymesh", needle), ("stl", needle_stl)] {
            let rep = audit_mesh(&m, x1c, pla, &DfmOptions::default());
            assert_eq!(
                rep.checks["wall_thickness"],
                DfmCheckStatus::Fail,
                "3-sided needle ({kind}) should fail wall_thickness: {:?}",
                rep.issues
            );
            assert!(
                rep.stats.min_wall_measured_mm.unwrap() < 0.42,
                "3-sided needle ({kind}) expected < 0.42 mm, got {:?}",
                rep.stats.min_wall_measured_mm
            );
            assert!(rep.stats.thin_wall_face_count > 0);
        }

        // Pointed 3-sided needle (r_top=0) -> Fail
        let pointed_needle = make_cone(5.0, 0.0, 40.0, 3, 1);
        let rep_pointed = audit_mesh(&pointed_needle, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_pointed.checks["wall_thickness"],
            DfmCheckStatus::Fail,
            "pointed 3-sided needle should fail wall_thickness: {:?}",
            rep_pointed.issues
        );

        // Broad 3-sided frustum (r_bot=20mm, r_top=5mm, h=20mm) -> Pass
        let broad_frustum = make_cone(20.0, 5.0, 20.0, 3, 1);
        let rep_broad_f = audit_mesh(&broad_frustum, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_broad_f.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "broad 3-sided frustum should pass: {:?}",
            rep_broad_f.issues
        );
        assert_eq!(rep_broad_f.stats.thin_wall_face_count, 0);

        // Broad 3-sided pointed pyramid (r_bot=20mm, r_top=0, h=15mm) -> Pass
        let broad_pyr = make_cone(20.0, 0.0, 15.0, 3, 1);
        let rep_broad_p = audit_mesh(&broad_pyr, x1c, pla, &DfmOptions::default());
        assert_eq!(
            rep_broad_p.checks["wall_thickness"],
            DfmCheckStatus::Pass,
            "broad 3-sided pyramid should pass: {:?}",
            rep_broad_p.issues
        );
        assert_eq!(rep_broad_p.stats.thin_wall_face_count, 0);
    }
