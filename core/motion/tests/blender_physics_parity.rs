//! Behavioral Parity Suite against Blender (Bullet / Mantaflow / Cloth+Hair BVH / Ocean FFT)
//! covering all 4 production animation scenarios in `ANALISIS-LIBRARY-PHYSICS-VS-BLENDER.md` §6.4.

use glam::Vec3;
use motion::core::sim::jolt_physics::{BodyCreationSettings, JoltConstraint};
use motion::{
    eval_force_field, generate_hair_system, step_hair_system_xpbd,
    step_hair_system_xpbd_with_mesh_colliders, BrushConfig, BrushSourceKind, CanvasSlotConfig,
    DynamicPaintCanvas, EffectedPoint, FieldShape, ForceFieldKind, ForceFieldSpec,
    HairDistribution, HairEmitterSpec, HairSimParams, JoltPhysicsSystem, LiquidConfig, LiquidSim,
    MeshBvhCollider, OceanConfig, OceanSim, SoftBody, SoftBodyConfig, SpringBoneCollider,
    VolumeEmitter, VolumeGrid3D, VolumeSimConfig, WaveBrushMode, XpbdSoftBody,
    XpbdSoftBodyConfig,
};

fn build_uv_sphere_tris(center: Vec3, radius: f32) -> Vec<[[f32; 3]; 3]> {
    let mut poly = geometry::core::primitives::make_sphere(radius as f64, 12, 8, 1);
    for v in &mut poly.verts {
        v.x += center.x as f64;
        v.y += center.y as f64;
        v.z += center.z as f64;
    }
    let mut tris = Vec::new();
    for f in &poly.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let p0 = poly.verts[f.verts[0]];
        let v0 = [p0.x as f32, p0.y as f32, p0.z as f32];
        for k in 1..(f.verts.len() - 1) {
            let pa = poly.verts[f.verts[k]];
            let pb = poly.verts[f.verts[k + 1]];
            tris.push([
                v0,
                [pa.x as f32, pa.y as f32, pa.z as f32],
                [pb.x as f32, pb.y as f32, pb.z as f32],
            ]);
        }
    }
    tris
}

