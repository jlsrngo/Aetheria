use aetheria_render::camera::Camera3D;
use aetheria_render::mesh::box_mesh;
use aetheria_render::particle_3d::{
    available_emitter_ids, build_billboard_mesh, evaluate_emitter_particles, load_emitter_preset,
    EmitterSourceShape, EmitterSpecV1, GRAVITY_Y,
};
use aetheria_render::renderer::{DrawItem, DrawKind, RigRenderer};
use glam::{Mat4, Vec3, Vec4};
use std::time::Instant;

#[test]
fn f6_closed_form_order_invariance_drag_accuracy_budget_and_presets() {
    // F6(vi): All 5 data presets load cleanly
    let ids = available_emitter_ids();
    assert!(
        ids.len() >= 5,
        "expected >= 5 emitter presets, got {:?}",
        ids
    );
    for id in [
        "footstep_dust",
        "impact_spark",
        "anime_rain",
        "sakura_petal",
        "stylized_puff",
    ] {
        let p = load_emitter_preset(id).expect(id);
        assert_eq!(p.schema, "aetheria.emitter/v1");
    }

    // F6(vii): Unknown emitter -> [PERIKSA] + didYouMean, seed determinism
    let err = load_emitter_preset("footstep_dst").unwrap_err();
    assert!(
        err.contains("[PERIKSA]") && err.contains("footstep_dust"),
        "expected didYouMean footstep_dust, got {err}"
    );
    let dust = load_emitter_preset("footstep_dust").unwrap();
    let s_a1 = evaluate_emitter_particles(dust, Vec3::ZERO, 0.25, 1.0, 1.0, Some(77)).unwrap();
    let s_a2 = evaluate_emitter_particles(dust, Vec3::ZERO, 0.25, 1.0, 1.0, Some(77)).unwrap();
    let s_b = evaluate_emitter_particles(dust, Vec3::ZERO, 0.25, 1.0, 1.0, Some(88)).unwrap();
    assert_eq!(s_a1, s_a2, "same seed must be identical");
    assert_ne!(s_a1, s_b, "different seed must differ");

    // F6(i): Random-order t == sequential t
    let rain = load_emitter_preset("anime_rain").unwrap();
    let seq: Vec<_> = [0.1f32, 0.3, 0.5, 0.8]
        .iter()
        .map(|&t| {
            evaluate_emitter_particles(rain, Vec3::new(0.0, 3.0, 0.0), t, 1.5, 1.0, None).unwrap()
        })
        .collect();
    let rand_order = [0.8f32, 0.1, 0.5, 0.3];
    for (ri, &t) in rand_order.iter().enumerate() {
        let got =
            evaluate_emitter_particles(rain, Vec3::new(0.0, 3.0, 0.0), t, 1.5, 1.0, None).unwrap();
        let seq_idx = match ri {
            0 => 3,
            1 => 0,
            2 => 2,
            _ => 1,
        };
        assert_eq!(got, seq[seq_idx], "F6(i) order-invariance failed at t={t}");
    }

    // F6(ii): Closed-form without drag (<= 1e-4 m) and with drag (<= 1e-3 m)
    let make_analytic_emitter = |drag: f32| EmitterSpecV1 {
        schema: "aetheria.emitter/v1".to_string(),
        id: "analytic".to_string(),
        source_shape: EmitterSourceShape::Point,
        rate_hz: 0.0,
        burst_count: 1,
        lifetime_range_sec: [2.0, 2.0],
        speed_range_m_s: [4.0, 4.0],
        cone_angle_deg: 0.0,
        direction: [1.0, 0.0, 0.0],
        gravity_scale: 1.0,
        drag,
        size_curve: vec![0.05],
        color_ramp: vec![[1.0, 1.0, 1.0, 1.0]],
        sprite_kind: "dot".to_string(),
        default_seed: 1,
    };
    let t = 0.65f32;
    let p0 = Vec3::new(1.0, 2.0, -0.5);
    let v0 = Vec3::new(4.0, 0.0, 0.0);
    let acc = Vec3::new(0.0, GRAVITY_Y, 0.0);

    let no_drag = make_analytic_emitter(0.0);
    let got_nd = evaluate_emitter_particles(&no_drag, p0, t, 2.0, 1.0, None).unwrap()[0].world_pos;
    let exp_nd = p0 + v0 * t + acc * (0.5 * t * t);
    let err_nd = got_nd.distance(exp_nd);
    println!("F6_II_NO_DRAG err={:.7}m (<= 1e-4m)", err_nd);
    assert!(err_nd <= 1e-4);

    let k = 2.0f32;
    let with_drag = make_analytic_emitter(k);
    let got_d = evaluate_emitter_particles(&with_drag, p0, t, 2.0, 1.0, None).unwrap()[0].world_pos;
    let v_inf = acc / k;
    let exp_d = p0 + v_inf * t + ((v0 - v_inf) / k) * (1.0 - (-k * t).exp());
    let err_d = got_d.distance(exp_d);
    println!("F6_II_WITH_DRAG err={:.7}m (<= 1e-3m)", err_d);
    assert!(err_d <= 1e-3);

    // F6(v): Budget > 4096 -> [PERIKSA]
    let err_budget =
        evaluate_emitter_particles(rain, Vec3::ZERO, 0.5, 30.0, 1.0, None).unwrap_err();
    assert!(
        err_budget.contains("[PERIKSA]"),
        "expected [PERIKSA], got {err_budget}"
    );
}

