//! 6-Category Rig Kernel Benchmark & Verification Suite (`rig_kernel_benchmarks.rs`).
//!
//! Proves that `rig-core` + `rig-lang` + `grammar/aetheria_rig.gbnf` supports arbitrary
//! compositional rigs (humanoid, quadruped dragon, 4-wheel vehicle, 8-legged spider),
//! direct `forma-core` PolyMesh skinning (DQS vs LBS), and transactional rollback.

use geometry::core::primitives::make_cylinder;
use glam::Vec3;
use rigging::{evaluate_dqs_skinning, evaluate_lbs_skinning, RigSystem};
use rigging::lang::{eval_rig_script, eval_rig_script_with_meshes, SPEC_RIG_GBNF};
use std::collections::BTreeMap;

#[test]
fn bench_01_humanoid_mirror_and_ik() {
    let mut rig = RigSystem::new();
    let script = r#"
        bone("pelvis", parent=none, head=(0, 1.0, 0), tail=(0, 1.15, 0))
        bone("spine", parent="pelvis", head=(0, 1.15, 0), tail=(0, 1.45, 0))
        bone("head", parent="spine", head=(0, 1.45, 0), tail=(0, 1.70, 0))

        bone("arm_l_upper", parent="spine", head=(0.20, 1.40, 0), tail=(0.50, 1.40, 0))
        bone("arm_l_fore", parent="arm_l_upper", head=(0.50, 1.40, 0), tail=(0.80, 1.40, 0))
        limit("arm_l_fore", min=(-10, -135, -10), max=(10, 5, 10))

        mirror("arm_l", "arm_r", axis="x")

        ik("reach_r", tip="arm_r_fore", chain=2, target=(-0.55, 1.65, 0.25), pole=(-0.35, 1.35, -0.30), weight=1.0)
    "#;

    let obs = eval_rig_script(&mut rig, script).expect("humanoid rig script should succeed");
    assert_eq!(obs.bone_count, 7);
    assert!(rig.skeleton.bones.contains_key("arm_r_upper"));
    assert!(rig.skeleton.bones.contains_key("arm_r_fore"));

    // Verify mirrored rest X coordinate
    assert!((rig.skeleton.bones["arm_r_upper"].head.x + 0.20).abs() < 1e-4);

    let poses = rig.evaluate().expect("humanoid evaluate");
    let tip = poses["arm_r_fore"].world_tail;
    let target = Vec3::new(-0.55, 1.65, 0.25);
    let err = (tip - target).length();
    assert!(
        err < 0.08,
        "Humanoid IK tip should converge close to target; err={err:.4}, tip={tip:?}"
    );
}

#[test]
fn bench_02_quadruped_dragon_wings_tail_drivers() {
    let mut rig = RigSystem::new();
    let script = r#"
        bone("pelvis", parent=none, head=(0, 1.2, 0), tail=(0, 1.2, 0.6))
        bone("chest", parent="pelvis", head=(0, 1.2, 0.6), tail=(0, 1.3, 1.4))
        bone("neck", parent="chest", head=(0, 1.3, 1.4), tail=(0, 1.6, 2.0))
        bone("head", parent="neck", head=(0, 1.6, 2.0), tail=(0, 1.6, 2.5))
        bone("jaw", parent="head", head=(0, 1.5, 2.1), tail=(0, 1.45, 2.45))

        # 5-segment articulated dragon tail
        chain("tail", parent="pelvis", pts=[(0, 1.2, 0), (0, 1.1, -0.6), (0, 1.0, -1.2), (0, 0.9, -1.8), (0, 0.85, -2.4), (0, 0.85, -3.0)])

        # Left front & hind legs + left wing, then mirrored across X
        chain("leg_l_front", parent="chest", pts=[(0.35, 1.2, 1.2), (0.40, 0.6, 1.2), (0.40, 0.0, 1.25)])
        chain("leg_l_hind", parent="pelvis", pts=[(0.35, 1.15, 0.1), (0.40, 0.6, 0.0), (0.40, 0.0, 0.05)])
        chain("wing_l", parent="chest", pts=[(0.30, 1.35, 1.1), (1.30, 1.65, 0.9), (2.50, 1.75, 0.5)])

        mirror("leg_l", "leg_r", axis="x")
        mirror("wing_l", "wing_r", axis="x")

        ctrl("wing_flap", value=1.0)
        ctrl("jaw_open", value=0.8)
        driver("wing_l_0", channel="rot_z", ctrl="wing_flap", mult=35.0, offset=0.0)
        driver("wing_r_0", channel="rot_z", ctrl="wing_flap", mult=-35.0, offset=0.0)
        driver("jaw", channel="rot_x", ctrl="jaw_open", mult=40.0, offset=0.0)
    "#;

    let obs = eval_rig_script(&mut rig, script).expect("dragon rig should succeed");
    assert_eq!(obs.bone_count, 22);
    assert_eq!(obs.control_count, 2);
    assert_eq!(obs.constraint_count, 3);

    let poses = rig.evaluate().expect("dragon evaluate");
    // Wing tips should lift upward symmetrically due to wing_flap driver
    let left_wing_tip = poses["wing_l_1"].world_tail;
    let right_wing_tip = poses["wing_r_1"].world_tail;
    assert!(
        left_wing_tip.y > 2.2,
        "left wing should lift: {left_wing_tip:?}"
    );
    assert!(
        (left_wing_tip.y - right_wing_tip.y).abs() < 1e-3,
        "wings should flap symmetrically: L={left_wing_tip:?}, R={right_wing_tip:?}"
    );
    assert!(poses.contains_key("tail_4"));
}

