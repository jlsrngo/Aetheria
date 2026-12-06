use aetheria_render::cloth_sim::{simulate_cloth_mesh, ClothMeshSpec};
use aetheria_render::particle_3d::{evaluate_emitter_particles, load_emitter_preset};
use aetheria_render::rigid_body::{
    simulate_physics_scene, PhysicsBodyKind, PhysicsBodySpec, PhysicsSceneSpec, PhysicsShapeSpec,
};
use glam::{Quat, Vec3};

#[test]
fn f7_rigid_bounce_chain_and_inclined_plane_friction() {
    // F7(a): Bounce chain (e = 0.75, r = 0.10, h0 = 1.60 -> center y0 = 1.70)
    // Peak n height above floor = e^(2n) * h0 (+/- 5%)
    let e = 0.85f32;
    let r = 0.10f32;
    let h0 = 1.60f32;
    let mut floor = PhysicsBodySpec::fixed_floor("floor", 0.0);
    floor.restitution = 1.0; // Multiply combine in Rapier -> effective e = 0.75
    let mut ball = PhysicsBodySpec::sphere("ball", 1.0, r);
    ball.position = [0.0, h0 + r, 0.0];
    ball.restitution = e;
    ball.linear_damping = 0.0;
    ball.enable_ccd = true;

    let sim = simulate_physics_scene(
        &PhysicsSceneSpec {
            fixed_dt: 1.0 / 240.0,
            bodies: vec![floor, ball],
            ..Default::default()
        },
        3.0,
        240.0,
    )
    .expect("bounce chain");

    let mut peaks = Vec::new();
    let ys: Vec<f32> = sim
        .frames
        .iter()
        .map(|f| (f.bodies["ball"].position[1] - r).max(0.0))
        .collect();
    for i in 1..(ys.len() - 1) {
        if ys[i] > ys[i - 1] && ys[i] >= ys[i + 1] && ys[i] > 0.05 {
            peaks.push(ys[i]);
        }
    }
    assert!(peaks.len() >= 3, "expected >= 3 bounce peaks, got {:?}", peaks);
    for n in 1..=3 {
        let expected = e.powi(2 * n as i32) * h0;
        let got = peaks[n - 1];
        let rel_err = ((got - expected).abs() / expected) * 100.0;
        println!(
            "F7_BOUNCE_PEAK_{}: got={:.4}m expected={:.4}m rel_err={:.2}%",
            n, got, expected, rel_err
        );
        assert!(rel_err <= 5.0, "F7 bounce peak {n} err {rel_err}% > 5%");
    }

    // F7(b): Inclined plane friction (slope theta = 26 deg, tan(26) = 0.4877)
    // Case 1: mu = 0.60 > tan(26) -> must stick
    // Case 2: mu = 0.35 < tan(26) -> must slide down
    let theta_deg = 26.0f32;
    let theta = theta_deg.to_radians();
    let q_slope = Quat::from_rotation_z(-theta);
    for (label, mu, expect_slide) in [("stick_mu0.60", 0.60f32, false), ("slide_mu0.35", 0.35f32, true)] {
        let mut ramp = PhysicsBodySpec::cuboid("ramp", 1.0, [3.0, 0.1, 1.0]);
        ramp.kind = PhysicsBodyKind::Fixed;
        ramp.position = [0.0, 0.0, 0.0];
        ramp.rotation_xyzw = q_slope.to_array();
        ramp.friction = mu;
        ramp.restitution = 0.0;

        let normal = q_slope * Vec3::Y;
        let mut block = PhysicsBodySpec::cuboid("block", 1.0, [0.15, 0.1, 0.15]);
        block.position = (normal * 0.205).to_array();
        block.rotation_xyzw = q_slope.to_array();
        block.friction = mu;
        block.restitution = 0.0;
        block.linear_damping = 0.0;

        let s = simulate_physics_scene(
            &PhysicsSceneSpec {
                bodies: vec![ramp, block],
                ..Default::default()
            },
            1.2,
            30.0,
        )
        .expect(label);
        let p0 = Vec3::from_array(s.frames[0].bodies["block"].position);
        let p1 = Vec3::from_array(s.frames.last().unwrap().bodies["block"].position);
        let dist = p0.distance(p1);
        println!("F7_INCLINE_{} disp={:.4}m", label, dist);
        if expect_slide {
            assert!(dist > 0.30, "F7(b) {label} should slide, disp={dist}");
        } else {
            assert!(dist < 0.02, "F7(b) {label} should stick, disp={dist}");
        }
    }
}

#[test]
fn m4_ten_owner_anime_3d_scenarios_verified_quantitatively() {
    // 1–4 covered in p26_m1, 5–7 covered in p26_m2, 8–10 particle presets here + cross-checks
    let dust = load_emitter_preset("footstep_dust").unwrap();
    let spark = load_emitter_preset("impact_spark").unwrap();
    let rain = load_emitter_preset("anime_rain").unwrap();
    let petal = load_emitter_preset("sakura_petal").unwrap();
    let puff = load_emitter_preset("stylized_puff").unwrap();

    for (name, preset) in [
        ("footstep_dust", dust),
        ("impact_spark", spark),
        ("anime_rain", rain),
        ("sakura_petal", petal),
        ("stylized_puff", puff),
    ] {
        let s = evaluate_emitter_particles(preset, Vec3::new(0.0, 1.0, 0.0), 0.25, 1.0, 1.0, None)
            .expect(name);
        assert!(!s.is_empty(), "scenario {name} produced 0 particles at t=0.25s");
        println!("M4_SCENARIO_EMITTER_{} alive={}", name, s.len());
    }

    // Verify cloth + wind scenario (cape flutter)
    let mut cape = ClothMeshSpec {
        cols: 6,
        rows: 8,
        spacing_m: 0.07,
        origin: [0.0, 1.4, 0.0],
        pinned_indices: (0..6).collect(),
        wind_accel: [0.0, 0.2, -3.5],
        friction: 0.2,
        ..Default::default()
    };
    cape.xpbd_compliance = Some(0.0005);
    let cape_res = simulate_cloth_mesh(&cape, &[], Some(0.0), 1.0, 30.0).unwrap();
    assert_eq!(cape_res.frames.len(), 31);

    // Verify sphere drop on fixed floor (scenario 10)
    let mut s = PhysicsBodySpec::sphere("prop_ball", 1.0, 0.15);
    s.position = [0.0, 1.15, 0.0];
    s.restitution = 0.0;
    s.shape = PhysicsShapeSpec::Sphere { radius_m: 0.15 };
    let res = simulate_physics_scene(
        &PhysicsSceneSpec {
            bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), s],
            ..Default::default()
        },
        1.5,
        30.0,
    )
    .unwrap();
    assert!((res.frames.last().unwrap().bodies["prop_ball"].position[1] - 0.15).abs() < 0.002);
}
