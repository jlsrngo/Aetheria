use aetheria_render::camera::Camera3D;
use aetheria_render::cloth_sim::{simulate_cloth_mesh, CapsuleCollider, ClothMeshSpec};
use aetheria_render::mesh::{uv_sphere, MeshData, Vertex};
use aetheria_render::physics::{evaluate_verlet_chain, VerletChainParams};
use aetheria_render::renderer::{DrawItem, DrawKind, RigRenderer};
use aetheria_render::rigid_body::{
    simulate_physics_scene, CompoundPartSpec, PhysicsBodyKind, PhysicsBodySpec, PhysicsJointKind,
    PhysicsJointSpec, PhysicsSceneSpec, PhysicsShapeSpec,
};
use aetheria_render::scene::RigScene;
use aetheria_render::schema::{ActorSpec, ClothMeshSceneSpec, RigFilmSpec, TimelineBeat};
use glam::{Mat4, Vec3};
use std::time::Instant;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_f32_slice(vals: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &v in vals {
        for &b in &v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

#[test]
fn m0_repro_f1_golden_and_baselines() {
    let mut renderer = RigRenderer::new().expect("renderer");
    // -------------------------------------------------------------------------
    // 1. Reproduce fact #6: actor-scoped cloth_meshes does NOT follow actor pose
    // -------------------------------------------------------------------------
    let make_actor_cloth_film = |x_pos: f32, y_pos: f32, yaw_deg: f32| {
        let mut spec = RigFilmSpec::default();
        spec.fps = 24;
        spec.width = 128;
        spec.height = 128;
        spec.actors = vec![ActorSpec {
            id: "hero".to_string(),
            preset: "mannequin".to_string(),
            start_pos: [x_pos, y_pos, 0.0],
            start_yaw: yaw_deg,
            scale: 1.0,
            hide_mannequin_body: true,
            cloth_meshes: vec![ClothMeshSceneSpec {
                id: "cape".to_string(),
                spec: ClothMeshSpec {
                    cols: 5,
                    rows: 5,
                    spacing_m: 0.10,
                    origin: [-0.2, 1.2, 0.0],
                    pinned_indices: vec![0, 1, 2, 3, 4],
                    ..Default::default()
                },
                floor_y: Some(0.0),
                capsules: Vec::new(),
                color: Some("#cc3344".to_string()),
                sample_fps: Some(24.0),
                pinned_bindings: Vec::new(),
                colliders_from: None,
            }],
            ..Default::default()
        }];
        spec.timeline = vec![TimelineBeat {
            t: [0.0, 1.0],
            actor: "hero".to_string(),
            base: "idle".to_string(),
            ..Default::default()
        }];
        spec
    };
    let mut s1 = RigScene::new(make_actor_cloth_film(0.0, 0.0, 0.0), None).expect("scene1");
    let mut s2 = RigScene::new(make_actor_cloth_film(1.5, 1.0, 90.0), None).expect("scene2");
    let fixed_cam = Camera3D {
        eye: Vec3::new(0.0, 1.0, 3.0),
        target: Vec3::new(0.0, 0.8, 0.0),
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let img1 = s1
        .render_frame_rgba_with_camera(&mut renderer, 0.5, 128, 128, fixed_cam, Some([0.0, 0.0, 0.0, 0.0]), false)
        .expect("render1");
    let img2 = s2
        .render_frame_rgba_with_camera(&mut renderer, 0.5, 128, 128, fixed_cam, Some([0.0, 0.0, 0.0, 0.0]), false)
        .expect("render2");
    assert_eq!(
        img1, img2,
        "M0 REPRO #6: actor-scoped cloth_meshes ignores actor position/yaw"
    );
    println!(
        "M0_REPRO_6_ACTOR_CLOTH_IGNORES_POSE=CONFIRMED hash={:#018x}",
        fnv1a_64(&img1)
    );

    // -------------------------------------------------------------------------
    // 2. Freeze F1(a): 4 legacy rigid-body physics bakes
    // -------------------------------------------------------------------------
    let mut b_ff = PhysicsBodySpec::sphere("ball", 1.0, 0.25);
    b_ff.position = [0.0, 5.0, 0.0];
    b_ff.linear_damping = 0.0;
    let free_fall_spec = PhysicsSceneSpec {
        bodies: vec![b_ff],
        ..Default::default()
    };

    let mut b_bounce = PhysicsBodySpec::sphere("ball", 1.0, 0.2);
    b_bounce.position = [0.0, 2.2, 0.0];
    b_bounce.restitution = 0.8;
    b_bounce.linear_damping = 0.0;
    let bounce_spec = PhysicsSceneSpec {
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), b_bounce],
        ..Default::default()
    };

    let mut anchor = PhysicsBodySpec::sphere("anchor", 1.0, 0.05);
    anchor.kind = PhysicsBodyKind::Fixed;
    anchor.position = [0.0, 2.0, 0.0];
    let mut bob = PhysicsBodySpec::sphere("bob", 1.0, 0.1);
    bob.position = [1.0, 2.0, 0.0];
    bob.linear_damping = 0.0;
    let pendulum_spec = PhysicsSceneSpec {
        bodies: vec![anchor, bob],
        joints: vec![PhysicsJointSpec {
            id: "rod".to_string(),
            kind: PhysicsJointKind::Distance {
                max_distance_m: 1.0,
            },
            body_a: "anchor".to_string(),
            body_b: "bob".to_string(),
            anchor_a: [0.0, 0.0, 0.0],
            anchor_b: [0.0, 0.0, 0.0],
            contacts_enabled: false,
        }],
        ..Default::default()
    };

    let mut crate_b = PhysicsBodySpec::cuboid("crate", 2.0, [0.25, 0.25, 0.25]);
    crate_b.position = [0.0, 0.5, 0.0];
    crate_b.restitution = 0.1;
    crate_b.friction = 0.6;
    let box_rest_spec = PhysicsSceneSpec {
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), crate_b],
        ..Default::default()
    };

    for (name, spec) in [
        ("free_fall", &free_fall_spec),
        ("bounce", &bounce_spec),
        ("pendulum", &pendulum_spec),
        ("box_rest", &box_rest_spec),
    ] {
        let res = simulate_physics_scene(spec, 1.5, 30.0).expect(name);
        let json = serde_json::to_vec(&res).unwrap();
        println!(
            "F1A_GOLDEN_{}={:#018x} bytes={}",
            name,
            fnv1a_64(&json),
            json.len()
        );
    }

    // -------------------------------------------------------------------------
    // 3. Freeze F1(b): 4 legacy cloth bakes
    // -------------------------------------------------------------------------
    let base_cloth = ClothMeshSpec {
        cols: 8,
        rows: 8,
        spacing_m: 0.08,
        origin: [0.0, 1.2, 0.0],
        pinned_indices: (0..8).collect(),
        ..Default::default()
    };
    let mut xpbd_cloth = base_cloth.clone();
    xpbd_cloth.xpbd_compliance = Some(0.0005);
    let mut self_cloth = base_cloth.clone();
    self_cloth.enable_self_collision = true;
    let mut wind_cloth = base_cloth.clone();
    wind_cloth.wind_accel = [4.0, 0.0, 1.5];
    wind_cloth.wind_gust_amp = [1.5, 0.2, 0.5];

    for (name, cspec) in [
        ("standard", &base_cloth),
        ("xpbd", &xpbd_cloth),
        ("self_collision", &self_cloth),
        ("wind", &wind_cloth),
    ] {
        let res = simulate_cloth_mesh(cspec, &[], Some(0.0), 1.0, 30.0).expect(name);
        let flat: Vec<f32> = res
            .frames
            .iter()
            .flat_map(|f| f.vertices.iter().flat_map(|p| p.iter().copied()))
            .collect();
        println!(
            "F1B_GOLDEN_{}={:#018x} frames={}",
            name,
            hash_f32_slice(&flat),
            res.frames.len()
        );
    }

    // -------------------------------------------------------------------------
    // 4. Freeze F1(c): Verlet scarf/cape at t in {0, 0.5, 1, 2}
    // -------------------------------------------------------------------------
    for (name, params) in [
        ("hero_scarf", VerletChainParams::hero_scarf(1.0)),
        ("hero_cape", VerletChainParams::hero_cape(1.0)),
    ] {
        let mut pts = Vec::new();
        for &t in &[0.0f32, 0.5, 1.0, 2.0] {
            let chain = evaluate_verlet_chain(t, 24.0, params, |tau| {
                (
                    Vec3::new((tau * 2.0).sin() * 0.2, 1.4, tau * 0.5),
                    Vec3::new(0.0, 0.0, -1.0),
                    Vec3::X,
                )
            });
            for p in chain {
                pts.extend_from_slice(&[p.x, p.y, p.z]);
            }
        }
        println!("F1C_GOLDEN_{}={:#018x}", name, hash_f32_slice(&pts));
    }

    // -------------------------------------------------------------------------
    // 5. Freeze F1(d): legacy prop render hash
    // -------------------------------------------------------------------------
    let sphere = uv_sphere(0.4, 24, 16);
    renderer.upload_mesh(1001, &sphere);
    let cam = Camera3D {
        eye: Vec3::new(0.0, 1.0, 3.0),
        target: Vec3::new(0.0, 0.4, 0.0),
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let item = DrawItem {
        mesh_key: 1001,
        model: Mat4::from_translation(Vec3::new(0.0, 0.4, 0.0)),
        base_color: [0.8, 0.3, 0.3, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let rgba = renderer
        .render_frame_rgba(
            256,
            256,
            [0.1, 0.1, 0.12, 1.0],
            Vec3::new(0.5, 0.8, 0.4),
            &cam,
            &[item],
        )
        .expect("render prop");
    println!(
        "F1D_GOLDEN_PROP_RENDER={:#018x} bytes={}",
        fnv1a_64(&rgba),
        rgba.len()
    );

    // -------------------------------------------------------------------------
    // 6. M0 Baseline Metrics: Cloth F5 (free fall, strain, floor slide, jump)
    // -------------------------------------------------------------------------
    let ff_cloth = ClothMeshSpec {
        cols: 4,
        rows: 4,
        spacing_m: 0.1,
        origin: [0.0, 10.0, 0.0],
        pinned_indices: Vec::new(),
        damping: 0.0,
        ..Default::default()
    };
    let ff_res = simulate_cloth_mesh(&ff_cloth, &[], None, 1.0, 30.0).expect("ff_cloth");
    let com_y = |pts: &[[f32; 3]]| pts.iter().map(|p| p[1]).sum::<f32>() / pts.len() as f32;
    let y0 = com_y(&ff_res.frames[0].vertices);
    let last_f = ff_res.frames.last().unwrap();
    let y_sim = com_y(&last_f.vertices);
    let y_analytic = y0 - 0.5 * 9.81 * last_f.time_sec * last_f.time_sec;
    let drop_sim = (y0 - y_sim).abs();
    let drop_analytic = (y0 - y_analytic).abs();
    let ff_err_pct = ((drop_sim - drop_analytic).abs() / drop_analytic.max(1e-6)) * 100.0;
    println!(
        "BASELINE_F5_FREEFALL_T={:.3}s drop_sim={:.5}m drop_analytic={:.5}m err={:.3}%",
        last_f.time_sec, drop_sim, drop_analytic, ff_err_pct
    );

    let drape16 = ClothMeshSpec {
        cols: 16,
        rows: 16,
        spacing_m: 0.05,
        origin: [0.0, 2.0, 0.0],
        pinned_indices: (0..16).collect(),
        ..Default::default()
    };
    let drape_res = simulate_cloth_mesh(&drape16, &[], None, 2.0, 30.0).expect("drape16");
    let last_pts = &drape_res.frames.last().unwrap().vertices;
    let mut max_strain = 0.0f32;
    for r in 0..16 {
        for c in 0..16 {
            let idx = r * 16 + c;
            if c + 1 < 16 {
                let d = Vec3::from(last_pts[idx]).distance(Vec3::from(last_pts[idx + 1]));
                max_strain = max_strain.max((d - 0.05).abs() / 0.05);
            }
            if r + 1 < 16 {
                let d = Vec3::from(last_pts[idx]).distance(Vec3::from(last_pts[idx + 16]));
                max_strain = max_strain.max((d - 0.05).abs() / 0.05);
            }
        }
    }
    println!("BASELINE_F5_STRAIN_16X16={:.3}%", max_strain * 100.0);

    for (label, wind_x) in [("no_friction_wind3", 3.0f32), ("no_friction_wind8", 8.0f32)] {
        let fspec = ClothMeshSpec {
            cols: 4,
            rows: 4,
            spacing_m: 0.08,
            origin: [0.0, 0.012, 0.0],
            pinned_indices: Vec::new(),
            wind_accel: [wind_x, 0.0, 0.0],
            damping: 0.0,
            ..Default::default()
        };
        let fres = simulate_cloth_mesh(&fspec, &[], Some(0.0), 2.0, 30.0).expect(label);
        let x0 = fres.frames[0].vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
        let x2 = fres.frames.last().unwrap().vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
        println!("BASELINE_F5_FRICTION_{} dx_2s={:.5}m", label, x2 - x0);
    }

    let cap = CapsuleCollider {
        a: [0.2, 0.5, 0.05],
        b: [0.2, 1.3, 0.05],
        radius: 0.14,
    };
    let cap_res = simulate_cloth_mesh(&drape16, &[cap.clone()], Some(0.0), 1.5, 30.0).expect("cap");
    let mut max_pen = 0.0f32;
    let mut max_jump = 0.0f32;
    for w in cap_res.frames.windows(2) {
        for (p0, p1) in w[0].vertices.iter().zip(w[1].vertices.iter()) {
            max_jump = max_jump.max(Vec3::from(*p0).distance(Vec3::from(*p1)));
        }
    }
    for f in &cap_res.frames {
        for &p in &f.vertices {
            let p = Vec3::from(p);
            let a = Vec3::from(cap.a);
            let b = Vec3::from(cap.b);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            let closest = a + ab * t;
            let dist = p.distance(closest);
            let pen = (cap.radius + drape16.thickness_m) - dist;
            if pen > max_pen {
                max_pen = pen;
            }
        }
    }
    println!(
        "BASELINE_F4_STATIC_CAPSULE max_pen={:.5}m max_jump_30fps={:.5}m",
        max_pen, max_jump
    );

    // -------------------------------------------------------------------------
    // 7. M0 Spike 4: Rapier TriMesh + Compound + CCD (100 launches) + Dynamic check
    // -------------------------------------------------------------------------
    let thin_wall_verts = vec![
        [-2.0, 0.0, -0.025],
        [2.0, 0.0, -0.025],
        [2.0, 2.0, -0.025],
        [-2.0, 2.0, -0.025],
        [-2.0, 0.0, 0.025],
        [2.0, 0.0, 0.025],
        [2.0, 2.0, 0.025],
        [-2.0, 2.0, 0.025],
    ];
    let thin_wall_tris = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 4, 5],
        [0, 5, 1],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 5, 6],
        [1, 6, 2],
    ];

    let mut dyn_mesh = PhysicsBodySpec::cuboid("dyn_mesh", 1.0, [0.5, 0.5, 0.5]);
    dyn_mesh.shape = PhysicsShapeSpec::TriMesh {
        vertices: thin_wall_verts.clone(),
        indices: thin_wall_tris.clone(),
    };
    dyn_mesh.position = [0.0, 1.0, 0.0];
    let dyn_trimesh_spec = PhysicsSceneSpec {
        bodies: vec![dyn_mesh],
        ..Default::default()
    };
    let dyn_trimesh_result = simulate_physics_scene(&dyn_trimesh_spec, 0.1, 30.0);
    println!(
        "SPIKE4_DYNAMIC_TRIMESH_ACCEPTED={}",
        dyn_trimesh_result.is_ok()
    );

    let mut tunnels = 0usize;
    for seed in 0..100u64 {
        let speed = 5.0 + ((seed * 37) % 21) as f32;
        let mut wall = PhysicsBodySpec::fixed_floor("wall", 0.0);
        wall.shape = PhysicsShapeSpec::TriMesh {
            vertices: thin_wall_verts.clone(),
            indices: thin_wall_tris.clone(),
        };
        let mut proj = PhysicsBodySpec::sphere("proj", 1.0, 0.04);
        proj.position = [0.0, 1.0, -0.5];
        proj.linear_velocity = [0.0, 0.0, speed];
        proj.restitution = 0.2;
        proj.linear_damping = 0.0;
        proj.enable_ccd = true;
        let ccd_spec = PhysicsSceneSpec {
            gravity: [0.0, 0.0, 0.0],
            bodies: vec![wall, proj],
            ..Default::default()
        };
        let sim = simulate_physics_scene(&ccd_spec, 0.5, 60.0).expect("ccd_spec");
        let max_z = sim
            .frames
            .iter()
            .map(|f| f.bodies["proj"].position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        if max_z > 0.025 {
            tunnels += 1;
        }
    }
    println!("SPIKE4_CCD_TRIMESH_100_LAUNCHES_TUNNELS={}", tunnels);

    // -------------------------------------------------------------------------
    // 8. M0 Spike 6: 2000-quad emitter upload_mesh + 1280x720 render timing
    // -------------------------------------------------------------------------
    let quad_count = 2000usize;
    let mut vertices = Vec::with_capacity(quad_count * 4);
    let mut indices = Vec::with_capacity(quad_count * 6);
    for i in 0..quad_count {
        let base = (i * 4) as u32;
        let x = ((i % 50) as f32 - 25.0) * 0.08;
        let y = ((i / 50) as f32) * 0.05;
        let z = ((i % 7) as f32 - 3.0) * 0.2;
        let s = 0.025;
        let corners = [
            [x - s, y - s, z],
            [x + s, y - s, z],
            [x + s, y + s, z],
            [x - s, y + s, z],
        ];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for k in 0..4 {
            vertices.push(Vertex {
                pos: corners[k],
                normal: [0.0, 0.0, 1.0],
                smooth_normal: [0.0, 0.0, 1.0],
                uv: uvs[k],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let quad_mesh = MeshData { vertices, indices };
    let mut times_ms = Vec::with_capacity(10);
    for frame in 0..10u64 {
        let t0 = Instant::now();
        renderer.upload_mesh(2000 + frame, &quad_mesh);
        let draw_item = DrawItem {
            mesh_key: 2000 + frame,
            model: Mat4::IDENTITY,
            base_color: [0.95, 0.85, 0.55, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let _img = renderer
            .render_frame_rgba(
                1280,
                720,
                [0.1, 0.1, 0.12, 1.0],
                Vec3::new(0.5, 0.8, 0.4),
                &cam,
                &[draw_item],
            )
            .expect("render 2000 quads");
        times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let mean_ms = times_ms.iter().sum::<f64>() / times_ms.len() as f64;
    let max_ms = times_ms.iter().copied().fold(0.0f64, f64::max);
    println!(
        "SPIKE6_2000_QUADS_1280X720 mean_ms={:.2} max_ms={:.2}",
        mean_ms, max_ms
    );

    let _ = CompoundPartSpec {
        shape: Box::new(PhysicsShapeSpec::Sphere { radius_m: 0.1 }),
        position: [0.0, 0.0, 0.0],
        rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
    };
}
