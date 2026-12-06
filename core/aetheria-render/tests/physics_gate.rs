//! Analytical, collision, constraint, and determinism gates for `BLENDER-PARITY-ROADMAP.md` §10.2 & §10.5.

use aetheria_render::rigid_body::{
    simulate_physics_scene, validate_physics_scene, PhysicsBodyKind, PhysicsBodySpec,
    PhysicsJointKind, PhysicsJointSpec, PhysicsSceneSpec, PhysicsWorld, RigidBody,
    DEFAULT_FIXED_DT,
};

const G: f32 = 9.81;
const DT: f32 = DEFAULT_FIXED_DT;

fn steps(sec: f32) -> usize {
    (sec / DT).round() as usize
}

#[test]
fn free_fall_matches_analytic() {
    let mut body = RigidBody::new_sphere(0.45, 0.11).expect("valid sphere");
    body.set_position([0.0, 10.0, 0.0]);
    body.set_velocity([0.0, 0.0, 0.0]);
    let t = 2.0f32;
    for _ in 0..steps(t) {
        body.step(DT).expect("step");
    }
    let expected = 10.0 - 0.5 * G * t * t;
    let got = body.position()[1];
    assert!(
        (got - expected).abs() < 0.02,
        "free-fall y={}, expected={} (err={})",
        got,
        expected,
        (got - expected).abs()
    );
}

#[test]
fn bounce_restitution_is_within_tolerance() {
    // Ball of radius 0.10m dropped with center at y = 1.10m -> bottom height = 1.00m.
    // Restitution 0.6 against y=0 floor (restitution 1.0 + Multiply) -> analytic bounce height = 0.36m -> center y = 0.46m.
    let mut ball = PhysicsBodySpec::sphere("ball", 0.45, 0.10);
    ball.position = [0.0, 1.10, 0.0];
    ball.restitution = 0.6;
    ball.linear_damping = 0.0;

    let scene = PhysicsSceneSpec {
        fixed_dt: DT,
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), ball],
        ..Default::default()
    };
    let mut world = PhysicsWorld::from_scene(&scene).expect("world");

    let mut hit_floor = false;
    let mut bounce_peak_bottom_y = 0.0f32;
    for _ in 0..steps(1.2) {
        world.step(DT);
        let pose = world.body_pose("ball").expect("ball pose");
        if !hit_floor && pose.linear_velocity[1] > 0.2 {
            hit_floor = true;
        }
        if hit_floor {
            let bottom_y = pose.position[1] - 0.10;
            if bottom_y > bounce_peak_bottom_y {
                bounce_peak_bottom_y = bottom_y;
            }
        }
    }

    assert!(hit_floor, "ball must bounce upward after floor contact");
    let expected_peak = 0.36f32;
    let rel_err = (bounce_peak_bottom_y - expected_peak).abs() / expected_peak;
    assert!(
        rel_err <= 0.05,
        "bounce peak bottom_y={:.4} vs expected {:.4} (rel_err={:.3})",
        bounce_peak_bottom_y,
        expected_peak,
        rel_err
    );
}

#[test]
fn collision_ball_on_table_no_penetration_contact_event_and_layer_mask() {
    let mut table = PhysicsBodySpec::cuboid("table", 5.0, [1.0, 0.1, 1.0]);
    table.kind = PhysicsBodyKind::Fixed;
    table.position = [0.0, 1.0, 0.0]; // top surface at y = 1.10
    table.restitution = 0.0;
    table.collision_group = 0b0001;
    table.collision_mask = 0b0001;

    let mut ball = PhysicsBodySpec::sphere("ball", 0.5, 0.1);
    ball.position = [0.0, 2.0, 0.0];
    ball.restitution = 0.0;
    ball.collision_group = 0b0001;
    ball.collision_mask = 0b0001;

    // Ghost sphere on disjoint collision layer 0b0010 should fall straight past the table!
    let mut ghost = PhysicsBodySpec::sphere("ghost", 0.5, 0.1);
    ghost.position = [0.5, 2.0, 0.0];
    ghost.collision_group = 0b0010;
    ghost.collision_mask = 0b0010;

    let scene = PhysicsSceneSpec {
        fixed_dt: DT,
        bodies: vec![table, ball, ghost],
        ..Default::default()
    };
    let sim = simulate_physics_scene(&scene, 1.0, 60.0).expect("sim");
    let final_bodies = &sim.frames.last().expect("final frame").bodies;

    let ball_bottom = final_bodies["ball"].position[1] - 0.1;
    assert!(
        ball_bottom >= 1.10 - 0.001,
        "ball penetrated table top (1.10): bottom={}",
        ball_bottom
    );
    assert!(
        final_bodies["ghost"].position[1] < 0.0,
        "ghost on disjoint mask must pass through table, got y={}",
        final_bodies["ghost"].position[1]
    );

    let starts: Vec<_> = sim
        .contact_events
        .iter()
        .filter(|e| e.started && ((e.body_a == "ball" && e.body_b == "table") || (e.body_a == "table" && e.body_b == "ball")))
        .collect();
    assert_eq!(starts.len(), 1, "expected exactly 1 ball-table contact start event, got {:?}", sim.contact_events);
}