#[test]
fn parity_1_rigid_body_freefall_stack_and_ccd_matches_bullet_physics() {
    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::new(0.0, -9.81, 0.0);

    // 1) Analytical freefall check at t = 0.5s: y(t) = y0 - 0.5 * g * t^2.
    let y0 = 10.0f32;
    let mut ball_cfg =
        BodyCreationSettings::dynamic_sphere("ball", Vec3::new(0.0, y0, 0.0), 0.25, 1.0);
    ball_cfg.linear_damping = 0.0;
    let ball = sys.add_body(ball_cfg);
    for _ in 0..30 {
        sys.update(1.0 / 60.0);
    }
    let y_actual = sys.body(ball).unwrap().position.y;
    let y_expected = y0 - 0.5 * 9.81 * 0.5 * 0.5;
    assert!(
        (y_actual - y_expected).abs() < 0.06,
        "freefall y(0.5s) mismatch vs analytical Blender/Bullet curve: actual={y_actual}, expected={y_expected}"
    );

    // 2) Ground + 5-box stack remains stable over 1.5s; CCD bullet does not tunnel thin wall.
    let mut stack_sys = JoltPhysicsSystem::new();
    stack_sys.add_body(BodyCreationSettings::static_plane("ground", Vec3::Y, 0.0));
    let mut boxes = Vec::new();
    for i in 0..5 {
        let mut s = BodyCreationSettings::dynamic_box(
            format!("box_{i}"),
            Vec3::new(0.0, 0.4 + (i as f32) * 0.805, 0.0),
            Vec3::splat(0.4),
            1.0,
        );
        s.friction = 0.8;
        s.restitution = 0.0;
        boxes.push(stack_sys.add_body(s));
    }
    for _ in 0..90 {
        stack_sys.update(1.0 / 60.0);
    }
    let top_y = stack_sys.body(*boxes.last().unwrap()).unwrap().position.y;
    assert!(
        top_y > 3.2 && top_y < 3.8,
        "5-box stack must remain upright near 3.6m: top_y={top_y}"
    );

    // Isolated thin static wall at x = 2.0, z = 5.0; projectile fired at 120 m/s with CCD enabled.
    stack_sys.add_body(BodyCreationSettings::static_box(
        "thin_wall",
        Vec3::new(2.0, 2.0, 5.0),
        Vec3::new(0.03, 2.0, 2.0),
    ));
    let bullet_cfg =
        BodyCreationSettings::dynamic_sphere("bullet", Vec3::new(0.0, 2.0, 5.0), 0.08, 0.5);
    let bullet = stack_sys.add_body(bullet_cfg);
    stack_sys.set_linear_velocity(bullet, Vec3::new(120.0, 0.0, 0.0));

    let anchor_a = stack_sys.add_body(BodyCreationSettings::static_box(
        "hinge_anchor",
        Vec3::new(-5.0, 3.0, 0.0),
        Vec3::splat(0.1),
    ));
    let swing_b = stack_sys.add_body(BodyCreationSettings::dynamic_box(
        "hinge_arm",
        Vec3::new(-4.0, 3.0, 0.0),
        Vec3::splat(0.2),
        1.0,
    ));
    stack_sys.add_constraint(JoltConstraint::Point {
        body_a: anchor_a,
        body_b: swing_b,
        anchor_a: Vec3::new(0.5, 0.0, 0.0),
        anchor_b: Vec3::new(-0.5, 0.0, 0.0),
        break_threshold: 0.0,
        disable_linked_collisions: false,
        override_iterations: 0,
    });
    for _ in 0..8 {
        stack_sys.update(1.0 / 60.0);
    }
    let bx = stack_sys.body(bullet).unwrap().position.x;
    assert!(
        bx < 2.05,
        "CCD projectile must bounce/stop at thin wall x=2.0 instead of tunneling: x={bx}"
    );
}

#[test]
fn parity_2_dam_break_liquid_collapses_spreads_and_meshes_manifold() {
    let mut sim = LiquidSim::new(LiquidConfig {
        dims: [14, 14, 10],
        bounds_min: [0.0, 0.0, 0.0],
        bounds_max: [1.4, 1.4, 1.0],
        gravity: [0.0, -9.81, 0.0],
        mesh_upres: 2,
        ..Default::default()
    });
    sim.add_block(
        Vec3::new(0.15, 0.15, 0.25),
        Vec3::new(0.45, 1.05, 0.75),
        0.06,
        Vec3::ZERO,
    );
    let initial_com_y =
        sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / sim.particles.len() as f32;
    let initial_max_x = sim
        .particles
        .iter()
        .map(|p| p.pos.x)
        .fold(0.0f32, f32::max);

    for _ in 0..36 {
        sim.step(1.0 / 60.0);
    }
    let after_com_y =
        sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / sim.particles.len() as f32;
    let after_max_x = sim
        .particles
        .iter()
        .map(|p| p.pos.x)
        .fold(0.0f32, f32::max);

    assert!(
        after_com_y < initial_com_y - 0.20,
        "dam-break column COM must fall under gravity: {initial_com_y} -> {after_com_y}"
    );
    assert!(
        after_max_x > initial_max_x + 0.55,
        "dam-break water front must surge along +X toward far wall (Blender ~1.33m): {initial_max_x} -> {after_max_x}"
    );
    assert!(sim.particles.iter().all(|p| p.pos.is_finite() && p.vel.is_finite()));

    let mesh = sim.surface_mesh();
    assert!(!mesh.faces.is_empty(), "Marching Cubes must mesh collapsed dam-break surface");
    assert!(mesh.verts.iter().all(|v| v.is_finite()));
    let mesh_max_x = mesh.verts.iter().map(|v| v.x as f32).fold(0.0f32, f32::max);
    assert!(
        mesh_max_x > 0.95,
        "dam-break fluid mesh front must reflect +X surge: mesh_max_x={mesh_max_x}"
    );
}

