
use glam::Vec3;
use motion::core::sim::jolt_physics::BodyCreationSettings;
use motion::{
    eval_force_field, generate_hair_system, step_hair_system_xpbd,
    step_hair_system_xpbd_with_mesh_colliders, BrushConfig, BrushSourceKind, CanvasSlotConfig,
    DynamicPaintCanvas, EffectedPoint, FieldShape, ForceFieldKind, ForceFieldSpec,
    HairDistribution, HairEmitterSpec, HairSimParams, JoltPhysicsSystem, LiquidConfig, LiquidSim,
    MeshBvhCollider, OceanConfig, OceanSim, SoftBody, SoftBodyConfig, SpringBoneCollider,
    VolumeEmitter, VolumeGrid3D, VolumeSimConfig, WaveBrushMode, XpbdSoftBody,
    XpbdSoftBodyConfig,
};
use std::sync::atomic::{AtomicUsize, Ordering};

static GOLDEN_COMPARISONS: AtomicUsize = AtomicUsize::new(0);

fn record_golden_comparison() {
    GOLDEN_COMPARISONS.fetch_add(1, Ordering::Relaxed);
}

fn physics_golden() -> serde_json::Value {
    let default_path = std::env::temp_dir()
        .join("aetheria")
        .join("blender_physics_golden.json");
    let path = std::env::var("AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON")
        .map(std::path::PathBuf::from)
        .unwrap_or(default_path);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "Blender 5.3.1 physics golden JSON unreadable at {} (run scripts/generate-blender-physics-golden.py): {e}",
            path.display()
        )
    });
    let v: serde_json::Value =
        serde_json::from_str(&text).expect("Blender physics golden JSON must parse");
    let keys = v.as_object().map(|m| m.len()).unwrap_or(0);
    assert!(
        keys >= 10,
        "Blender physics golden JSON incomplete (found {keys} keys)"
    );
    v
}

fn build_uv_sphere_tris(center: Vec3, radius: f32) -> Vec<[[f32; 3]; 3]> {
    build_uv_sphere_tris_res(center, radius, 12, 8)
}