#[test]
fn bench_03_vehicle_chassis_wheels_steering_doors() {
    let mut rig = RigSystem::new();
    let script = r#"
        bone("chassis", parent=none, head=(0, 0.5, 0), tail=(0, 0.5, 2.0))
        bone("wheel_fl", parent="chassis", head=(0.8, 0.35, 1.3), tail=(0.8, 0.35, 1.65))
        bone("wheel_fr", parent="chassis", head=(-0.8, 0.35, 1.3), tail=(-0.8, 0.35, 1.65))
        bone("wheel_rl", parent="chassis", head=(0.8, 0.35, -1.2), tail=(0.8, 0.35, -0.85))
        bone("wheel_rr", parent="chassis", head=(-0.8, 0.35, -1.2), tail=(-0.8, 0.35, -0.85))
        bone("door_l", parent="chassis", head=(0.85, 0.7, 0.6), tail=(0.85, 0.7, -0.3))
        limit("door_l", min=(0, -65, 0), max=(0, 0, 0))
        mirror("door_l", "door_r", axis="x")

        ctrl("steer", value=1.0)
        driver("wheel_fl", channel="rot_y", ctrl="steer", mult=28.0, offset=0.0)
        driver("wheel_fr", channel="rot_y", ctrl="steer", mult=28.0, offset=0.0)

        # Intentionally over-rotate door_l beyond -65 deg limit to verify clamping
        pose("door_l", rot=(0, -85, 0))
    "#;

    let obs = eval_rig_script(&mut rig, script).expect("vehicle rig should succeed");
    assert_eq!(obs.bone_count, 7);

    let poses = rig.evaluate().expect("vehicle evaluate");
    let (_, door_yaw, _) = poses["door_l"].world_rot.to_euler(glam::EulerRot::XYZ);
    assert!(
        (door_yaw.to_degrees() - (-65.0)).abs() < 1.0,
        "door_l should be clamped at -65 deg, got {:.2} deg",
        door_yaw.to_degrees()
    );
    let (_, wheel_yaw, _) = poses["wheel_fl"].world_rot.to_euler(glam::EulerRot::XYZ);
    assert!(
        wheel_yaw.to_degrees().abs() > 20.0,
        "front wheel should steer via driver, got {:.2} deg",
        wheel_yaw.to_degrees()
    );
}

#[test]
fn bench_04_spider_eight_legs_ik() {
    let mut rig = RigSystem::new();
    let script = r#"
        bone("thorax", parent=none, head=(0, 0.4, 0), tail=(0, 0.4, 0.35))
        chain("leg_l1", parent="thorax", pts=[(0.15, 0.4, 0.25), (0.55, 0.55, 0.40), (0.85, 0.0, 0.55)])
        chain("leg_l2", parent="thorax", pts=[(0.15, 0.4, 0.12), (0.58, 0.55, 0.15), (0.90, 0.0, 0.20)])
        chain("leg_l3", parent="thorax", pts=[(0.15, 0.4, -0.02), (0.58, 0.55, -0.08), (0.90, 0.0, -0.15)])
        chain("leg_l4", parent="thorax", pts=[(0.15, 0.4, -0.15), (0.55, 0.55, -0.35), (0.85, 0.0, -0.50)])
        mirror("leg_l", "leg_r", axis="x")

        ik("step_l1", tip="leg_l1_1", chain=2, target=(0.80, 0.15, 0.60), weight=1.0)
        ik("step_r1", tip="leg_r1_1", chain=2, target=(-0.80, 0.15, 0.60), weight=1.0)
    "#;

    let obs = eval_rig_script(&mut rig, script).expect("spider rig should succeed");
    assert_eq!(obs.bone_count, 17); // 1 thorax + 8 legs * 2 segments

    let poses = rig.evaluate().expect("spider evaluate");
    let err_l = (poses["leg_l1_1"].world_tail - Vec3::new(0.80, 0.15, 0.60)).length();
    let err_r = (poses["leg_r1_1"].world_tail - Vec3::new(-0.80, 0.15, 0.60)).length();
    assert!(
        err_l < 0.05 && err_r < 0.05,
        "spider IK err_l={err_l:.4}, err_r={err_r:.4}"
    );
}

