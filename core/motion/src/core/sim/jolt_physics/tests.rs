//! JoltPhysics rigid-body, character-controller, and ragdoll regression tests.
use super::*;
use glam::Vec3;

#[test]
fn jolt_rigid_body_falls_under_gravity_and_rests_on_ground_plane() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("floor", Vec3::Y, 0.0));
    let ball = sys.add_body(BodyCreationSettings::dynamic_sphere(
        "ball",
        Vec3::new(0.0, 2.0, 0.0),
        0.25,
        2.0,
    ));
    let mut had_contact = false;
    for _ in 0..180 {
        let contacts = sys.update(1.0 / 60.0);
        if !contacts.is_empty() {
            had_contact = true;
        }
    }
    let pos = sys.body(ball).unwrap().position;
    assert!(
        had_contact,
        "falling ball must register contact with ground plane"
    );
    assert!(
        (pos.y - 0.25).abs() < 0.03,
        "ball must settle at radius=0.25 above y=0 plane, got y={:.4}",
        pos.y
    );
}

#[test]
fn jolt_dynamic_box_collides_and_transfers_momentum() {
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::ZERO;
    let a = sys.add_body(BodyCreationSettings::dynamic_box(
        "box_a",
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::splat(0.3),
        1.0,
    ));
    let b = sys.add_body(BodyCreationSettings::dynamic_box(
        "box_b",
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.3),
        1.0,
    ));
    sys.set_linear_velocity(a, Vec3::new(4.0, 0.0, 0.0));
    for _ in 0..40 {
        sys.update(1.0 / 60.0);
    }
    assert!(
        sys.body(b).unwrap().position.x > 0.2,
        "impacted box_b must move in +X, got {:?}",
        sys.body(b).unwrap().position
    );
}

#[test]
fn jolt_character_virtual_lands_walks_and_respects_ground_contact() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let _wall = sys.add_body(BodyCreationSettings::static_box(
        "wall",
        Vec3::new(0.0, 1.0, 2.0),
        Vec3::new(2.0, 1.0, 0.2),
    ));
    let mut ch = JoltCharacterVirtual::new("hero", Vec3::new(0.0, 1.5, 0.0), 0.55, 0.25);
    for _ in 0..120 {
        ch.update(1.0 / 60.0, Vec3::new(0.0, 0.0, 1.2), &sys);
    }
    assert_eq!(ch.ground_state, GroundState::OnGround);
    assert!(
        ch.foot_y().abs() < 0.02,
        "character foot must rest on y=0, got {}",
        ch.foot_y()
    );
    assert!(
        ch.position.z < 1.65,
        "wall at z=2.0 (thickness 0.4) must block character capsule radius=0.25, got z={:.3}",
        ch.position.z
    );
}

#[test]
fn jolt_ragdoll_falls_and_preserves_joint_attachments() {
    let mut sys = JoltPhysicsSystem::new();
    let _floor = sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let bones = vec![
        (
            "pelvis".into(),
            None,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.2, 0.0),
            12.0,
        ),
        (
            "chest".into(),
            Some("pelvis".into()),
            Vec3::new(0.0, 1.2, 0.0),
            Vec3::new(0.0, 1.55, 0.0),
            10.0,
        ),
        (
            "head".into(),
            Some("chest".into()),
            Vec3::new(0.0, 1.55, 0.0),
            Vec3::new(0.0, 1.8, 0.0),
            4.0,
        ),
    ];
    let ragdoll = JoltRagdoll::create_from_bones(&mut sys, &bones);
    for _ in 0..150 {
        sys.update(1.0 / 60.0);
    }
    let poses = ragdoll.to_pose_map(&sys);
    assert_eq!(poses.len(), 3);
    let p_pelvis = sys.body(ragdoll.bone_bodies["pelvis"]).unwrap().position;
    let p_chest = sys.body(ragdoll.bone_bodies["chest"]).unwrap().position;
    assert!(
        p_pelvis.y >= 0.0 && p_pelvis.y < 0.6,
        "pelvis fell onto floor: {p_pelvis:?}"
    );
    assert!(
        (p_chest - p_pelvis).length() < 0.45,
        "joint constraint must keep chest attached to pelvis: dist={}",
        (p_chest - p_pelvis).length()
    );
}