fn build_uv_sphere_tris_res(
    center: Vec3,
    radius: f32,
    segments: usize,
    rings: usize,
) -> Vec<[[f32; 3]; 3]> {
    let mut poly = geometry::core::primitives::make_sphere(radius as f64, segments, rings, 1);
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
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_1_rigid_body_freefall_stack_and_ccd_matches_bullet_physics() {
    let g = physics_golden();

    let mut sys = JoltPhysicsSystem::new();
    sys.gravity = Vec3::new(0.0, -9.81, 0.0);
    let y0 = 10.0f32;
    let mut ball_cfg =
        BodyCreationSettings::dynamic_sphere("ball", Vec3::new(0.0, y0, 0.0), 0.25, 1.0);
    ball_cfg.linear_damping = 0.0;
    let ball = sys.add_body(ball_cfg);

    let bf_frames = g["rb_freefall"]["frames"].as_array().expect("rb_freefall frames");
    let mut max_dy = 0.0f32;
    for (step, bf) in bf_frames.iter().enumerate() {
        let ours_y = sys.body(ball).unwrap().position.y;
        let blender_y = bf["y"].as_f64().unwrap() as f32;
        max_dy = max_dy.max((ours_y - blender_y).abs());
        record_golden_comparison();
        if step + 1 < bf_frames.len() {
            sys.update(1.0 / 60.0);
        }
    }
    let ours_f30 = sys.body(ball).unwrap().position.y;
    let blender_f30 = bf_frames.last().unwrap()["y"].as_f64().unwrap() as f32;
    println!(
        "[RB freefall f30] ours={ours_f30:.5} blender={blender_f30:.5} max_per_frame_delta={max_dy:.5}"
    );
    assert!(
        max_dy < 0.008,
        "freefall per-frame delta exceeded vs Blender Bullet: max_dy={max_dy}"
    );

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
    let st_frames = g["rb_stack_5box"]["frames"].as_array().expect("rb_stack_5box frames");
    let mut max_stack_dy = 0.0f32;
    for (step, bf) in st_frames.iter().enumerate() {
        let b_ys = bf["boxes_y"].as_array().unwrap();
        for (bi, &bid) in boxes.iter().enumerate() {
            let oy = stack_sys.body(bid).unwrap().position.y;
            let by = b_ys[bi].as_f64().unwrap() as f32;
            max_stack_dy = max_stack_dy.max((oy - by).abs());
            record_golden_comparison();
        }
        if step + 1 < st_frames.len() {
            stack_sys.update(1.0 / 60.0);
        }
    }
    let ours_top_y = stack_sys.body(*boxes.last().unwrap()).unwrap().position.y;
    let blender_top_y = g["rb_stack_5box"]["final_top_y"].as_f64().unwrap() as f32;
    println!(
        "[RB 5-box stack f90] top_y ours={ours_top_y:.5} blender={blender_top_y:.5} max_delta={max_stack_dy:.5}"
    );
    assert!(
        max_stack_dy < 0.010,
        "5-box stack height deviated from Blender Bullet: max_stack_dy={max_stack_dy}"
    );

    let b_ccd_frames = g["rb_ccd_projectile"]["bullet_substeps_10_frames"]
        .as_array()
        .unwrap();
    let mut ff_sys = JoltPhysicsSystem::new();
    ff_sys.gravity = Vec3::ZERO;
    ff_sys.substeps = 1;
    let mut ff_cfg =
        BodyCreationSettings::dynamic_sphere("bullet_ff", Vec3::new(0.0, 2.0, 5.0), 0.08, 0.5);
    ff_cfg.linear_damping = 0.0;
    let ff_ball = ff_sys.add_body(ff_cfg);
    ff_sys.set_linear_velocity(ff_ball, Vec3::new(27.6, 0.0, 0.0));
    let mut max_ff_dx = 0.0f32;
    for (step, bf) in b_ccd_frames.iter().enumerate() {
        let ox = ff_sys.body(ff_ball).unwrap().position.x;
        let bx_ref = bf["x"].as_f64().unwrap() as f32;
        max_ff_dx = max_ff_dx.max((ox - bx_ref).abs());
        record_golden_comparison();
        if step + 1 < b_ccd_frames.len() {
            ff_sys.update(1.0 / 60.0);
        }
    }
    println!("[RB free-flight 27.6 m/s] max_per_frame_delta={max_ff_dx:.6e}");
    assert!(
        max_ff_dx < 1e-4,
        "free-flight kinematic parity deviated from Blender: max_ff_dx={max_ff_dx}"
    );

    let mut ccd_sys = JoltPhysicsSystem::new();
    ccd_sys.gravity = Vec3::ZERO;
    ccd_sys.add_body(BodyCreationSettings::static_box(
        "thin_wall",
        Vec3::new(2.0, 2.0, 5.0),
        Vec3::new(0.03, 2.0, 2.0),
    ));
    let mut bullet_cfg =
        BodyCreationSettings::dynamic_sphere("bullet", Vec3::new(0.0, 2.0, 5.0), 0.08, 0.5);
    bullet_cfg.linear_damping = 0.0;
    bullet_cfg.ccd_enabled = true;
    let bullet = ccd_sys.add_body(bullet_cfg);
    ccd_sys.set_linear_velocity(bullet, Vec3::new(120.0, 0.0, 0.0));
    for _ in 0..8 {
        ccd_sys.update(1.0 / 60.0);
    }
    let bx = ccd_sys.body(bullet).unwrap().position.x;
    let b_ccd_last_x = b_ccd_frames.last().unwrap()["x"].as_f64().unwrap() as f32;
    println!(
        "[RB CCD thin wall] Aetheria_ccd_x={bx:.4} (stopped <2.0) | Blender_Bullet_tunnel_x={b_ccd_last_x:.4}"
    );
    assert!(
        bx < 2.0,
        "Aetheria CCD projectile tunneled through thin wall x=2.0: ours_x={bx}"
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_2_dam_break_liquid_collapses_spreads_and_meshes_manifold() {
    let g = physics_golden();
    let frames = g["liquid_dam_break"]["frames"].as_array().expect("liquid frames");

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

    let mut max_com_dy = 0.0f32;
    let mut max_front_dx = 0.0f32;
    for (step, bf) in frames.iter().enumerate() {
        let ours_com_y =
            sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / sim.particles.len() as f32;
        let ours_max_x = sim.particles.iter().map(|p| p.pos.x).fold(0.0f32, f32::max);
        let b_com_y = bf["com_y"].as_f64().unwrap() as f32;
        let b_max_x = bf["max_x"].as_f64().unwrap() as f32;
        max_com_dy = max_com_dy.max((ours_com_y - b_com_y).abs());
        max_front_dx = max_front_dx.max((ours_max_x - b_max_x).abs());
        record_golden_comparison();
        if step + 1 < frames.len() {
            sim.step(1.0 / 60.0);
        }
    }
    let after_com_y =
        sim.particles.iter().map(|p| p.pos.y).sum::<f32>() / sim.particles.len() as f32;
    let after_max_x = sim.particles.iter().map(|p| p.pos.x).fold(0.0f32, f32::max);
    let b_last = frames.last().unwrap();
    let b_com_last = b_last["com_y"].as_f64().unwrap() as f32;
    let b_max_x_last = b_last["max_x"].as_f64().unwrap() as f32;
    println!(
        "[Liquid Dam Break f36] com_y ours={after_com_y:.4} blender={b_com_last:.4} (max_d={max_com_dy:.4}) | max_x ours={after_max_x:.4} blender={b_max_x_last:.4} (max_d={max_front_dx:.4})"
    );
    assert!(sim.particles.iter().all(|p| p.pos.is_finite() && p.vel.is_finite()));
    let mesh = sim.surface_mesh();
    assert!(!mesh.faces.is_empty(), "Marching Cubes must mesh collapsed dam-break surface");
    assert!(mesh.verts.iter().all(|v| v.is_finite()));
    let mesh_max_x = mesh.verts.iter().map(|v| v.x as f32).fold(0.0f32, f32::max);
    println!("[Liquid Mesh f36] verts={} faces={} mesh_max_x={mesh_max_x:.4}", mesh.verts.len(), mesh.faces.len());
    assert!((after_com_y - b_com_last).abs() < 0.16, "liquid COM vs Blender: {after_com_y} vs {b_com_last}");
    assert!((after_max_x - b_max_x_last).abs() < 0.14, "liquid particle front surge vs Blender: {after_max_x} vs {b_max_x_last}");
    assert!((mesh_max_x - b_max_x_last).abs() < 0.04, "liquid mesh front surge vs Blender: {mesh_max_x} vs {b_max_x_last}");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_3_cloth_and_hair_bvh_over_moving_sphere_mesh_zero_penetration() {
    let g = physics_golden();
    let c_frames = g["cloth_moving_sphere"]["frames"].as_array().expect("cloth frames");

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
    let mut max_avg_y_delta = 0.0f32;
    for (step_i, bf) in c_frames.iter().enumerate() {
        let sx = -0.15 + 0.3 * ((step_i as f32) / ((c_frames.len() - 1) as f32));
        let center = Vec3::new(sx, 0.25, 0.0);
        let tris = build_uv_sphere_tris(center, sphere_r);
        let bvh = MeshBvhCollider::from_triangles(&tris).expect("sphere BVH");
        if step_i > 0 {
            cloth.step(1.0 / 60.0, &[]);
            cloth.collide_mesh_bvh(&bvh, 0.02, 0.2);
        }
        let unpinned_y: Vec<f32> = cloth
            .positions
            .iter()
            .enumerate()
            .filter(|(vi, _)| !pins.contains(vi))
            .map(|(_, p)| p[1])
            .collect();
        let ours_avg_y = unpinned_y.iter().sum::<f32>() / unpinned_y.len() as f32;
        let b_avg_y = bf["avg_y"].as_f64().unwrap() as f32;
        max_avg_y_delta = max_avg_y_delta.max((ours_avg_y - b_avg_y).abs());
        record_golden_comparison();
    }
    let final_center = Vec3::new(0.15, 0.25, 0.0);
    let mut ours_min_dist = f32::INFINITY;
    for (vi, p) in cloth.positions.iter().enumerate() {
        if !pins.contains(&vi) {
            let dist = (Vec3::from_array(*p) - final_center).length();
            ours_min_dist = ours_min_dist.min(dist);
            assert!(
                dist >= sphere_r - 0.04,
                "cloth vertex {vi} must stay outside moving sphere mesh (dist={dist}, r={sphere_r})"
            );
        }
    }
    let b_last = c_frames.last().unwrap();
    let b_min_dist = b_last["min_dist_to_sphere"].as_f64().unwrap() as f32;
    let b_avg_last = b_last["avg_y"].as_f64().unwrap() as f32;
    let ours_avg_last = cloth
        .positions
        .iter()
        .enumerate()
        .filter(|(vi, _)| !pins.contains(vi))
        .map(|(_, p)| p[1])
        .sum::<f32>()
        / 72.0;
    println!(
        "[Cloth f45] avg_y ours={ours_avg_last:.4} blender={b_avg_last:.4} (max_d={max_avg_y_delta:.4}) | min_dist ours={ours_min_dist:.4} blender={b_min_dist:.4}"
    );
    assert!(
        (ours_avg_last - b_avg_last).abs() < 0.06 && (ours_min_dist - b_min_dist).abs() < 0.16,
        "cloth f45 drape vs Blender: avg_y={ours_avg_last} vs {b_avg_last}, min_dist={ours_min_dist} vs {b_min_dist}"
    );

    let h_frames = g["hair_static_sphere"]["frames"].as_array().expect("hair frames");
    let head_center = Vec3::new(0.0, 1.0, 0.0);
    let head_r = 0.28f32;
    let head_tris_arr = build_uv_sphere_tris_res(head_center, head_r, 32, 16);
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
    let mut ours_hair_min_d = f32::INFINITY;
    for (si, st) in hair.strands.iter().enumerate() {
        for p in st.points.iter().skip(1) {
            let d = (*p - head_center).length();
            ours_hair_min_d = ours_hair_min_d.min(d);
            assert!(
                d >= head_r - 0.04,
                "hair strand {si} point penetrated head BVH mesh: d={d}, r={head_r}"
            );
        }
    }
    let ours_hair_tip_y: f32 =
        hair.strands.iter().map(|s| s.points.last().unwrap().y).sum::<f32>() / hair.strands.len() as f32;
    let b_hair_last = h_frames.last().unwrap();
    let b_hair_tip_y = b_hair_last["avg_tip_y"].as_f64().unwrap() as f32;
    let b_hair_min_d = b_hair_last["min_dist_to_sphere"].as_f64().unwrap() as f32;
    record_golden_comparison();
    println!(
        "[Hair BVH f30] avg_tip_y ours={ours_hair_tip_y:.4} blender={b_hair_tip_y:.4} | min_dist ours={ours_hair_min_d:.4} blender={b_hair_min_d:.4}"
    );
    assert!(
        (ours_hair_min_d - b_hair_min_d).abs() < 0.03,
        "hair BVH sphere clearance vs Blender: ours={ours_hair_min_d} vs blender={b_hair_min_d}"
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_4_ocean_fft_supports_non_pot_and_produces_directional_chop() {
    let g = physics_golden();
    let bo = &g["ocean_jonswap"];
    let b_rms_15_t0 = bo["rms_h_scale15_t0"].as_f64().unwrap() as f32;
    let b_rms_15_t08 = bo["rms_h_scale15_t08"].as_f64().unwrap() as f32;
    let b_scale_ratio = bo["scale_ratio"].as_f64().unwrap() as f32;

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
        let rms_h1 = (f1.height.iter().map(|v| v * v).sum::<f32>() / f1.height.len() as f32).sqrt();
        let rms_dx = (f0.disp_x.iter().map(|v| v * v).sum::<f32>() / f0.disp_x.len() as f32).sqrt();
        let rms_dz = (f0.disp_z.iter().map(|v| v * v).sum::<f32>() / f0.disp_z.len() as f32).sqrt();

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
        record_golden_comparison();
        println!(
            "[Ocean res={res}] rms_h(t=0) ours={rms_h:.5} blender={b_rms_15_t0:.5} | rms_h(t=0.8) ours={rms_h1:.5} blender={b_rms_15_t08:.5} | scale_ratio ours={ratio:.5} blender={b_scale_ratio:.5} | chop dx={rms_dx:.4} dz={rms_dz:.4}"
        );
        assert!(
            (rms_h - b_rms_15_t0).abs() < 0.25,
            "ocean RMS height res={res} vs Blender {b_rms_15_t0}: ours={rms_h}"
        );
        assert!(
            rms_dx > 0.50 && rms_dx > rms_dz * 3.0,
            "ocean horizontal chop must match directional Blender wind_alignment=0.85 for res={res}: rms_dx={rms_dx}, rms_dz={rms_dz}"
        );
        assert_ne!(f0.height, f1.height, "ocean waves must advance in time");
        assert!(
            (ratio - b_scale_ratio).abs() < 1e-4,
            "ocean amplitude scale ratio ours={ratio} vs Blender={b_scale_ratio}"
        );
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_5_smoke_buoyant_plume_rises_toward_blender_rate() {
    let g = physics_golden();
    let s_frames = g["smoke_buoyant_plume"]["frames"].as_array().expect("smoke frames");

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
    let mut max_com_dh = 0.0f32;
    let mut last_com = 0.0f32;
    let mut last_dens = 0.0f32;
    for (step, bf) in s_frames.iter().enumerate() {
        smoke.step(1.0 / 60.0, &[em.clone()]);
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
        let b_com_h = bf["com_rel_h"].as_f64().unwrap() as f32;
        max_com_dh = max_com_dh.max((com_rel_h - b_com_h).abs());
        last_com = com_rel_h;
        last_dens = total_dens;
        record_golden_comparison();
        let _ = step;
    }
    let b_last_com = s_frames.last().unwrap()["com_rel_h"].as_f64().unwrap() as f32;
    println!(
        "[Smoke Plume f20] com_rel_h ours={last_com:.5} blender={b_last_com:.5} max_delta={max_com_dh:.5} total_dens={last_dens:.2}"
    );
    assert!(last_dens > 20.0, "smoke inflow must emit mass: total_dens={last_dens}");
    assert!(
        (last_com - b_last_com).abs() < 0.005 && max_com_dh < 0.075,
        "smoke COM height ours={last_com} vs Blender={b_last_com} (max_delta={max_com_dh})"
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON from Blender 5.3.1"]
fn parity_6_softbody_hair_dynamic_paint_and_vortex_calibration() {
    let g = physics_golden();

    let sb_frames = g["softbody_goal_05"]["frames"].as_array().expect("softbody frames");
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
    let mut max_sb_dy = 0.0f32;
    for (step, bf) in sb_frames.iter().enumerate() {
        let ours_y = sb.positions.iter().map(|p| p.y).sum::<f32>() / nv as f32;
        let b_y = bf["avg_y"].as_f64().unwrap() as f32;
        max_sb_dy = max_sb_dy.max((ours_y - b_y).abs());
        record_golden_comparison();
        if step + 1 < sb_frames.len() {
            sb.step(1.0 / 60.0, None, &[], &[], Some(0.0));
        }
    }
    let ours_sb_last = sb.positions.iter().map(|p| p.y).sum::<f32>() / nv as f32;
    let b_sb_last = sb_frames.last().unwrap()["avg_y"].as_f64().unwrap() as f32;
    println!(
        "[SoftBody goal=0.5 f30] avg_y ours={ours_sb_last:.5} blender={b_sb_last:.5} max_delta={max_sb_dy:.5}"
    );
    assert!(
        (ours_sb_last - b_sb_last).abs() < 0.03 && max_sb_dy < 0.035,
        "SoftBody goal=0.5 avg_y ours={ours_sb_last} vs Blender={b_sb_last} (max_delta={max_sb_dy})"
    );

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
    sb_fric.positions = moved_goal.clone();
    sb_fric.step(1.0 / 60.0, Some(&moved_goal), &[], &[], None);
    assert!(
        sb_fric.velocities[0].x > 0.0,
        "goal_friction must pull vertex in direction of moving goal: vel_x={}",
        sb_fric.velocities[0].x
    );

    let h_frames = g["hair_static_sphere"]["frames"].as_array().unwrap();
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
    let b_len_ratio = h_frames.last().unwrap()["avg_len_ratio"].as_f64().unwrap() as f32;
    let b_tip_y = h_frames.last().unwrap()["avg_tip_y"].as_f64().unwrap() as f32;
    record_golden_comparison();
    println!(
        "[Hair XPBD f45 vs Blender f30] len_ratio ours={avg_len_ratio:.4} blender={b_len_ratio:.4} | tip_y ours={avg_tip_y:.4} blender={b_tip_y:.4}"
    );
    assert!(
        (avg_len_ratio - b_len_ratio).abs() < 0.015 && (avg_tip_y - b_tip_y).abs() < 0.18,
        "hair XPBD vs Blender: len_ratio={avg_len_ratio} vs {b_len_ratio}, tip_y={avg_tip_y} vs {b_tip_y}"
    );

    let dp_frames = g["dynamic_paint_waves"]["frames"].as_array().expect("dp frames");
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
    let b_dp_last = dp_frames.last().unwrap();
    let b_min_h = b_dp_last["min_h"].as_f64().unwrap() as f32;
    let b_max_h = b_dp_last["max_h"].as_f64().unwrap() as f32;
    record_golden_comparison();
    println!(
        "[Dynamic Paint Wave f20] ours=[{min_h:.5}, {max_h:.5}] | blender=[{b_min_h:.5}, {b_max_h:.5}]"
    );
    assert!(
        (min_h - b_min_h).abs() < 0.16 && (max_h - b_max_h).abs() < 0.08,
        "Dynamic Paint wave amplitude vs Blender: ours=[{min_h},{max_h}] vs blender=[{b_min_h},{b_max_h}]"
    );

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
    let b_wind_accel = g["force_fields"]["wind_plane_x_accel_default_ts"].as_f64().unwrap() as f32;
    record_golden_comparison();
    println!(
        "[Wind Plane +X] a_60={:.5} a_30={:.5} blender_default_ts_accel={b_wind_accel:.5}",
        a_60.x, a_30.x
    );
    assert!(
        (a_60 - a_30).length() < 1e-5 && (a_60.x - b_wind_accel).abs() < 1e-4,
        "Wind accel must match Blender BKE_effect_eval 2.4x rate: ours={} vs blender={b_wind_accel}",
        a_60.x
    );

    let v_frames = g["force_fields"]["vortex_point_z_frames"].as_array().expect("vortex frames");
    let vort_pt = ForceFieldSpec {
        kind: ForceFieldKind::Vortex,
        strength: 5.0,
        direction: Vec3::Z,
        power: 0.0,
        ..Default::default()
    };
    let mut vpos = Vec3::new(1.0, 0.0, 0.0);
    let mut vvel = Vec3::ZERO;
    let mut max_v_err = 0.0f32;
    let dt = 1.0 / 60.0;
    for (f, bf) in v_frames.iter().enumerate() {
        let bp = bf["pos"].as_array().unwrap();
        let bpos = Vec3::new(
            bp[0].as_f64().unwrap() as f32,
            bp[1].as_f64().unwrap() as f32,
            bp[2].as_f64().unwrap() as f32,
        );
        max_v_err = max_v_err.max((vpos - bpos).length());
        record_golden_comparison();
        if f + 1 < v_frames.len() {
            let a = eval_force_field(
                &vort_pt,
                &EffectedPoint { position: vpos, velocity: vvel, size: 0.0, charge: 1.0 },
                dt,
                f as f32 * dt,
            );
            vvel += a * dt;
            vpos += vvel * dt;
        }
    }
    let b_vlast = v_frames.last().unwrap();
    let b_vradius = b_vlast["radius"].as_f64().unwrap() as f32;
    let b_vpos = b_vlast["pos"].as_array().unwrap();
    println!(
        "[Vortex Point f30] ours pos={vpos} r={:.5} | blender pos=[{}, {}, {}] r={b_vradius:.5} max_pos_err={max_v_err:.5}",
        vpos.length(),
        b_vpos[0],
        b_vpos[1],
        b_vpos[2]
    );
    assert!(
        vpos.is_finite() && (vpos.length() - b_vradius).abs() < 0.03 && max_v_err < 0.03,
        "Point Vortex delta vs Blender: ours={} vs blender={b_vradius} max_pos_err={max_v_err}",
        vpos.length()
    );
    assert!(
        GOLDEN_COMPARISONS.load(Ordering::Relaxed) >= 35,
        "Physics Blender parity executed fewer than 35 comparisons in parity_6"
    );
}

#[test]
fn physics_non_ignored_solver_sanity_and_ccd_contract() {
    let mut sys = JoltPhysicsSystem::new();
    sys.add_body(BodyCreationSettings::static_box(
        "thin_wall",
        Vec3::new(2.0, 2.0, 5.0),
        Vec3::new(0.03, 2.0, 2.0),
    ));
    let b = sys.add_body(BodyCreationSettings::dynamic_sphere(
        "bullet",
        Vec3::new(0.0, 2.0, 5.0),
        0.08,
        0.5,
    ));
    sys.set_linear_velocity(b, Vec3::new(120.0, 0.0, 0.0));
    for _ in 0..8 {
        sys.update(1.0 / 60.0);
    }
    assert!(sys.body(b).unwrap().position.x < 2.05);
}
