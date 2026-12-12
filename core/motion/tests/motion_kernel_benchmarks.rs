//! Aetheria Motion — Kernel Architecture Evolution 10-Scenario Benchmark & Verification Suite (§12).
//!
//! Proves real mathematical computation across all 10 required scenarios:
//! 1. Complex trajectory (arc-length FollowPath + LookAt + Orbit + Bounce)
//! 2. Quaternion rotation & parent-child transform hierarchy (+ cycle detection)
//! 3. Character Forward Kinematics (FK) & FABRIK Inverse Kinematics (IK) with joint limits
//! 4. Rigid body free-fall under gravity (analytical kinematics accuracy + ground plane)
//! 5. Two rigid bodies colliding (momentum transfer & restitution contact response)
//! 6. Multi-body joints (BallJoint, HingeJoint with limits, FixedJoint)
//! 7. Spring & Rope simulation (Hooke's law damped oscillation + rope tension limit)
//! 8. PBD Cloth simulation (gravity drape, pinned corners, ground collision)
//! 9. Multi-entity SimulationWorld compiled from UniversalMotionDoc JSON + deterministic bake/replay
//! 10. Forma Core PolyMesh used directly as static TriangleMesh collider & dynamic rigid body

use glam::{Quat, Vec3};
use motion::{
    compose_hierarchy, evaluate_motion_op, rigid_body_from_forma_mesh, BodyCreationSettings,
    ClothSim, JoltConstraint, JoltPhysicsSystem, KinematicChain, KinematicJoint, SimulationWorld,
    TransformState, UniversalMotionDoc,
};
use motion::lang::{
    eval_universal_motion_doc, parse_universal_doc_to_ir, topo_sort_entities, MotionEntityIr,
    MotionOpIr, MotionOpKind,
};
use std::collections::BTreeMap;
use std::time::Instant;