#[test]
fn resting_contact_is_stable() {
    let mut box_spec = PhysicsBodySpec::cuboid("crate", 2.0, [0.25, 0.25, 0.25]);
    box_spec.position = [0.0, 0.251, 0.0];
    box_spec.restitution = 0.0;
    box_spec.friction = 0.8;

    let scene = PhysicsSceneSpec {
        fixed_dt: DT,
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), box_spec],
        ..Default::default()
    };
    let mut world = PhysicsWorld::from_scene(&scene).expect("world");

    // Settle for 0.5s, then monitor 5.0s resting contact drift.
    for _ in 0..steps(0.5) {
        world.step(DT);
    }
    let settled = world.body_pose("crate").expect("settled pose");
    for _ in 0..steps(5.0) {
        world.step(DT);
    }
    let after = world.body_pose("crate").expect("after 5s pose");

    let dx = after.position[0] - settled.position[0];
    let dz = after.position[2] - settled.position[2];
    let horiz_drift = (dx * dx + dz * dz).sqrt();
    let speed = (after.linear_velocity[0].powi(2)
        + after.linear_velocity[1].powi(2)
        + after.linear_velocity[2].powi(2))
    .sqrt();

    assert!(horiz_drift < 0.001, "resting contact drifted {} m", horiz_drift);
    assert!(speed < 1e-3, "resting contact residual speed {} m/s", speed);
}