#[test]
fn kmot_sim9_slider_piston_motor_and_breakable() {
    // Slider: box constrained to slide along X, off-axis drift removed.
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::ZERO;
    let anchor = sys.add_body(BodyCreationSettings::static_box(
        "anchor",
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::splat(0.1),
    ));
    let slider_body = sys.add_body(BodyCreationSettings::dynamic_box(
        "slider",
        Vec3::new(0.5, 1.0, 0.0),
        Vec3::splat(0.1),
        1.0,
    ));
    sys.add_constraint(JoltConstraint::Slider {
        body_a: anchor,
        body_b: slider_body,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::ZERO,
        axis_a: Vec3::X,
        axis_b: Vec3::X,
        limit_min: 0.0,
        limit_max: 1.0,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    sys.set_linear_velocity(slider_body, Vec3::new(0.0, 0.0, 1.0));
    for _ in 0..60 {
        sys.update(1.0 / 60.0);
    }
    let pos = sys.body(slider_body).unwrap().position;
    assert!(pos.z.abs() < 0.05, "slider must kill perpendicular drift: {pos:?}");
    assert!(pos.x >= 0.5, "slider axial position retained: {pos:?}");

    // Breakable Point constraint: fast separation breaks it.
    let mut sys2 = JoltPhysicsSystem::new();
    sys2.gravity = Vec3::ZERO;
    let a = sys2.add_body(BodyCreationSettings::dynamic_sphere("a", Vec3::ZERO, 0.1, 1.0));
    let b = sys2.add_body(BodyCreationSettings::dynamic_sphere("b", Vec3::new(0.2, 0.0, 0.0), 0.1, 1.0));
    sys2.add_constraint(JoltConstraint::Point {
        body_a: a,
        body_b: b,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::ZERO,
        break_threshold: 0.5,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    sys2.set_linear_velocity(b, Vec3::new(50.0, 0.0, 0.0));
    sys2.update(1.0 / 60.0);
    assert!(!sys2.broken_constraints.is_empty(), "breakable constraint must break under impulse");
    assert!(sys2.constraints.is_empty(), "broken constraint removed");

    // Sleeping: slow body falls asleep; impulse wakes it.
    let mut sys3 = JoltPhysicsSystem::new();
    let _floor = sys3.add_body(BodyCreationSettings::static_plane("floor", Vec3::Y, 0.0));
    let ball = sys3.add_body(BodyCreationSettings::dynamic_sphere("ball", Vec3::new(0.0, 0.26, 0.0), 0.25, 1.0));
    for _ in 0..240 {
        sys3.update(1.0 / 60.0);
    }
    assert!(sys3.body(ball).unwrap().sleeping, "resting ball must sleep");
    sys3.add_impulse(ball, Vec3::new(0.0, 2.0, 0.0));
    assert!(!sys3.body(ball).unwrap().sleeping, "impulse must wake sleeping body");
}

#[test]
fn kmot_sim9_motor_and_generic6dof_drive() {
    // Motor: hinge motor spins body B about Y toward target speed.
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::ZERO;
    let a = sys.add_body(BodyCreationSettings::static_box("hub", Vec3::ZERO, Vec3::splat(0.05)));
    let b = sys.add_body(BodyCreationSettings::dynamic_box(
        "arm",
        Vec3::new(0.3, 0.0, 0.0),
        Vec3::splat(0.05),
        1.0,
    ));
    sys.add_constraint(JoltConstraint::Motor {
        body_a: a,
        body_b: b,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::ZERO,
        axis_a: Vec3::Y,
        axis_b: Vec3::Y,
        target_speed: 3.0,
        max_impulse: 0.0,
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    for _ in 0..120 {
        sys.update(1.0 / 60.0);
    }
    let w = sys.body(b).unwrap().angular_velocity.y;
    assert!(w > 1.0, "motor must spin arm toward target speed, w={w}");

    // Generic6Dof spring: body pulled back toward anchor coincidence.
    let mut sys2 = JoltPhysicsSystem::new();
    sys2.gravity = Vec3::ZERO;
    let a2 = sys2.add_body(BodyCreationSettings::static_box("anchor2", Vec3::ZERO, Vec3::splat(0.05)));
    let b2 = sys2.add_body(BodyCreationSettings::dynamic_sphere("bob", Vec3::new(1.0, 0.0, 0.0), 0.1, 1.0));
    sys2.add_constraint(JoltConstraint::Generic6DofSpring {
        body_a: a2,
        body_b: b2,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::ZERO,
        linear_stiffness: Vec3::splat(50.0),
        linear_damping: Vec3::splat(2.0),
        angular_stiffness: Vec3::splat(10.0),
        angular_damping: Vec3::splat(1.0),
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    for _ in 0..120 {
        sys2.update(1.0 / 60.0);
    }
    let d = sys2.body(b2).unwrap().position.length();
    assert!(d < 0.5, "6dof spring must pull bob toward anchor, dist={d}");

    // Connect chain creates Point constraints between consecutive bodies.
    let mut sys3 = JoltPhysicsSystem::new();
    let ids: Vec<_> = (0..3)
        .map(|i| sys3.add_body(BodyCreationSettings::dynamic_sphere(format!("c{i}"), Vec3::new(i as f32 * 0.3, 0.0, 0.0), 0.1, 1.0)))
        .collect();
    let n = sys3.connect_chain(&ids).unwrap();
    assert_eq!(n, 2);
    assert_eq!(sys3.constraints.len(), 2);
}

#[test]
fn jolt_substeps_avoid_slow_motion_clamping_and_scrub_snapshots() {
    // Low-FPS step (dt=1/12s = 0.0833s) previously clamped silently to 0.05s (slow-motion).
    let mut slow = JoltPhysicsSystem::new();
    let b_slow = slow.add_body(BodyCreationSettings::dynamic_sphere(
        "ball",
        Vec3::new(0.0, 2.0, 0.0),
        0.1,
        1.0,
    ));
    let mut fast = JoltPhysicsSystem::new();
    let b_fast = fast.add_body(BodyCreationSettings::dynamic_sphere(
        "ball",
        Vec3::new(0.0, 2.0, 0.0),
        0.1,
        1.0,
    ));

    slow.record_snapshot(0, 0.0);
    for s in 1..=3 {
        slow.update(1.0 / 12.0);
        slow.record_snapshot(s, slow.sim_time_s);
    }
    for _ in 0..15 {
        fast.update(1.0 / 60.0);
    }

    let y_slow = slow.body(b_slow).unwrap().position.y;
    let y_fast = fast.body(b_fast).unwrap().position.y;
    assert!((slow.sim_time_s - 0.25).abs() < 1e-5);
    assert!(
        (y_slow - y_fast).abs() < 0.02,
        "Substepping must integrate full 12fps dt without slow-motion clamp: y_slow={y_slow:.4} y_fast={y_fast:.4}"
    );
    // Analytic freefall at t=0.25s is ~ 2.0 - 0.5*9.81*0.0625 = 1.693m (old 0.05 clamp gave ~1.89m).
    assert!(
        y_slow < 1.75,
        "Ball must reach analytic ~1.69m, not clamped ~1.89m: y_slow={y_slow:.4}"
    );

    // Backward scrub restores exact snapshot.
    assert!(slow.restore_snapshot(0));
    assert!((slow.body(b_slow).unwrap().position.y - 2.0).abs() < 1e-5);
    assert!(slow.snapshot_at_time(0.25).is_some());
}

#[test]
fn jolt_embedded_box_depenetrates_without_upward_launch() {
    let run_case = |with_ground: bool, start_y: f32| -> (f32, f32, f32, f32, f32) {
        let mut sys = JoltPhysicsSystem::new();
        if with_ground {
            sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
        }
        let b = sys.add_body(BodyCreationSettings::dynamic_box(
            "box",
            Vec3::new(0.0, start_y, 0.0),
            Vec3::splat(0.5),
            2.0,
        ));
        let mut step1_y = start_y;
        let mut step1_vy = 0.0f32;
        let mut max_y = start_y;
        let mut max_vy = f32::NEG_INFINITY;
        for step in 1..=30 {
            sys.update(1.0 / 60.0);
            let body = sys.body(b).unwrap();
            if step == 1 {
                step1_y = body.position.y;
                step1_vy = body.linear_velocity.y;
            }
            max_y = max_y.max(body.position.y);
            max_vy = max_vy.max(body.linear_velocity.y);
        }
        let end_y = sys.body(b).unwrap().position.y;
        (step1_y, step1_vy, max_y, max_vy, end_y)
    };

    let c_noground = run_case(false, 0.0);
    let c_ontop = run_case(true, 0.5);
    let c_embedded = run_case(true, 0.0);
    println!(
        "[B1 probe] no_ground={c_noground:?} on_top={c_ontop:?} embedded={c_embedded:?}"
    );

    assert!(c_noground.4 < -1.0, "no ground must fall freely: {:?}", c_noground);
    assert!(
        (c_ontop.4 - 0.5).abs() < 0.02 && c_ontop.3 <= 0.1,
        "box at y=0.5 on ground must stay settled without bouncing: {:?}",
        c_ontop
    );
    // Embedded box (penetration 0.5m) must separate cleanly to y=0.5 without launching:
    // max upward velocity <= 0.25 m/s (< 3.2 mm ballistic hop = v^2/(2g)) and max_y <= 0.52.
    assert!(
        c_embedded.3 <= 0.25,
        "embedded box depenetration velocity too high (launched): {:?}",
        c_embedded
    );
    assert!(
        c_embedded.2 <= 0.52 && (c_embedded.4 - 0.5).abs() < 0.02,
        "embedded box jumped instead of settling at y=0.5: {:?}",
        c_embedded
    );
}

#[test]
fn rapier_convex_hull_vs_convex_hull_and_trimesh_collision() {
    let mut sys = JoltPhysicsSystem::new();
    // Static beveled wedge TriangleMesh ramp
    let floor_tris = vec![
        [Vec3::new(-3.0, 0.0, -3.0), Vec3::new(-3.0, 0.0, 3.0), Vec3::new(3.0, 0.0, 3.0)],
        [Vec3::new(-3.0, 0.0, -3.0), Vec3::new(3.0, 0.0, 3.0), Vec3::new(3.0, 0.0, -3.0)],
    ];
    let mut ramp_settings = BodyCreationSettings::static_box("floor_mesh", Vec3::ZERO, Vec3::splat(1.0));
    ramp_settings.shape = JoltShape::TriangleMesh {
        tris: floor_tris,
        aabb_min: Vec3::new(-3.0, -0.05, -3.0),
        aabb_max: Vec3::new(3.0, 0.05, 3.0),
    };
    sys.add_body(ramp_settings);

    // Chamfered frustum convex hull (flat top & bottom faces)
    let hull_pts = vec![
        Vec3::new(-0.35, -0.3, -0.35),
        Vec3::new(0.35, -0.3, -0.35),
        Vec3::new(0.35, -0.3, 0.35),
        Vec3::new(-0.35, -0.3, 0.35),
        Vec3::new(-0.25, 0.3, -0.25),
        Vec3::new(0.25, 0.3, -0.25),
        Vec3::new(0.25, 0.3, 0.25),
        Vec3::new(-0.25, 0.3, 0.25),
    ];
    let hull_shape = JoltShape::convex_hull_from_points(hull_pts, vec![[0, 1, 4], [1, 2, 5], [2, 3, 6], [3, 0, 7]]);
    let h1 = sys.add_body(BodyCreationSettings::dynamic_shape(
        "hull_bottom",
        hull_shape.clone(),
        Vec3::new(0.0, 0.4, 0.0),
        2.0,
    ));
    let h2 = sys.add_body(BodyCreationSettings::dynamic_shape(
        "hull_top",
        hull_shape,
        Vec3::new(0.0, 1.3, 0.0),
        1.5,
    ));
    for _ in 0..150 {
        sys.update(1.0 / 60.0);
    }
    let y1 = sys.body(h1).unwrap().position.y;
    let y2 = sys.body(h2).unwrap().position.y;
    assert!(y1 > 0.25 && y1 < 0.35, "lower hull must rest on TriangleMesh floor, y1={y1}");
    assert!(y2 > y1 + 0.5, "upper hull must stack on top of lower hull, y1={y1}, y2={y2}");
}

#[test]
fn rapier_cylinder_and_cone_rest_on_ground_and_collide_with_box() {
    let mut sys = JoltPhysicsSystem::new();
    sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let cyl = sys.add_body(BodyCreationSettings::dynamic_cylinder(
        "cyl",
        Vec3::new(-0.6, 1.2, 0.0),
        0.4,
        0.25,
        2.0,
    ));
    let cone = sys.add_body(BodyCreationSettings::dynamic_cone(
        "cone",
        Vec3::new(0.6, 1.2, 0.0),
        0.35,
        0.3,
        1.5,
    ));
    let striker = sys.add_body(BodyCreationSettings::dynamic_box(
        "striker",
        Vec3::new(-1.8, 0.35, 0.0),
        Vec3::splat(0.25),
        4.0,
    ));
    sys.set_linear_velocity(striker, Vec3::new(5.0, 0.0, 0.0));
    for _ in 0..90 {
        sys.update(1.0 / 60.0);
    }
    let p_cyl = sys.body(cyl).unwrap().position;
    let p_cone = sys.body(cone).unwrap().position;
    assert!(p_cyl.y > 0.05 && p_cyl.y < 1.0, "cylinder rested on floor: {p_cyl:?}");
    assert!(p_cyl.x > -0.4, "box striker must knock cylinder +X: {p_cyl:?}");
    assert!(p_cone.y > 0.05 && p_cone.y < 1.0, "cone rested on floor: {p_cone:?}");
}

#[test]
fn rapier_five_box_stack_remains_stable_for_two_seconds() {
    let mut sys = JoltPhysicsSystem::new();
    sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let mut ids = Vec::new();
    for i in 0..5 {
        let mut s = BodyCreationSettings::dynamic_box(
            format!("b{i}"),
            Vec3::new(0.0, 0.25 + (i as f32) * 0.505, 0.0),
            Vec3::splat(0.25),
            1.0,
        );
        s.friction = 0.8;
        s.restitution = 0.0;
        ids.push(sys.add_body(s));
    }
    for _ in 0..120 {
        sys.update(1.0 / 60.0);
    }
    let top_pos = sys.body(*ids.last().unwrap()).unwrap().position;
    assert!(top_pos.y > 2.15 && top_pos.y < 2.40, "5-box stack collapsed: top={top_pos:?}");
    assert!(top_pos.x.abs() < 0.08 && top_pos.z.abs() < 0.08, "5-box stack drifted laterally: {top_pos:?}");
}

#[test]
fn rapier_vhacd_decomposes_concave_l_shape_into_multiple_hulls() {
    use geometry::core::math::Vec3 as DVec3;
    use geometry::core::primitives::make_box;
    use geometry::core::PolyMesh;

    // Combine two orthogonal arms sharing a seam into one connected concave L-mesh.
    let mut arm_a = make_box(2.0, 0.5, 0.5, 1);
    arm_a.translate(DVec3::new(0.0, 0.0, 0.25));
    let mut arm_b = make_box(0.5, 2.0, 0.5, 1);
    arm_b.translate(DVec3::new(-0.75, 0.75, 0.25));
    let mut l_mesh = PolyMesh::new();
    for src in [&arm_a, &arm_b] {
        let base = l_mesh.verts.len();
        for &v in &src.verts {
            l_mesh.add_vert(v);
        }
        for f in &src.faces {
            let idxs: Vec<usize> = f.verts.iter().map(|&vi| base + vi).collect();
            l_mesh.add_face(idxs.as_slice(), f.mat_id as u32, None);
        }
    }
    let hulls = JoltShape::convex_decompose(&l_mesh, 8);
    assert!(
        hulls.len() >= 2,
        "V-HACD must decompose concave L-mesh into >=2 hulls, got {}",
        hulls.len()
    );
    assert!(hulls.iter().all(|h| matches!(h, JoltShape::ConvexHull { .. })));
}

#[test]
fn rapier_ccd_prevents_high_speed_bullet_tunneling_thin_wall() {
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::ZERO;
    sys.substeps = 1;
    // Thin wall at x = 1.0 (thickness 0.04m)
    sys.add_body(BodyCreationSettings::static_box(
        "thin_wall",
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.02, 2.0, 2.0),
    ));
    let mut bullet = BodyCreationSettings::dynamic_sphere(
        "bullet",
        Vec3::new(0.0, 0.0, 0.0),
        0.1,
        1.0,
    );
    bullet.restitution = 0.0;
    let bid = sys.add_body(bullet);
    // 180 m/s moves 3.0m per 1/60s step (15x bullet diameter per frame!).
    sys.set_linear_velocity(bid, Vec3::new(180.0, 0.0, 0.0));
    for _ in 0..5 {
        sys.update(1.0 / 60.0);
    }
    let x = sys.body(bid).unwrap().position.x;
    assert!(x < 1.05, "CCD must stop high-speed bullet before tunneling past x=1.0, got x={x}");
}