#[test]
fn f6_orbit_projection_occlusion_and_2000_particle_perf_on_owner_gpu() {
    let mut renderer = RigRenderer::new().expect("renderer");
    let single_particle_spec = EmitterSpecV1 {
        schema: "aetheria.emitter/v1".to_string(),
        id: "orbit_dot".to_string(),
        source_shape: EmitterSourceShape::Point,
        rate_hz: 0.0,
        burst_count: 1,
        lifetime_range_sec: [2.0, 2.0],
        speed_range_m_s: [0.0, 0.0],
        cone_angle_deg: 0.0,
        direction: [0.0, 1.0, 0.0],
        gravity_scale: 0.0,
        drag: 0.0,
        size_curve: vec![0.04],
        color_ramp: vec![[1.0, 0.2, 0.2, 1.0]],
        sprite_kind: "dot".to_string(),
        default_seed: 1,
    };

    let p_world = Vec3::new(0.25, 0.90, -0.15);
    let samples =
        evaluate_emitter_particles(&single_particle_spec, p_world, 0.2, 2.0, 1.0, None).unwrap();

    // F6(iii): Orbit 0..360 deg step 45 deg at 1280x720 -> projected pixel <= 1 px
    let w = 1280u32;
    let h = 720u32;
    let aspect = w as f32 / h as f32;
    for step in 0..8 {
        let deg = step as f32 * 45.0;
        let rad = deg.to_radians();
        let cam = Camera3D {
            eye: Vec3::new(3.2 * rad.sin(), 1.2, 3.2 * rad.cos()),
            target: Vec3::new(0.0, 0.9, 0.0),
            up: Vec3::Y,
            fov_deg: 40.0,
            near: 0.05,
            far: 50.0,
            ..Default::default()
        };
        let mesh = build_billboard_mesh(&samples, &cam);
        renderer.upload_mesh(7000 + step as u64, &mesh);
        let item = DrawItem {
            mesh_key: 7000 + step as u64,
            model: Mat4::IDENTITY,
            base_color: [1.0, 0.1, 0.1, 1.0],
            shadow_color: [1.0, 0.1, 0.1, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let rgba = renderer
            .render_frame_rgba(w, h, [0.0, 0.0, 0.0, 1.0], Vec3::Y, &cam, &[item])
            .expect("render orbit");

        // CPU projection
        let view = Mat4::look_at_rh(cam.eye, cam.target, cam.up);
        let proj = Mat4::perspective_rh(cam.fov_deg.to_radians(), aspect, cam.near, cam.far);
        let clip = proj * view * Vec4::new(p_world.x, p_world.y, p_world.z, 1.0);
        let ndc = clip.truncate() / clip.w;
        let cpu_px_x = (ndc.x * 0.5 + 0.5) * w as f32;
        let cpu_px_y = (1.0 - (ndc.y * 0.5 + 0.5)) * h as f32;

        // Measured centroid of non-black pixels
        let (mut sum_x, mut sum_y, mut cnt) = (0.0f64, 0.0f64, 0usize);
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                if rgba[idx] > 40 || rgba[idx + 1] > 40 || rgba[idx + 2] > 40 {
                    sum_x += x as f64 + 0.5;
                    sum_y += y as f64 + 0.5;
                    cnt += 1;
                }
            }
        }
        assert!(cnt > 0, "F6(iii) particle invisible at deg={deg}");
        let gpu_px_x = (sum_x / cnt as f64) as f32;
        let gpu_px_y = (sum_y / cnt as f64) as f32;
        let px_err = ((gpu_px_x - cpu_px_x).powi(2) + (gpu_px_y - cpu_px_y).powi(2)).sqrt();
        println!("F6_III_ORBIT_{:03}deg px_err={:.3}px", deg as i32, px_err);
        assert!(px_err <= 1.0, "F6(iii) px_err {px_err} > 1.0px at {deg}deg");
    }

    // F6(iv): Particle behind opaque prop is completely occluded (pixel diff == 0)
    let cam_occ = Camera3D {
        eye: Vec3::new(0.0, 1.0, 3.0),
        target: Vec3::new(0.0, 1.0, 0.0),
        up: Vec3::Y,
        fov_deg: 40.0,
        ..Default::default()
    };
    let blocker = box_mesh([0.8, 0.8, 0.2]);
    renderer.upload_mesh(7100, &blocker);
    let blocker_item = DrawItem {
        mesh_key: 7100,
        model: Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        base_color: [0.2, 0.3, 0.7, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let hidden_samples = evaluate_emitter_particles(
        &single_particle_spec,
        Vec3::new(0.0, 1.0, -1.0),
        0.1,
        2.0,
        1.0,
        None,
    )
    .unwrap();
    let hidden_mesh = build_billboard_mesh(&hidden_samples, &cam_occ);
    renderer.upload_mesh(7101, &hidden_mesh);
    let hidden_item = DrawItem {
        mesh_key: 7101,
        model: Mat4::IDENTITY,
        base_color: [1.0, 0.1, 0.1, 1.0],
        kind: DrawKind::Toon,
        ..Default::default()
    };
    let img_without = renderer
        .render_frame_rgba(
            320,
            240,
            [0.05, 0.05, 0.06, 1.0],
            Vec3::Y,
            &cam_occ,
            &[blocker_item.clone()],
        )
        .unwrap();
    let img_with = renderer
        .render_frame_rgba(
            320,
            240,
            [0.05, 0.05, 0.06, 1.0],
            Vec3::Y,
            &cam_occ,
            &[blocker_item, hidden_item],
        )
        .unwrap();
    assert_eq!(
        img_without, img_with,
        "F6(iv) occluded particle must have 0 pixel diff"
    );
    println!("F6_IV_OCCLUDED_PIXEL_DIFF=0");

    // F6(v): 2000 particles render timing report
    let mut spec_2000 = single_particle_spec;
    spec_2000.burst_count = 2000;
    spec_2000.source_shape = EmitterSourceShape::Box {
        half_extents_m: [1.5, 1.0, 1.5],
    };
    let s2000 =
        evaluate_emitter_particles(&spec_2000, Vec3::new(0.0, 1.0, 0.0), 0.2, 2.0, 1.0, None)
            .unwrap();
    assert_eq!(s2000.len(), 2000);
    let mut ms_list = Vec::new();
    for f in 0..8u64 {
        let t0 = Instant::now();
        let m2000 = build_billboard_mesh(&s2000, &cam_occ);
        renderer.upload_mesh(7200 + f, &m2000);
        let di = DrawItem {
            mesh_key: 7200 + f,
            model: Mat4::IDENTITY,
            base_color: [0.95, 0.85, 0.55, 1.0],
            kind: DrawKind::Toon,
            ..Default::default()
        };
        let _ = renderer
            .render_frame_rgba(1280, 720, [0.05, 0.05, 0.06, 1.0], Vec3::Y, &cam_occ, &[di])
            .unwrap();
        ms_list.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let mean_ms = ms_list.iter().sum::<f64>() / ms_list.len() as f64;
    println!("F6_V_2000_PARTICLES_1280X720 mean_ms={:.2}", mean_ms);
}