#[test]
fn bench_05_forma_mesh_auto_bind_dqs_vs_lbs() {
    // Generate a real Forma Core PolyMesh cylinder along Y (height 2.0, radius 0.25)
    let limb_mesh = make_cylinder(0.25, 2.0, 16, 12);
    let prop_mesh = make_cylinder(0.10, 0.30, 8, 2);

    let mut meshes = BTreeMap::new();
    meshes.insert("limb".to_string(), limb_mesh.clone());
    meshes.insert("bracer".to_string(), prop_mesh.clone());

    let mut rig = RigSystem::new();
    let script = r#"
        bone("upper", parent=none, head=(0, -1.0, 0), tail=(0, 0.0, 0))
        bone("lower", parent="upper", head=(0, 0.0, 0), tail=(0, 1.0, 0))
        bind_auto("limb", bones=["upper", "lower"], falloff=2.5)
        bind_rigid("bracer", bone="lower")
        pose("lower", rot=(0, 0, 90))
    "#;

    let obs = eval_rig_script_with_meshes(&mut rig, script, &meshes)
        .expect("forma mesh bind script should succeed");
    assert_eq!(obs.binding_count, 2);

    let poses = rig.evaluate().expect("limb evaluate");
    let limb_binding = &rig.bindings["limb"];

    let lbs_verts = evaluate_lbs_skinning(&limb_mesh, &poses, limb_binding).expect("LBS");
    let dqs_verts =
        evaluate_dqs_skinning(&limb_mesh, &rig.skeleton, &poses, limb_binding).expect("DQS");
    assert_eq!(lbs_verts.len(), limb_mesh.verts.len());
    assert_eq!(dqs_verts.len(), limb_mesh.verts.len());

    // Ensure every deformed vertex is finite
    assert!(lbs_verts.iter().all(|p| p.is_finite()));
    assert!(dqs_verts.iter().all(|p| p.is_finite()));

    // At the elbow joint (rest y ≈ 0), DQS preserves cross-section thickness better than LBS
    let mut lbs_joint_dist = 0.0f32;
    let mut dqs_joint_dist = 0.0f32;
    let mut count = 0usize;
    for (i, v) in limb_mesh.verts.iter().enumerate() {
        if v.y.abs() < 0.15 {
            lbs_joint_dist += lbs_verts[i].length();
            dqs_joint_dist += dqs_verts[i].length();
            count += 1;
        }
    }
    assert!(count > 0, "should find vertices near elbow joint");
    let avg_lbs = lbs_joint_dist / count as f32;
    let avg_dqs = dqs_joint_dist / count as f32;
    assert!(
        avg_dqs >= avg_lbs,
        "DQS should preserve joint volume >= LBS (avg_dqs={avg_dqs:.4}, avg_lbs={avg_lbs:.4})"
    );
}

#[test]
fn bench_06_transactional_rollback_cycle_rejection_and_gbnf() {
    let mut rig = RigSystem::new();
    let init = r#"
        bone("root", parent=none, head=(0, 0, 0), tail=(0, 1, 0))
    "#;
    let obs = eval_rig_script(&mut rig, init).expect("init rig");
    assert_eq!(obs.bone_count, 1);

    // Invalid script: adds a bone then references a missing bone -> must roll back completely
    let bad_script = r#"
        bone("temp_child", parent="root", head=(0, 1, 0), tail=(0, 2, 0))
        ik("broken", tip="nonexistent_bone", chain=2, target=(1, 1, 1))
    "#;
    let err = eval_rig_script(&mut rig, bad_script).expect_err("bad script must fail");
    assert!(err.contains("nonexistent_bone"));
    assert_eq!(
        rig.skeleton.bones.len(),
        1,
        "transactional rollback must leave rig untouched"
    );
    assert!(!rig.skeleton.bones.contains_key("temp_child"));

    // Cyclic hierarchy must be rejected and rolled back
    let cycle_script = r#"
        bone("a", parent="b", head=(0, 0, 0), tail=(0, 1, 0))
        bone("b", parent="a", head=(0, 1, 0), tail=(0, 2, 0))
    "#;
    let cycle_err = eval_rig_script(&mut rig, cycle_script).expect_err("cycle must be rejected");
    assert!(cycle_err.contains("cyclic"));
    assert_eq!(rig.skeleton.bones.len(), 1);

    // GBNF grammar completeness check
    for op in [
        "bone",
        "chain",
        "mirror",
        "ik",
        "aim",
        "copy_rot",
        "limit",
        "ctrl",
        "driver",
        "pose",
        "bind_rigid",
        "bind_auto",
    ] {
        assert!(
            SPEC_RIG_GBNF.contains(&format!("\"{op}\"")),
            "grammar/aetheria_rig.gbnf missing op '{op}'"
        );
    }
}