#[test]
fn bench_01_complex_trajectory_and_all_16_motion_ops() {
    let t0 = Instant::now();
    let path_op = MotionOpIr {
        id: "fly".into(),
        target: "drone".into(),
        op: MotionOpKind::FollowPath,
        t_start: 0.0,
        t_end: 2.0,
        ease: "linear".into(),
        weight: 1.0,
        vec_param: Vec3::ZERO,
        secondary_target: None,
        path_points: vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 1.5, 0.0),
            Vec3::new(4.0, 0.5, 3.0),
            Vec3::new(6.0, 2.0, 3.0),
        ],
        scalar_params: BTreeMap::new(),
    };
    let lookup = BTreeMap::new();
    let s0 = evaluate_motion_op(&path_op, TransformState::default(), &lookup, 0.0);
    let smid = evaluate_motion_op(&path_op, TransformState::default(), &lookup, 1.0);
    let s1 = evaluate_motion_op(&path_op, TransformState::default(), &lookup, 2.0);
    assert!((s0.pos - Vec3::ZERO).length() < 1e-4);
    assert!((s1.pos - Vec3::new(6.0, 2.0, 3.0)).length() < 1e-3);
    assert!(smid.pos.x > 1.5 && smid.pos.x < 4.5);
    assert!((smid.rot.length() - 1.0).abs() < 1e-5);

    // Ensure all 16 canonical MotionOpKind variants execute cleanly without NaN
    for &kind in MotionOpKind::ALL {
        let op = MotionOpIr {
            id: format!("op_{kind:?}"),
            target: "a".into(),
            op: kind,
            t_start: 0.0,
            t_end: 1.0,
            ease: "smoothstep".into(),
            weight: 1.0,
            vec_param: Vec3::new(1.0, 2.0, 0.5),
            secondary_target: None,
            path_points: vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)],
            scalar_params: BTreeMap::new(),
        };
        let st = evaluate_motion_op(&op, TransformState::default(), &lookup, 0.5);
        assert!(st.pos.is_finite() && st.rot.is_finite() && st.scale.is_finite());
    }
    println!(
        "[Bench 01] Complex trajectory + 16 ops: PASS ({:.2} ms)",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_02_quaternion_rotation_and_transform_hierarchy_with_cycle_rejection() {
    let t0 = Instant::now();
    let mut parents = BTreeMap::new();
    parents.insert("root".into(), None);
    parents.insert("arm".into(), Some("root".into()));
    parents.insert("hand".into(), Some("arm".into()));

    let mut locals = BTreeMap::new();
    locals.insert(
        "root".into(),
        TransformState {
            pos: Vec3::new(1.0, 0.0, 0.0),
            rot: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::ONE,
            ..Default::default()
        },
    );
    locals.insert(
        "arm".into(),
        TransformState {
            pos: Vec3::new(0.0, 0.0, 2.0),
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
            ..Default::default()
        },
    );
    locals.insert(
        "hand".into(),
        TransformState {
            pos: Vec3::new(0.0, 1.0, 0.0),
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
            ..Default::default()
        },
    );

    let order = vec!["root".into(), "arm".into(), "hand".into()];
    let world = compose_hierarchy(&order, &parents, &locals);
    // Root rotated +90 deg around Y maps +Z (0,0,2) -> +X (2,0,0), so world hand pos = (3, 1, 0)
    let hand_pos = world["hand"].pos;
    assert!(
        (hand_pos - Vec3::new(3.0, 1.0, 0.0)).length() < 1e-4,
        "got {hand_pos:?}"
    );

    // Verify cyclic parent-child hierarchy is rejected loudly by topo_sort_entities
    let mut cyclic = BTreeMap::new();
    cyclic.insert(
        "a".into(),
        MotionEntityIr {
            id: "a".into(),
            parent: Some("b".into()),
            initial_pos: Vec3::ZERO,
            initial_rot: Quat::IDENTITY,
            initial_scale: Vec3::ONE,
            dynamic_physics: false,
            mass: 1.0,
        },
    );
    cyclic.insert(
        "b".into(),
        MotionEntityIr {
            id: "b".into(),
            parent: Some("a".into()),
            initial_pos: Vec3::ZERO,
            initial_rot: Quat::IDENTITY,
            initial_scale: Vec3::ONE,
            dynamic_physics: false,
            mass: 1.0,
        },
    );
    assert!(
        topo_sort_entities(&cyclic).is_err(),
        "cyclic hierarchy must be rejected"
    );
    println!(
        "[Bench 02] Quaternion hierarchy + cycle check: PASS ({:.2} ms)",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_03_character_fk_and_fabrik_ik_kinematics() {
    let t0 = Instant::now();
    let mut arm = KinematicChain {
        root_pos: Vec3::new(0.0, 1.4, 0.0),
        root_rot: Quat::IDENTITY,
        joints: vec![
            KinematicJoint {
                name: "upper_arm".into(),
                length: 0.35,
                local_rot: Quat::IDENTITY,
                max_bend_rad: 2.4,
            },
            KinematicJoint {
                name: "forearm".into(),
                length: 0.32,
                local_rot: Quat::IDENTITY,
                max_bend_rad: 2.4,
            },
            KinematicJoint {
                name: "hand".into(),
                length: 0.12,
                local_rot: Quat::IDENTITY,
                max_bend_rad: 1.8,
            },
        ],
    };
    let fk_rest = arm.solve_fk();
    assert!((fk_rest[3] - Vec3::new(0.0, 1.4 + 0.79, 0.0)).length() < 1e-4);

    let target = Vec3::new(0.45, 1.65, 0.25);
    let solved = arm.solve_ik_fabrik(target, 24, 1e-4);
    let err = (solved[3] - target).length();
    assert!(err < 1e-3, "FABRIK end-effector error too large: {err}");
    // Verify bone lengths are strictly preserved
    assert!(((solved[1] - solved[0]).length() - 0.35).abs() < 1e-4);
    assert!(((solved[2] - solved[1]).length() - 0.32).abs() < 1e-4);
    assert!(((solved[3] - solved[2]).length() - 0.12).abs() < 1e-4);
    println!(
        "[Bench 03] FK + FABRIK IK (err={err:.6}m): PASS ({:.2} ms)",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_04_rigid_body_gravity_free_fall_and_ground_landing() {
    let t0 = Instant::now();
    let mut pw = JoltPhysicsSystem::new();
    pw.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let mut ball = BodyCreationSettings::dynamic_sphere("ball", Vec3::new(0.0, 5.0, 0.0), 0.25, 2.0);
    ball.linear_damping = 0.0;
    ball.restitution = 0.5;
    let ball_id = pw.add_body(ball);

    // Check analytical free-fall at t = 0.5s: y = 5.0 - 0.5 * 9.81 * 0.25 = 3.77375
    let dt = 1.0 / 120.0;
    for _ in 0..60 {
        pw.update(dt);
    }
    let y_half = pw.body(ball_id).unwrap().position.y;
    let analytical = 5.0 - 0.5 * 9.81 * 0.25;
    assert!(
        (y_half - analytical).abs() < 0.05,
        "free-fall mismatch: sim={y_half} vs {analytical}"
    );

    // Continue until ball lands & settles above ground plane (y >= radius - eps)
    for _ in 0..360 {
        pw.update(dt);
    }
    let y_final = pw.body(ball_id).unwrap().position.y;
    assert!(
        y_final >= 0.24 && y_final < 1.2,
        "ball must rest on ground, got y={y_final}"
    );
    println!("[Bench 04] Gravity free-fall & landing (y_0.5s={y_half:.3} vs {analytical:.3}): PASS ({:.2} ms)", t0.elapsed().as_secs_f64() * 1000.0);
}

#[test]
fn bench_05_two_rigid_bodies_collision_response() {
    let t0 = Instant::now();
    let mut pw = JoltPhysicsSystem::new();
    pw.gravity = Vec3::ZERO;
    let mut a = BodyCreationSettings::dynamic_sphere("a", Vec3::new(-1.0, 0.0, 0.0), 0.4, 1.0);
    a.restitution = 0.9;
    a.linear_damping = 0.0;

    let mut b = BodyCreationSettings::dynamic_sphere("b", Vec3::new(1.0, 0.0, 0.0), 0.4, 1.0);
    b.restitution = 0.9;
    b.linear_damping = 0.0;

    let id_a = pw.add_body(a);
    let id_b = pw.add_body(b);
    pw.set_linear_velocity(id_a, Vec3::new(3.0, 0.0, 0.0));

    let mut had_contact = false;
    for _ in 0..90 {
        pw.update(1.0 / 120.0);
        if !pw.last_contacts.is_empty() {
            had_contact = true;
        }
    }
    assert!(had_contact, "spheres must collide");
    let va_x = pw.body(id_a).unwrap().linear_velocity.x;
    let vb_x = pw.body(id_b).unwrap().linear_velocity.x;
    assert!(
        vb_x > 2.2,
        "stationary sphere B must gain momentum, got vx={vb_x}"
    );
    assert!(
        va_x < 0.8,
        "striker sphere A must lose momentum, got vx={va_x}"
    );
    // Total linear momentum conservation (m_a = m_b = 1.0 -> va + vb == 3.0)
    assert!(
        ((va_x + vb_x) - 3.0).abs() < 0.15,
        "momentum not conserved: {}",
        va_x + vb_x
    );
    println!(
        "[Bench 05] 2-body collision (va={va_x:.2}, vb={vb_x:.2}, sum={:.2}): PASS ({:.2} ms)",
        va_x + vb_x,
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_06_articulated_joints_ball_hinge_and_fixed() {
    let t0 = Instant::now();
    let mut pw = JoltPhysicsSystem::new();
    let anchor_id = pw.add_body(BodyCreationSettings::static_box(
        "anchor",
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::splat(0.1),
    ));
    let link1_id = pw.add_body(BodyCreationSettings::dynamic_box(
        "link1",
        Vec3::new(0.5, 3.0, 0.0),
        Vec3::new(0.25, 0.08, 0.08),
        1.0,
    ));
    let link2_id = pw.add_body(BodyCreationSettings::dynamic_box(
        "link2",
        Vec3::new(1.0, 3.0, 0.0),
        Vec3::new(0.25, 0.08, 0.08),
        1.0,
    ));
    let tip_id = pw.add_body(BodyCreationSettings::dynamic_sphere(
        "tip",
        Vec3::new(1.3, 3.0, 0.0),
        0.1,
        0.5,
    ));

    pw.add_constraint(JoltConstraint::Point {
        body_a: anchor_id,
        body_b: link1_id,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::new(-0.5, 0.0, 0.0),
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    pw.add_constraint(JoltConstraint::Hinge {
        body_a: link1_id,
        body_b: link2_id,
        anchor_a: Vec3::new(0.25, 0.0, 0.0),
        anchor_b: Vec3::new(-0.25, 0.0, 0.0),
        axis_a: Vec3::Z,
        axis_b: Vec3::Z,
        min_angle_rad: -1.2,
        max_angle_rad: 1.2,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    pw.add_constraint(JoltConstraint::Fixed {
        body_a: link2_id,
        body_b: tip_id,
        anchor_a: Vec3::new(0.3, 0.0, 0.0),
        anchor_b: Vec3::ZERO,
        rel_rot: Quat::IDENTITY,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });

    for _ in 0..120 {
        pw.update(1.0 / 60.0);
    }
    let l1 = pw.body(link1_id).unwrap();
    let l2 = pw.body(link2_id).unwrap();
    let tp = pw.body(tip_id).unwrap();
    assert!(l1.position.is_finite() && l2.position.is_finite() && tp.position.is_finite());
    // Fixed joint keeps tip locked at anchor_a offset from link2
    let fixed_err = (tp.position - (l2.position + l2.rotation * Vec3::new(0.3, 0.0, 0.0))).length();
    assert!(fixed_err < 1e-3, "FixedJoint drifted: {fixed_err}");
    println!(
        "[Bench 06] Ball + Hinge + Fixed joints (fixed_err={fixed_err:.6}): PASS ({:.2} ms)",
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_07_spring_and_rope_simulation() {
    let t0 = Instant::now();
    let mut pw = JoltPhysicsSystem::new();
    let ceiling_id = pw.add_body(BodyCreationSettings::static_box(
        "ceiling",
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::splat(0.1),
    ));
    let spring_id = pw.add_body(BodyCreationSettings::dynamic_sphere(
        "spring_bob",
        Vec3::new(-1.0, 2.5, 0.0),
        0.15,
        1.0,
    ));
    let rope_id = pw.add_body(BodyCreationSettings::dynamic_sphere(
        "rope_bob",
        Vec3::new(1.0, 3.0, 0.0),
        0.15,
        1.0,
    ));

    pw.add_constraint(JoltConstraint::Spring {
        body_a: ceiling_id,
        body_b: spring_id,
        rest_length: 1.0,
        stiffness: 65.0,
        damping: 3.5,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    pw.add_constraint(JoltConstraint::Distance {
        body_a: ceiling_id,
        body_b: rope_id,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::ZERO,
        min_dist: 0.0,
        max_dist: 1.5,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });

    for _ in 0..180 {
        pw.update(1.0 / 60.0);
    }
    let rope_dist = (pw.body(rope_id).unwrap().position - pw.body(ceiling_id).unwrap().position).length();
    let spring_y = pw.body(spring_id).unwrap().position.y;
    assert!(
        rope_dist <= 1.55,
        "rope stretched past max length: {rope_dist}"
    );
    assert!(
        spring_y > 1.5 && spring_y < 3.8,
        "spring bob unstable: y={spring_y}"
    );
    println!("[Bench 07] Spring & Rope (rope_dist={rope_dist:.3}<=1.5, spring_y={spring_y:.3}): PASS ({:.2} ms)", t0.elapsed().as_secs_f64() * 1000.0);
}

#[test]
fn bench_08_pbd_cloth_simulation() {
    let t0 = Instant::now();
    let mut cloth = ClothSim::new_grid(Vec3::new(0.0, 2.0, 0.0), 8, 8, 0.15);
    let pin0 = cloth.positions[0];
    let pin1 = cloth.positions[7];
    for _ in 0..120 {
        cloth.step(1.0 / 60.0, Vec3::new(0.0, -9.81, 0.0), 6);
    }
    assert!(
        (cloth.positions[0] - pin0).length() < 1e-6,
        "pin 0 must stay fixed"
    );
    assert!(
        (cloth.positions[7] - pin1).length() < 1e-6,
        "pin 1 must stay fixed"
    );
    let bottom_mid = cloth.positions[7 * 8 + 4];
    assert!(
        bottom_mid.y < 1.8 && bottom_mid.y >= 0.0,
        "cloth must drape naturally: y={}",
        bottom_mid.y
    );
    for p in &cloth.positions {
        assert!(p.is_finite() && p.y >= 0.0);
    }
    println!(
        "[Bench 08] PBD Cloth 8x8 drape (bottom_y={:.3}m): PASS ({:.2} ms)",
        bottom_mid.y,
        t0.elapsed().as_secs_f64() * 1000.0
    );
}

#[test]
fn bench_09_simulation_world_universal_json_and_deterministic_replay() {
    let t0 = Instant::now();
    let raw = include_str!("../examples/complex_multidomain.json");
    let doc: UniversalMotionDoc =
        serde_json::from_str(raw).expect("parse complex_multidomain.json");
    let ir =
        parse_universal_doc_to_ir(&doc).expect("compile UniversalMotionDoc -> MotionIrProgram");
    assert!(!ir.ops.is_empty() && !ir.entities.is_empty());

    let mut w1 = eval_universal_motion_doc(&doc).expect("build world 1");
    let mut w2 = eval_universal_motion_doc(&doc).expect("build world 2");
    let n1 = w1.bake(2.0);
    let n2 = w2.bake(2.0);
    assert_eq!(n1, n2);
    let s1 = w1.sample_cached(1.0).expect("cached sample 1");
    let s2 = w2.sample_cached(1.0).expect("cached sample 2");
    assert_eq!(s1.transforms.len(), s2.transforms.len());
    for (k, v1) in &s1.transforms {
        let v2 = &s2.transforms[k];
        assert!(
            (v1.pos - v2.pos).length() < 1e-7,
            "non-deterministic replay on {k}"
        );
    }
    println!("[Bench 09] UniversalMotionDoc -> IR -> SimulationWorld deterministic bake ({n1} frames): PASS ({:.2} ms)", t0.elapsed().as_secs_f64() * 1000.0);
}

#[test]
fn bench_10_forma_core_mesh_as_collider_and_rigid_body() {
    let t0 = Instant::now();
    // 1. Construct a 3D ramp/platform directly with Forma Core
    let mut ramp_mesh = geometry::core::primitives::make_box(4.0, 0.3, 4.0, 1);
    ramp_mesh.rotate_deg(0.0, 0.0, 12.0); // tilted 12 deg so a ball rolls off!
    let ramp_body = rigid_body_from_forma_mesh(
        "forma_ramp",
        &ramp_mesh,
        2000.0,
        Vec3::new(0.0, 1.0, 0.0),
        true,
    )
    .expect("build static TriangleMesh collider from Forma PolyMesh");

    // 2. Construct a dynamic Forma box rigid body (mass derived from density * Forma volume)
    let crate_mesh = geometry::core::primitives::make_box(0.5, 0.5, 0.5, 2);
    let crate_body = rigid_body_from_forma_mesh(
        "forma_crate",
        &crate_mesh,
        800.0,
        Vec3::new(2.5, 3.0, 0.0),
        false,
    )
    .expect("build dynamic rigid body from Forma PolyMesh");
    assert!(
        (crate_body.mass - 100.0).abs() < 1.0,
        "expected ~100kg (800 * 0.125m^3), got {}",
        crate_body.mass
    );

    let mut world = SimulationWorld::default();
    world.enable_jolt_physics(0.0);
    world.jolt.add_body(ramp_body);
    world.jolt.add_body(crate_body);
    world.jolt.add_body(BodyCreationSettings::dynamic_sphere(
        "ball",
        Vec3::new(0.0, 2.5, 0.0),
        0.25,
        1.5,
    ));

    let mut hit_forma_ramp = false;
    for _ in 0..180 {
        let snap = world.step_fixed();
        if snap
            .contacts
            .iter()
            .any(|c| c.body_a == "forma_ramp" || c.body_b == "forma_ramp")
        {
            hit_forma_ramp = true;
        }
    }
    assert!(
        hit_forma_ramp,
        "ball must collide against Forma TriangleMesh ramp collider"
    );
    let crate_y = world.jolt.body_by_label("forma_crate").unwrap().position.y;
    assert!(
        crate_y >= 0.2 && crate_y < 1.0,
        "Forma dynamic crate must fall & land on ground, got y={crate_y}"
    );
    println!("[Bench 10] Forma PolyMesh -> TriangleMesh collider & dynamic rigid body (crate_y={crate_y:.3}): PASS ({:.2} ms)", t0.elapsed().as_secs_f64() * 1000.0);
}
