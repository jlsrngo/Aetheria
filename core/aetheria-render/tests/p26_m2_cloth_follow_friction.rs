use aetheria_render::cloth_sim::{simulate_cloth_mesh, ClothMeshSpec};
use aetheria_render::physics::{evaluate_verlet_chain, VerletChainParams};
use aetheria_render::{
    bake_actor_bone_bound_cloth, build_skeleton_capsules, load_collider_profile, ActorSpec,
    BoneId, ClothMeshSceneSpec, ClothPinBinding, RigFilmSpec, RigProportions, RigScene,
    TimelineBeat, WorldSkeleton,
};
use glam::Vec3;
use std::collections::HashMap;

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
fn f4_cloth_follows_actor_across_walk_jump_sit_without_penetration_or_popping() {
    let profile = load_collider_profile("anime_humanoid").expect("anime_humanoid");
    let props = RigProportions::default();

    for motion in ["walk", "jump", "sit"] {
        let mut pinned_bindings = Vec::new();
        for c in 0..16usize {
            let x_off = (c as f32 - 7.5) * 0.025;
            pinned_bindings.push(ClothPinBinding {
                index: c,
                bone: "hips".to_string(),
                offset_local: [x_off, 0.0, -0.10],
            });
        }
        let cm = ClothMeshSceneSpec {
            id: format!("skirt_{}", motion),
            spec: ClothMeshSpec {
                cols: 16,
                rows: 16,
                spacing_m: 0.025,
                origin: [0.0, 0.9, -0.10],
                pinned_indices: (0..16).collect(),
                thickness_m: 0.012,
                friction: 0.25,
                ..Default::default()
            },
            color: Some("#38bdf8".to_string()),
            floor_y: Some(0.0),
            capsules: Vec::new(),
            sample_fps: Some(30.0),
            pinned_bindings: pinned_bindings.clone(),
            colliders_from: Some("anime_humanoid".to_string()),
        };

        let mut film = RigFilmSpec::default();
        film.fps = 30;
        film.width = 160;
        film.height = 120;
        film.actors = vec![ActorSpec {
            id: "hero".to_string(),
            preset: "mannequin".to_string(),
            scale: 1.0,
            cloth_meshes: vec![cm.clone()],
            ..Default::default()
        }];
        film.timeline = vec![TimelineBeat {
            t: [0.0, 1.0],
            actor: "hero".to_string(),
            base: motion.to_string(),
            ..Default::default()
        }];

        // Determinism check (F4 iv): two RigScene constructions must match byte-for-byte
        let s1 = RigScene::new(film.clone(), None).expect("scene 1");
        let s2 = RigScene::new(film.clone(), None).expect("scene 2");

        // Evaluate direct baker to inspect exact vertex trajectories
        let prop_map = HashMap::new();
        let actor = &film.actors[0];
        let baked_a = bake_actor_bone_bound_cloth(
            "actor:hero",
            &cm,
            1.0,
            30.0,
            actor.scale,
            None,
            |t| {
                let (_, pose) = s1.eval_actor_pose_public(actor, &prop_map, t);
                WorldSkeleton::solve(&pose, props, actor.scale)
            },
        )
        .expect("baked_a");
        let baked_b = bake_actor_bone_bound_cloth(
            "actor:hero",
            &cm,
            1.0,
            30.0,
            actor.scale,
            None,
            |t| {
                let (_, pose) = s2.eval_actor_pose_public(actor, &prop_map, t);
                WorldSkeleton::solve(&pose, props, actor.scale)
            },
        )
        .expect("baked_b");
        assert_eq!(
            serde_json::to_vec(&baked_a.bake).unwrap(),
            serde_json::to_vec(&baked_b.bake).unwrap(),
            "F4(iv) cloth bake must be byte-identical for {}",
            motion
        );

        let mut max_pin_err = 0.0f32;
        let mut max_pen = 0.0f32;
        let mut severe_pen_frames = 0usize;
        let mut max_jump = 0.0f32;

        for (fi, frame) in baked_a.bake.frames.iter().enumerate() {
            let (_, pose) = s1.eval_actor_pose_public(actor, &prop_map, frame.time_sec);
            let skel = WorldSkeleton::solve(&pose, props, actor.scale);
            let hips_idx = BoneId::from_name("hips").unwrap().idx();
            for pb in &pinned_bindings {
                let expected = skel.world_pos[hips_idx]
                    + skel.world_rot[hips_idx] * Vec3::from_array(pb.offset_local);
                let got = Vec3::from_array(frame.vertices[pb.index]);
                max_pin_err = max_pin_err.max(got.distance(expected));
            }
            let caps = build_skeleton_capsules(&profile, &skel, actor.scale).unwrap();
            let mut frame_severe = false;
            for (vi, &v) in frame.vertices.iter().enumerate() {
                if vi < 16 {
                    continue;
                }
                let p = Vec3::from_array(v);
                for cap in &caps {
                    let a = Vec3::from_array(cap.a);
                    let b = Vec3::from_array(cap.b);
                    let ab = b - a;
                    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0.0, 1.0);
                    let closest = a + ab * t;
                    let dist = p.distance(closest);
                    let pen = (cap.radius + cm.spec.thickness_m) - dist;
                    if pen > max_pen {
                        max_pen = pen;
                    }
                    if pen > cm.spec.thickness_m {
                        frame_severe = true;
                    }
                }
            }
            if frame_severe {
                severe_pen_frames += 1;
            }
            if fi > 0 {
                let prev = &baked_a.bake.frames[fi - 1].vertices;
                for (p0, p1) in prev.iter().zip(frame.vertices.iter()) {
                    max_jump = max_jump.max(Vec3::from_array(*p0).distance(Vec3::from_array(*p1)));
                }
            }
        }
        println!(
            "F4_{}: max_pin_err={:.6}m max_pen={:.5}m severe_frames={} max_jump_30fps={:.5}m",
            motion, max_pin_err, max_pen, severe_pen_frames, max_jump
        );
        assert!(max_pin_err <= 1e-4, "F4(i) pin err {max_pin_err} > 1e-4");
        assert!(
            max_pen <= 0.5 * cm.spec.thickness_m,
            "F4(ii) max_pen {max_pen} > 0.5*thickness"
        );
        assert_eq!(severe_pen_frames, 0, "F4(ii) severe penetration frames != 0");
        assert!(max_jump <= 0.25, "F4(iii) max_jump {max_jump} > 0.25m");
    }
}