#[test]
fn parity_3_cloth_and_hair_bvh_over_moving_sphere_mesh_zero_penetration() {
    // Cloth grid above a moving sphere mesh.
    let n = 9usize;
    let mut sheet = geometry::core::PolyMesh::new();
    for iz in 0..n {
        for ix in 0..n {
            let x = -0.6 + 1.2 * (ix as f64) / ((n - 1) as f64);
            let z = -0.6 + 1.2 * (iz as f64) / ((n - 1) as f64);
            sheet.add_vert(geometry::core::math::Vec3::new(x, 0.65, z));
        }
    }
    for iz in 0..(n - 1) {
        for ix in 0..(n - 1) {
            let a = iz * n + ix;
            let b = a + 1;
            let c = a + n + 1;
            let d = a + n;
            sheet.add_face([a, b, c, d].as_slice(), 0, None);
        }
    }
    let pins: Vec<usize> = (0..n).map(|ix| ix * n).collect();
    let mut cloth = XpbdSoftBody::from_forma_mesh(&sheet, &pins, XpbdSoftBodyConfig::default());

    let sphere_r = 0.35f32;
    for step_i in 0..45 {
        let sx = -0.15 + 0.3 * (step_i as f32 / 44.0);
        let center = Vec3::new(sx, 0.25, 0.0);
        let tris = build_uv_sphere_tris(center, sphere_r);
        let bvh = MeshBvhCollider::from_triangles(&tris).expect("sphere BVH");
        cloth.step(1.0 / 60.0, &[]);
        cloth.collide_mesh_bvh(&bvh, 0.02, 0.2);
    }
    let final_center = Vec3::new(0.15, 0.25, 0.0);
    for (vi, p) in cloth.positions.iter().enumerate() {
        if !pins.contains(&vi) {
            let dist = (Vec3::from_array(*p) - final_center).length();
            assert!(
                dist >= sphere_r - 0.04,
                "cloth vertex {vi} must stay outside moving sphere mesh (dist={dist}, r={sphere_r})"
            );
        }
    }

    // Hair strands draped over static sphere mesh.
    let head_center = Vec3::new(0.0, 1.0, 0.0);
    let head_r = 0.28f32;
    let head_tris_arr = build_uv_sphere_tris(head_center, head_r);
    let head_bvh = MeshBvhCollider::from_triangles(&head_tris_arr).expect("head BVH");
    let root_patch = [(
        Vec3::new(-0.08, 1.32, -0.05),
        Vec3::new(0.08, 1.32, -0.05),
        Vec3::new(0.0, 1.32, 0.08),
    )];
    let mut hair = generate_hair_system(
        &root_patch,
        &HairEmitterSpec {
            root_count: 6,
            children_per_root: 0,
            segments: 8,
            length_min: 0.45,
            length_max: 0.45,
            distribution: HairDistribution::Random,
            ..Default::default()
        },
    )
    .expect("hair builds");
    for s in 0..30 {
        step_hair_system_xpbd_with_mesh_colliders(
            &mut hair,
            &HairSimParams::default(),
            &[],
            &[],
            &[&head_bvh],
            1.0 / 60.0,
            (s as f32) / 60.0,
            4,
        );
    }
    for (si, st) in hair.strands.iter().enumerate() {
        for p in st.points.iter().skip(1) {
            let d = (*p - head_center).length();
            assert!(
                d >= head_r - 0.04,
                "hair strand {si} point penetrated head BVH mesh: d={d}, r={head_r}"
            );
        }
    }
}