#[test]
fn constraints_hinge_pendulum_slider_and_distance_stay_accurate() {
    // 1) Hinge pendulum: point mass at anchor L = 1.0m offset along initial angle theta0 = 0.15 rad.
    let theta0 = 0.15f32;
    let l = 1.0f32;
    let mut pivot = PhysicsBodySpec::sphere("pivot", 1.0, 0.05);
    pivot.kind = PhysicsBodyKind::Fixed;
    pivot.position = [0.0, 3.0, 0.0];
    pivot.collision_group = 0;

    let mut bob = PhysicsBodySpec::sphere("bob", 1.0, 0.05);
    bob.position = [l * theta0.sin(), 3.0 - l * theta0.cos(), 0.0];
    bob.angular_damping = 0.0;
    bob.linear_damping = 0.0;
    bob.can_sleep = false;
    bob.collision_group = 0;

    // 2) Slider constrained within [-0.3, 0.5] along X axis.
    let mut rail = PhysicsBodySpec::sphere("rail", 1.0, 0.05);
    rail.kind = PhysicsBodyKind::Fixed;
    rail.position = [0.0, 6.0, 0.0];
    rail.collision_group = 0;

    let mut cart = PhysicsBodySpec::cuboid("cart", 1.0, [0.1, 0.1, 0.1]);
    cart.position = [0.0, 6.0, 0.0];
    cart.linear_velocity = [3.0, 0.0, 0.0];
    cart.collision_group = 0;

    // 3) Distance rope keeping max length 0.8m under gravity.
    let mut hook = PhysicsBodySpec::sphere("hook", 1.0, 0.05);
    hook.kind = PhysicsBodyKind::Fixed;
    hook.position = [4.0, 3.0, 0.0];
    hook.collision_group = 0;

    let mut weight = PhysicsBodySpec::sphere("weight", 1.0, 0.05);
    weight.position = [4.0, 2.2, 0.0];
    weight.collision_group = 0;

    let scene = PhysicsSceneSpec {
        fixed_dt: DT,
        bodies: vec![pivot, bob, rail, cart, hook, weight],
        joints: vec![
            PhysicsJointSpec {
                id: "hinge_pendulum".into(),
                body_a: "pivot".into(),
                body_b: "bob".into(),
                anchor_a: [0.0, 0.0, 0.0],
                anchor_b: [-l * theta0.sin(), l * theta0.cos(), 0.0],
                kind: PhysicsJointKind::Hinge {
                    axis: [0.0, 0.0, 1.0],
                    limits_rad: None,
                    motor_target_vel: None,
                    motor_max_force: None,
                },
                contacts_enabled: false,
            },
            PhysicsJointSpec {
                id: "prismatic_cart".into(),
                body_a: "rail".into(),
                body_b: "cart".into(),
                anchor_a: [0.0, 0.0, 0.0],
                anchor_b: [0.0, 0.0, 0.0],
                kind: PhysicsJointKind::Slider {
                    axis: [1.0, 0.0, 0.0],
                    limits_m: Some([-0.3, 0.5]),
                    motor_target_vel: None,
                    motor_max_force: None,
                },
                contacts_enabled: false,
            },
            PhysicsJointSpec {
                id: "rope_weight".into(),
                body_a: "hook".into(),
                body_b: "weight".into(),
                anchor_a: [0.0, 0.0, 0.0],
                anchor_b: [0.0, 0.0, 0.0],
                kind: PhysicsJointKind::Distance {
                    max_distance_m: 0.8,
                },
                contacts_enabled: false,
            },
        ],
        ..Default::default()
    };

    let mut world = PhysicsWorld::from_scene(&scene).expect("constraint world");
    let mut prev_x = world.body_pose("bob").unwrap().position[0];
    let mut zero_crossings_pos_to_neg = Vec::new();
    let total_steps = steps(4.5);
    for s in 1..=total_steps {
        world.step(DT);
        let t = s as f32 * DT;
        let bob_pose = world.body_pose("bob").unwrap();
        let x = bob_pose.position[0];
        if prev_x > 0.0 && x <= 0.0 {
            zero_crossings_pos_to_neg.push(t);
        }
        prev_x = x;

        let cart_x = world.body_pose("cart").unwrap().position[0];
        assert!(
            cart_x <= 0.502 && cart_x >= -0.302,
            "slider cart escaped limits [-0.3, 0.5]: x={}",
            cart_x
        );

        let wpos = world.body_pose("weight").unwrap().position;
        let dist = ((wpos[0] - 4.0).powi(2) + (wpos[1] - 3.0).powi(2) + wpos[2].powi(2)).sqrt();
        assert!(
            dist <= 0.8 + 0.002,
            "distance constraint stretched beyond tolerance: dist={}",
            dist
        );
    }

    assert!(
        zero_crossings_pos_to_neg.len() >= 2,
        "expected >=2 pendulum full cycles in 4.5s"
    );
    let measured_period = zero_crossings_pos_to_neg[1] - zero_crossings_pos_to_neg[0];
    let analytic_period = 2.0 * std::f32::consts::PI * (l / G).sqrt();
    let period_err = (measured_period - analytic_period).abs() / analytic_period;
    assert!(
        period_err <= 0.03,
        "pendulum period={:.4}s vs analytic {:.4}s (err={:.3})",
        measured_period,
        analytic_period,
        period_err
    );
}

#[test]
fn simulation_is_deterministic_and_rejects_nan() {
    let mut crate_spec = PhysicsBodySpec::cuboid("crate", 1.5, [0.2, 0.2, 0.2]);
    crate_spec.position = [0.0, 2.0, 0.0];
    let scene = PhysicsSceneSpec {
        fixed_dt: DT,
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), crate_spec],
        ..Default::default()
    };

    let a = simulate_physics_scene(&scene, 1.5, 30.0).expect("run A");
    let b = simulate_physics_scene(&scene, 1.5, 30.0).expect("run B");
    assert_eq!(
        serde_json::to_vec(&a).unwrap(),
        serde_json::to_vec(&b).unwrap(),
        "two runs with identical inputs must be byte-for-byte deterministic"
    );

    let mut bad = scene.clone();
    bad.bodies[1].mass_kg = -1.0;
    let err = validate_physics_scene(&bad).expect_err("negative mass must fail");
    assert!(err.contains("[PERIKSA]"), "err={err}");

    let mut bad_nan = scene;
    bad_nan.bodies[1].position[1] = f32::NAN;
    let err2 = validate_physics_scene(&bad_nan).expect_err("NaN must fail");
    assert!(err2.contains("[PERIKSA]"), "err2={err2}");

    assert!(RigidBody::new_sphere(0.0, 0.1).is_err());
    assert!(RigidBody::new_sphere(1.0, -0.1).is_err());
}