#[test]
fn f5_cloth_freefall_coulomb_friction_strain_and_self_collision_report() {
    // F5(i): free fall <= 2%
    let ff_spec = ClothMeshSpec {
        cols: 4,
        rows: 4,
        spacing_m: 0.1,
        origin: [0.0, 10.0, 0.0],
        pinned_indices: Vec::new(),
        damping: 0.0,
        ..Default::default()
    };
    let ff_res = simulate_cloth_mesh(&ff_spec, &[], None, 1.0, 30.0).expect("ff");
    let com_y = |pts: &[[f32; 3]]| pts.iter().map(|p| p[1]).sum::<f32>() / pts.len() as f32;
    let drop_sim = (com_y(&ff_res.frames[0].vertices) - com_y(&ff_res.frames.last().unwrap().vertices)).abs();
    let drop_ana = 0.5 * 9.81 * 1.0;
    let err_pct = ((drop_sim - drop_ana).abs() / drop_ana) * 100.0;
    println!("F5_I_FREEFALL err={:.3}%", err_pct);
    assert!(err_pct <= 2.0, "F5(i) freefall err {err_pct}% > 2%");

    // F5(ii): Coulomb friction on floor (mu = 0.5, g = 9.81 => mu*g = 4.905)
    let stick_spec = ClothMeshSpec {
        cols: 4,
        rows: 4,
        spacing_m: 0.08,
        origin: [0.0, 0.012, 0.0],
        pinned_indices: Vec::new(),
        wind_accel: [3.0, 0.0, 0.0], // < 0.9 * 4.905 = 4.4145
        friction: 0.5,
        damping: 0.0,
        ..Default::default()
    };
    let stick_res = simulate_cloth_mesh(&stick_spec, &[], Some(0.0), 2.0, 30.0).expect("stick");
    let x0 = stick_res.frames[0].vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
    let x2 = stick_res.frames.last().unwrap().vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
    let stick_dx = (x2 - x0).abs();
    println!("F5_II_STICK dx_2s={:.6}m (<= 0.005m)", stick_dx);
    assert!(stick_dx <= 0.005, "F5(ii) stick dx {stick_dx} > 5mm");

    let slide_a = 8.0f32; // > 1.1 * 4.905 = 5.3955
    let slide_spec = ClothMeshSpec {
        wind_accel: [slide_a, 0.0, 0.0],
        ..stick_spec
    };
    let slide_res = simulate_cloth_mesh(&slide_spec, &[], Some(0.0), 2.0, 30.0).expect("slide");
    let sx0 = slide_res.frames[0].vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
    let sx2 = slide_res.frames.last().unwrap().vertices.iter().map(|p| p[0]).sum::<f32>() / 16.0;
    let acc_meas = 2.0 * (sx2 - sx0) / (2.0 * 2.0);
    let acc_expected = slide_a - 0.5 * 9.81;
    let acc_err_pct = ((acc_meas - acc_expected).abs() / acc_expected) * 100.0;
    println!(
        "F5_II_SLIDE acc_meas={:.4}m/s2 acc_expected={:.4}m/s2 err={:.2}%",
        acc_meas, acc_expected, acc_err_pct
    );
    assert!(acc_err_pct <= 15.0, "F5(ii) slide acc err {acc_err_pct}% > 15%");

    // F5(iii): 16x16 static drape strain <= 5%
    let drape16 = ClothMeshSpec {
        cols: 16,
        rows: 16,
        spacing_m: 0.05,
        origin: [0.0, 2.0, 0.0],
        pinned_indices: (0..16).collect(),
        ..Default::default()
    };
    let drape_res = simulate_cloth_mesh(&drape16, &[], None, 2.0, 30.0).expect("drape");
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
    println!("F5_III_STRAIN={:.3}%", max_strain * 100.0);
    assert!(max_strain <= 0.05, "F5(iii) strain {max_strain} > 5%");

    // F5(iv): Self-collision fold measurement (reported without threshold)
    let mut fold_spec = ClothMeshSpec {
        cols: 10,
        rows: 10,
        spacing_m: 0.05,
        origin: [0.0, 1.0, 0.0],
        pinned_indices: vec![0, 9, 90, 99],
        enable_self_collision: true,
        self_collision_radius: 0.02,
        wind_accel: [0.0, 0.0, 3.0],
        ..Default::default()
    };
    fold_spec.xpbd_compliance = Some(0.0002);
    let fold_res = simulate_cloth_mesh(&fold_spec, &[], Some(0.0), 1.0, 30.0).expect("fold");
    let f_pts = &fold_res.frames.last().unwrap().vertices;
    let mut close_pairs = 0usize;
    for i in 0..f_pts.len() {
        for j in (i + 1)..f_pts.len() {
            let d = Vec3::from(f_pts[i]).distance(Vec3::from(f_pts[j]));
            if d < fold_spec.self_collision_radius * 0.5 {
                close_pairs += 1;
            }
        }
    }
    println!("F5_IV_SELF_COLLISION_CLOSE_PAIRS={}", close_pairs);
}

#[test]
fn f9_verlet_data_presets_match_f1c_golden_hashes() {
    let mut pts_scarf = Vec::new();
    let mut pts_cape = Vec::new();
    for &t in &[0.0f32, 0.5, 1.0, 2.0] {
        for p in evaluate_verlet_chain(t, 24.0, VerletChainParams::hero_scarf(1.0), |tau| {
            (
                Vec3::new((tau * 2.0).sin() * 0.2, 1.4, tau * 0.5),
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::X,
            )
        }) {
            pts_scarf.extend_from_slice(&[p.x, p.y, p.z]);
        }
        for p in evaluate_verlet_chain(t, 24.0, VerletChainParams::hero_cape(1.0), |tau| {
            (
                Vec3::new((tau * 2.0).sin() * 0.2, 1.4, tau * 0.5),
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::X,
            )
        }) {
            pts_cape.extend_from_slice(&[p.x, p.y, p.z]);
        }
    }
    assert_eq!(hash_f32_slice(&pts_scarf), 0x1d640caca6ccb0b9);
    assert_eq!(hash_f32_slice(&pts_cape), 0x22681b2ac9bbad2c);
}