#[test]
fn parity_4_ocean_fft_supports_non_pot_and_produces_directional_chop() {
    for res in [24u32, 32u32] {
        let ocean = OceanSim::new(OceanConfig {
            resolution: res,
            size: 20.0,
            wind: [14.0, 0.0],
            wind_alignment: 0.85,
            shortest_wave: 2.0,
            amplitude: 1.5,
            chop_amount: 1.0,
            spectrum: motion::OceanSpectrumKind::Jonswap,
            ..Default::default()
        })
        .expect("ocean builds");
        let f0 = ocean.simulate(0.0);
        let f1 = ocean.simulate(0.8);
        assert_eq!(f0.height.len(), (res * res) as usize);
        assert!(f0.height.iter().all(|v| v.is_finite()));
        assert!(f1.disp_x.iter().all(|v| v.is_finite()));
        let rms_h = (f0.height.iter().map(|v| v * v).sum::<f32>() / f0.height.len() as f32).sqrt();
        let rms_dx = (f0.disp_x.iter().map(|v| v * v).sum::<f32>() / f0.disp_x.len() as f32).sqrt();
        let rms_dz = (f0.disp_z.iter().map(|v| v * v).sum::<f32>() / f0.disp_z.len() as f32).sqrt();
        assert!(
            rms_h > 0.65 && rms_h < 1.15,
            "ocean RMS wave height out of physical Blender wave_scale=1.5 band (~0.88m) for res={res}: {rms_h}"
        );
        assert!(
            rms_dx > 0.50 && rms_dx > rms_dz * 3.0,
            "ocean horizontal chop must match directional Blender wind_alignment=0.85 for res={res}: rms_dx={rms_dx}, rms_dz={rms_dz}"
        );
        assert_ne!(f0.height, f1.height, "ocean waves must advance in time");

        let ocean_unit = OceanSim::new(OceanConfig {
            resolution: res,
            size: 20.0,
            wind: [14.0, 0.0],
            wind_alignment: 0.85,
            shortest_wave: 2.0,
            amplitude: 1.0,
            chop_amount: 1.0,
            spectrum: motion::OceanSpectrumKind::Jonswap,
            ..Default::default()
        })
        .expect("unit ocean builds");
        let u0 = ocean_unit.simulate(0.0);
        let rms_unit = (u0.height.iter().map(|v| v * v).sum::<f32>() / u0.height.len() as f32).sqrt();
        let ratio = rms_h / rms_unit.max(1e-6);
        assert!(
            (ratio - 1.5).abs() < 1e-3,
            "ocean wave height must scale linearly with wave_scale (amplitude): ratio={ratio}"
        );
    }
}

#[test]
fn parity_5_smoke_buoyant_plume_rises_toward_blender_rate() {
    let mut smoke = VolumeGrid3D::new(VolumeSimConfig {
        dims: [16, 16, 16],
        bounds_min: [-0.6, 0.0, -0.6],
        bounds_max: [0.6, 1.2, 0.6],
        ..Default::default()
    });
    let em = VolumeEmitter {
        center: [0.0, 0.25, 0.0],
        radius: 0.25,
        density_rate: 4.0,
        temperature_target: 1.5,
        fuel_rate: 0.0,
        velocity: [0.0; 3],
        color: [0.0; 3],
    };
    for _ in 0..20 {
        smoke.step(1.0 / 60.0, &[em.clone()]);
    }
    let total_dens: f32 = smoke.density.iter().sum();
    let mut y_sum = 0.0f32;
    for z in 0..smoke.nz {
        for y in 0..smoke.ny {
            for x in 0..smoke.nx {
                let d = smoke.density[(z * smoke.ny + y) * smoke.nx + x];
                y_sum += d * (y as f32 + 0.5) / smoke.ny as f32;
            }
        }
    }
    let com_rel_h = y_sum / total_dens.max(1e-6);
    assert!(total_dens > 20.0, "smoke inflow must emit mass: total_dens={total_dens}");
    assert!(
        com_rel_h > 0.38,
        "buoyant smoke COM must rise closely with Blender rate (Blender ~0.4345): com_rel_h={com_rel_h}"
    );
}

#[test]
fn parity_6_softbody_hair_dynamic_paint_and_vortex_calibration() {
    // 1) SoftBody goal=0.5 at y=2.0 over 30f @ 60fps: Blender avg_y ~ 1.8659 m.
    let mut cube = geometry::core::primitives::make_box(0.5, 0.5, 0.5, 1);
    for v in &mut cube.verts {
        v.y += 2.0;
    }
    let nv = cube.verts.len();
    let mut sb = SoftBody::from_mesh(
        &cube,
        SoftBodyConfig {
            goal_spring: 0.5,
            mass: 1.0,
            ..Default::default()
        },
        vec![0.5; nv],
        vec![],
        vec![],
    );
    for _ in 0..30 {
        sb.step(1.0 / 60.0, None, &[], &[], Some(0.0));
    }
    let avg_y = sb.positions.iter().map(|p| p.y).sum::<f32>() / nv as f32;
    assert!(
        avg_y > 1.65 && avg_y < 1.98,
        "SoftBody goal=0.5 must resist gravity like Blender (~1.8659 m): avg_y={avg_y}"
    );

    // Goal friction must damp relative velocity toward a moving goal (not oppose it).
    let mut sb_fric = SoftBody::from_mesh(
        &cube,
        SoftBodyConfig {
            gravity: [0.0, 0.0, 0.0],
            goal_spring: 0.5,
            goal_friction: 5.0,
            ..Default::default()
        },
        vec![0.5; nv],
        vec![],
        vec![],
    );
    let moved_goal: Vec<Vec3> = sb_fric.orig.iter().map(|p| *p + Vec3::new(0.1, 0.0, 0.0)).collect();
    // Place positions at moved_goal so spring force is zero and only goal_friction acts.
    sb_fric.positions = moved_goal.clone();
    sb_fric.step(1.0 / 60.0, Some(&moved_goal), &[], &[], None);
    assert!(
        sb_fric.velocities[0].x > 0.0,
        "goal_friction must pull vertex in direction of moving goal: vel_x={}",
        sb_fric.velocities[0].x
    );

    // 2) Hair dynamics over sphere collider (0,1.0,0) r=0.28: strands drape & preserve length.
    let tris = vec![
        (Vec3::new(-0.08, 1.32, -0.08), Vec3::new(0.08, 1.32, -0.08), Vec3::new(0.08, 1.32, 0.08)),
        (Vec3::new(-0.08, 1.32, -0.08), Vec3::new(0.08, 1.32, 0.08), Vec3::new(-0.08, 1.32, 0.08)),
    ];
    let spec = HairEmitterSpec {
        root_count: 8,
        distribution: HairDistribution::Random,
        segments: 9,
        length_min: 0.45,
        length_max: 0.45,
        ..Default::default()
    };
    let mut hair = generate_hair_system(&tris, &spec).unwrap();
    let params = HairSimParams::default();
    let col = [SpringBoneCollider { head: Vec3::new(0.0, 1.0, 0.0), tail: None, radius: 0.28 }];
    for step in 0..45 {
        step_hair_system_xpbd(&mut hair, &params, &[], &col, 1.0 / 60.0, step as f32 / 60.0, 4);
    }
    let avg_tip_y: f32 = hair.strands.iter().map(|s| s.points.last().unwrap().y).sum::<f32>()
        / hair.strands.len() as f32;
    let avg_len_ratio: f32 = hair
        .strands
        .iter()
        .map(|s| s.points.windows(2).map(|w| (w[1] - w[0]).length()).sum::<f32>() / 0.45)
        .sum::<f32>()
        / hair.strands.len() as f32;
    assert!(
        (avg_len_ratio - 1.0).abs() < 0.02,
        "hair strand length must be preserved (~1.0): avg_len_ratio={avg_len_ratio}"
    );
    assert!(
        avg_tip_y < 1.35,
        "hair strands must drape under gravity rather than staying rigid upward: avg_tip_y={avg_tip_y}"
    );

    // 3) Dynamic Paint Wave calibrated amplitude vs Blender (~[-0.119, +0.031]).
    let mut rows = Vec::new();
    for r in 0..=16 {
        let mut row = Vec::new();
        for c in 0..=16 {
            row.push(geometry::core::math::Vec3::new(
                -1.0 + 2.0 * (c as f64) / 16.0,
                0.0,
                -1.0 + 2.0 * (r as f64) / 16.0,
            ));
        }
        rows.push(row);
    }
    let grid = geometry::core::primitives::make_sheet(&rows, 0.01, false, 1).unwrap();
    let mut canvas = DynamicPaintCanvas::new("c", grid).unwrap();
    canvas.add_slot(CanvasSlotConfig::waves("waves")).unwrap();
    let brush = BrushConfig {
        source: BrushSourceKind::MeshVolume,
        radius: 0.25,
        wave_mode: WaveBrushMode::Depth,
        wave_factor: 1.0,
        ..Default::default()
    };
    for f in 0..20 {
        let x = -0.5 + (f as f32) / 19.0;
        canvas.apply_brush("waves", &[Vec3::new(x, 0.0, 0.0)], &brush).unwrap();
        canvas.step_slot("waves", 1.0, None).unwrap();
    }
    let hs = canvas.wave_heights("waves").unwrap();
    let min_h = hs.iter().copied().fold(f32::INFINITY, f32::min);
    let max_h = hs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        min_h < -0.02 && min_h > -0.25 && max_h > 0.005 && max_h < 0.12,
        "Dynamic Paint wave amplitude must match Blender scale (~[-0.12, +0.03]): min={min_h}, max={max_h}"
    );

    // 4) Non-Point Vortex must scale linearly with strength (preserve sign, not squared).
    let vort_pos = ForceFieldSpec {
        kind: ForceFieldKind::Vortex,
        shape: FieldShape::Plane,
        strength: 5.0,
        ..Default::default()
    };
    let vort_neg = ForceFieldSpec { strength: -5.0, ..vort_pos.clone() };
    let pt = EffectedPoint {
        position: Vec3::new(1.0, 0.0, 0.0),
        velocity: Vec3::ZERO,
        size: 0.0,
        charge: 1.0,
    };
    let fp = eval_force_field(&vort_pos, &pt, 1.0 / 60.0, 0.0);
    let fn_ = eval_force_field(&vort_neg, &pt, 1.0 / 60.0, 0.0);
    assert!(
        (fp + fn_).length() < 1e-5 && fp.length() > 0.1,
        "non-Point Vortex must scale linearly and reverse with negative strength: fp={fp}, fn={fn_}"
    );

    // 5) Force Fields must be framerate-independent (no 1/dt explosion at 60fps vs 30fps).
    let wind_field = ForceFieldSpec {
        kind: ForceFieldKind::Wind,
        shape: FieldShape::Plane,
        strength: 5.0,
        direction: Vec3::X,
        power: 0.0,
        ..Default::default()
    };
    let a_60 = eval_force_field(&wind_field, &pt, 1.0 / 60.0, 0.0);
    let a_30 = eval_force_field(&wind_field, &pt, 1.0 / 30.0, 0.0);
    assert!(
        (a_60 - a_30).length() < 1e-5 && (a_60.x - 12.0).abs() < 1e-5,
        "Wind acceleration must be framerate-independent and Blender-scaled (2.4x): a_60={a_60}, a_30={a_30}"
    );
    // Point Vortex (strength=5, power=0) spirals inward rather than flying off to infinity.
    let vort_pt = ForceFieldSpec {
        kind: ForceFieldKind::Vortex,
        strength: 5.0,
        direction: Vec3::Z,
        power: 0.0,
        ..Default::default()
    };
    let mut vpos = Vec3::new(1.0, 0.0, 0.0);
    let mut vvel = Vec3::ZERO;
    for f in 0..30 {
        let a = eval_force_field(
            &vort_pt,
            &EffectedPoint { position: vpos, velocity: vvel, size: 0.0, charge: 1.0 },
            1.0 / 60.0,
            f as f32 / 60.0,
        );
        vvel += a * (1.0 / 60.0);
        vpos += vvel * (1.0 / 60.0);
    }
    assert!(
        vpos.length() < 1.15 && vpos.is_finite(),
        "Point Vortex must spiral inward like Blender (~0.63 m): vpos={vpos}"
    );
}
