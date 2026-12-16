//! K-MOT2/K-MOT11/K-MOT12 scene wiring: AnimData + drivers + material
//! F-Curves evaluated through `UnifiedScene::evaluate_at`.

use scene_core::unified_scene::UnifiedScene;

fn lin(t: f32, v: f32) -> motion::ScalarKeyframe {
    let mut k = motion::ScalarKeyframe::new(t, v);
    k.interpolation = Some(motion::InterpMode::Linear);
    k
}

#[test]
fn kmot_scene_anim_data_drives_material_and_material_fcurve_cycles() {
    let mut scene = UnifiedScene::from_forma_script("anim_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    assert!(scene.entities.contains_key("a"), "entities: {:?}", scene.entities.keys().collect::<Vec<_>>());

    // Material F-Curve with Cycles modifier: metallic 0 -> 1 over [0,1],
    // repeating; at t=1.5 the wrapped value is 0.5 (legacy linear would hold 1).
    let spec = motion::FcurveSpec {
        modifiers: vec![motion::FcurveModifierEntry::new(motion::FcurveModifier::Cycles {
            before: -1,
            after: -1,
            mode: motion::CycleRepeatMode::Absolute,
            before_mode: None,
            after_mode: None,
        })],
        ..Default::default()
    };
    scene
        .add_material_fcurve("a", "metallic", vec![lin(0.0, 0.0), lin(1.0, 1.0)], spec)
        .unwrap();
    let frame = scene.evaluate_at(1.5).unwrap();
    let metallic = frame.parts["a"].metallic;
    assert!((metallic - 0.5).abs() < 1e-4, "metallic at wrapped t=1.5: {metallic}");

    // AnimData: active action channel legL 0->10 over [0,2]; driver writes
    // roughness = legL * 0.05 (0.25 at t=1).
    let mut walk = motion::ActionClip::new("walk", "Walk", 30.0, (0.0, 60.0));
    walk.set_channel("", "legL", vec![lin(0.0, 0.0), lin(2.0, 10.0)]).unwrap();
    scene.register_action(walk).unwrap();
    let mut anim = motion::AnimData {
        active_action: Some("walk".into()),
        ..Default::default()
    };
    anim.drivers.push(motion::SceneDriverSpec {
        target: "mat:a/roughness".into(),
        kind: motion::DriverKind::Scripted { expression: "legL * 0.05".into() },
        variables: vec![motion::DriverVarBinding {
            name: "legL".into(),
            source: motion::DriverVarSource::Property("legL".into()),
        }],
        rest_value: 0.55,
        influence: 1.0,
    });
    scene.set_entity_anim_data("a", anim).unwrap();

    let frame1 = scene.evaluate_at(1.0).unwrap();
    let roughness = frame1.parts["a"].roughness;
    assert!((roughness - 0.25).abs() < 1e-4, "driver roughness at t=1: {roughness}");

    // Subframe evaluation (K-MOT12 shutter sampling): fractional t works and
    // tracks the driver curve (legL=6.25 at t=1.25 -> roughness 0.3125).
    let frame_sub = scene.evaluate_at(1.25).unwrap();
    assert!((frame_sub.parts["a"].roughness - 0.3125).abs() < 1e-3, "subframe roughness={}", frame_sub.parts["a"].roughness);

    // Camera F-Curve + camera/light driver targets land in frame params.
    scene
        .add_camera_fcurve("cam", "fov", vec![lin(0.0, 30.0), lin(2.0, 50.0)], motion::FcurveSpec::default())
        .unwrap();
    let mut anim2 = motion::AnimData::default();
    anim2.drivers.push(motion::SceneDriverSpec {
        target: "light:key/intensity".into(),
        kind: motion::DriverKind::Scripted { expression: "t * 2".into() },
        variables: vec![motion::DriverVarBinding {
            name: "t".into(),
            source: motion::DriverVarSource::Time,
        }],
        rest_value: 0.0,
        influence: 1.0,
    });
    scene.set_entity_anim_data("a", anim2).unwrap();
    let frame_cam = scene.evaluate_at(1.0).unwrap();
    assert!((frame_cam.camera_params["camera:cam/fov"] - 40.0).abs() < 1e-4, "cam={:?}", frame_cam.camera_params);
    assert!((frame_cam.light_params["light:key/intensity"] - 2.0).abs() < 1e-9, "light={:?}", frame_cam.light_params);

    // K-REN22 view layers: holdout excludes from evaluated parts.
    let mut layer = scene_core::unified_scene::ViewLayerSpec::default();
    layer.name = "char_only".into();
    layer.holdout_entities = vec!["a".into()];
    scene.set_view_layers(vec![layer]).unwrap();
    scene.set_active_view_layer(Some("char_only")).unwrap();
    let held = scene.evaluate_at(0.0).unwrap();
    assert!(!held.parts.contains_key("a"), "holdout entity must not produce a part: {:?}", held.parts.keys().collect::<Vec<_>>());
    assert!(scene.set_active_view_layer(Some("nope")).is_err());

    // use_for_rendering=false empties the frame parts entirely.
    let mut off_layer = scene_core::unified_scene::ViewLayerSpec::default();
    off_layer.name = "off".into();
    off_layer.use_for_rendering = false;
    off_layer.samples_override = Some(64);
    scene.set_view_layers(vec![off_layer]).unwrap();
    scene.set_active_view_layer(Some("off")).unwrap();
    assert_eq!(scene.active_view_layer_spec().unwrap().samples_override, Some(64));
    let empty = scene.evaluate_at(0.0).unwrap();
    assert!(empty.parts.is_empty(), "disabled layer must produce no parts");

    // Unknown entities / dangling actions are [CHECK] errors.
    assert!(scene.set_entity_anim_data("nope", motion::AnimData::default()).is_err());
    let mut dangling = motion::AnimData::default();
    dangling.active_action = Some("ghost".into());
    assert!(scene.set_entity_anim_data("a", dangling).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_mat6_unified_scene_paint_stroke_wiring() {
    let mut scene = UnifiedScene::from_forma_script("paint_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    let stamp = material::BrushStamp {
        color: [1.0, 0.0, 0.0],
        radius: 0.35,
        hardness: 0.5,
        opacity: 1.0,
        ..Default::default()
    };
    let changed = scene
        .paint_stroke_3d(
            "a",
            &[(glam::Vec3::new(0.0, 0.0, 1.0), glam::Vec3::Z)],
            &stamp,
            &material::StrokeConfig::default(),
            &material::Symmetry::default(),
        )
        .expect("3D paint stroke on box top");
    assert!(changed > 0, "stroke must change texels, got {changed}");
    assert!(scene.paint_dirty("a"), "session must be dirty after stroke");
    let session = scene.paint_session("a").expect("paint session exists");
    let reddish = session
        .canvas
        .albedo_linear
        .iter()
        .filter(|c| c[0] > 0.7 && c[1] < 0.3)
        .count();
    assert!(reddish > 10, "red stroke must land on canvas texels, got {reddish}");

    // Unknown entity is a [CHECK] error.
    assert!(scene
        .paint_stroke_3d(
            "nope",
            &[(glam::Vec3::ZERO, glam::Vec3::Z)],
            &stamp,
            &material::StrokeConfig::default(),
            &material::Symmetry::default(),
        )
        .unwrap_err()
        .contains("[CHECK]"));
}

#[test]
fn kmot_mat17_shader_param_animation_any_socket() {
    let mut scene = UnifiedScene::from_forma_script("shader_anim", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    // Inline material graph with a scalar param (neon) and a vec3 param (glow).
    let graph: material::MaterialGraph = serde_json::from_str(
        r#"{
          "version": 1,
          "params": { "neon": 0.0, "glow": [0.1, 0.2, 0.3] },
          "nodes": {
            "p_neon": { "op": "param", "name": "neon" },
            "p_glow": { "op": "param", "name": "glow" },
            "c": { "op": "const", "value": 0.5 }
          },
          "outputs": { "base_color": "p_glow", "roughness": "c", "metallic": "p_neon", "height": "c", "ao": "c" }
        }"#,
    )
    .expect("parse graph");
    let mut sys = material::lang::MaterialSystem::new();
    sys.materials.insert("mat_a".into(), material::MaterialRef::Inline(graph));
    scene.material_system = Some(sys);
    scene.entities.get_mut("a").unwrap().material_id = Some("mat_a".into());

    // Animate arbitrary sockets: neon scalar + glow green component.
    scene
        .add_material_fcurve("a", "neon", vec![lin(0.0, 0.0), lin(2.0, 1.0)], motion::FcurveSpec::default())
        .unwrap();
    scene
        .add_material_fcurve("a", "glow_g", vec![lin(0.0, 0.2), lin(2.0, 0.9)], motion::FcurveSpec::default())
        .unwrap();

    // Frame resolution carries any-name params (not just the legacy six).
    let frame = scene.evaluate_at(1.0).unwrap();
    let part = &frame.parts["a"];
    assert!(
        (part.shader_params["neon"] - 0.5).abs() < 1e-4,
        "neon at t=1 must be 0.5: {:?}",
        part.shader_params
    );
    assert!(
        (part.shader_params["glow_g"] - 0.55).abs() < 1e-4,
        "glow_g at t=1 must be 0.55: {:?}",
        part.shader_params
    );

    // Applying at t=2 writes graph params (vec3 component compose) + recompiles.
    let applied = scene.apply_shader_params_at("a", 2.0).unwrap();
    assert_eq!(applied, 2, "neon + glow must both apply");
    let sys = scene.material_system.as_ref().unwrap();
    match &sys.materials["mat_a"] {
        material::MaterialRef::Inline(g) => {
            assert_eq!(g.params["neon"], material::ParamValue::Scalar(1.0));
            assert_eq!(g.params["glow"], material::ParamValue::Vec3([0.1, 0.9, 0.3]));
        }
        material::MaterialRef::Preset { .. } => panic!("expected inline graph"),
    }
    assert!(sys.compiled.contains_key("mat_a"), "inline graph must recompile");
    // Recompiled graph now bakes neon=1 into metallic.
    let compiled = &sys.compiled["mat_a"];
    let out = compiled.evaluate(&material::SurfaceSample::default());
    assert!((out.metallic - 1.0).abs() < 1e-6, "recompiled metallic: {}", out.metallic);

    // Unknown entity / missing material are [CHECK] errors.
    assert!(scene.apply_shader_params_at("nope", 0.0).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_sim8_rigid_body_attach_step_and_bake() {
    let mut scene = UnifiedScene::from_forma_script("rigid_test", Some("a = box(1, 1, 1)"))
        .expect("scene from forma script");
    let body_id = scene
        .attach_rigid_body_entity(
            "a",
            scene_core::unified_scene::RigidBodyKind::Active,
            scene_core::unified_scene::RigidShapeKind::Box,
            2.0,
            0.5,
            0.1,
        )
        .expect("attach rigid body");
    assert!(scene.jolt_world.is_some());
    assert!(scene.jolt_world.as_ref().unwrap().body(body_id).is_some());
    // Step a few frames: body falls under gravity from its attach height.
    let start_y = scene.jolt_world.as_ref().unwrap().body(body_id).unwrap().position.y;
    for _ in 0..30 {
        scene.step_rigid_bodies(1.0 / 60.0).unwrap();
    }
    let end_y = scene.jolt_world.as_ref().unwrap().body(body_id).unwrap().position.y;
    assert!(end_y < start_y, "active rigid body must fall ({start_y} -> {end_y})");
    // Bake to keyframes registers an action clip.
    let clip_id = scene.bake_rigid_body_to_keyframes("a", 30, 30.0).expect("bake rigid");
    assert!(scene.action_registry.contains_key(&clip_id), "baked clip registered");
    // Evaluated part follows the rigid delta without NaNs.
    let frame = scene.evaluate_at(0.5).unwrap();
    let part = &frame.parts["a"];
    assert!(part.mesh_data.vertices.iter().all(|v| v.pos.iter().all(|c| c.is_finite())));
    // Unknown entity is a [CHECK] error.
    assert!(scene
        .attach_rigid_body_entity(
            "nope",
            scene_core::unified_scene::RigidBodyKind::Active,
            scene_core::unified_scene::RigidShapeKind::Box,
            1.0,
            0.5,
            0.0,
        )
        .unwrap_err()
        .contains("[CHECK]"));
}

#[test]
fn kmot_sim9_scene_fracture_glue_holds_together() {
    let mut scene = UnifiedScene::from_forma_script("fracture_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    // Two sites along Forma X: box splits into left/right halves.
    let ids = scene
        .fracture_entity_rigid("a", &[[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0]], Some(3), 1e6, 1.0)
        .expect("fracture entity");
    assert_eq!(ids.len(), 2, "two fragments expected");
    assert!(scene.jolt_world.as_ref().unwrap().constraints.len() >= 1, "glue constraint created");
    let world = scene.jolt_world.as_ref().unwrap();
    let d0 = world.body(ids[0]).unwrap().position.distance(world.body(ids[1]).unwrap().position);
    for _ in 0..60 {
        scene.step_rigid_bodies(1.0 / 60.0).unwrap();
    }
    let world = scene.jolt_world.as_ref().unwrap();
    let d1 = world.body(ids[0]).unwrap().position.distance(world.body(ids[1]).unwrap().position);
    assert!(
        (d1 - d0).abs() < 0.35,
        "glued fragments must stay together under gravity ({d0} -> {d1})"
    );
}

#[test]
fn kmot_sim7_scene_volume_attach_step_adapt() {
    let mut scene = UnifiedScene::from_forma_script("vol_test", Some("a = box(1, 1, 1)"))
        .expect("scene from forma script");
    let cfg = motion::VolumeSimConfig {
        dims: [10, 14, 10],
        bounds_min: [-0.5, 0.0, -0.5],
        bounds_max: [0.5, 1.4, 0.5],
        res_noise: 2,
        ..Default::default()
    };
    scene.attach_volume_sim("smoke", cfg).expect("attach volume");
    assert!(scene.attach_volume_sim("smoke", motion::VolumeSimConfig::default()).unwrap_err().contains("[CHECK]"));
    let emitter = motion::VolumeEmitter {
        center: [0.0, 0.2, 0.0],
        radius: 0.18,
        density_rate: 5.0,
        temperature_target: 2.0,
        fuel_rate: 1.0,
        velocity: [0.0, 0.4, 0.0],
        color: [0.85, 0.25, 0.1],
    };
    for _ in 0..12 {
        scene.step_volume_sim("smoke", 1.0 / 30.0, &[emitter.clone()]).unwrap();
    }
    let (density, temp, color) = scene.sample_volume_sim("smoke", [0.0, 0.2, 0.0]).unwrap();
    assert!(density > 0.05, "volume density at emitter: {density}");
    assert!(temp > 0.05, "volume temperature at emitter: {temp}");
    assert!(color[0] > 0.4, "red smoke color: {color:?}");
    let changed = scene
        .adapt_volume_domain("smoke", [-0.5, 0.0, -0.5], [0.5, 1.4, 0.5], 2.0, 1e-3)
        .unwrap();
    assert!(changed, "adaptive domain must crop around the plume");
    let (d2, _, _) = scene.sample_volume_sim("smoke", [0.0, 0.2, 0.0]).unwrap();
    assert!(d2 > 0.01, "plume remains sampleable after crop: {d2}");
    assert!(scene.step_volume_sim("nope", 0.01, &[]).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_sim4_scene_hair_attach_step_collide() {
    let mut scene = UnifiedScene::from_forma_script("hair_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    let spec = motion::HairEmitterSpec {
        root_count: 32,
        segments: 6,
        length_min: 0.35,
        length_max: 0.35,
        ..Default::default()
    };
    let params = motion::HairSimParams {
        wind: glam::Vec3::new(6.0, 0.0, 0.0),
        ..Default::default()
    };
    let count = scene.attach_hair_system("a", spec, params).expect("attach hair");
    assert!(count >= 32, "hair strands emitted: {count}");
    assert!(scene
        .attach_hair_system("a", motion::HairEmitterSpec::default(), motion::HairSimParams::default())
        .unwrap_err()
        .contains("[CHECK]"));
    let before = scene.hair_strand_points("a").unwrap();
    assert!(before.iter().all(|s| s.len() == 6));
    // Head collider sphere at the box center region (Y-up coords): box
    // center maps near origin; use a big sphere to force push-out.
    let collider = motion::SpringBoneCollider { head: glam::Vec3::ZERO, tail: None, radius: 0.8 };
    for step in 0..12 {
        scene
            .step_hair_entity("a", 1.0 / 60.0, step as f32 / 60.0, &[], &[collider])
            .unwrap();
    }
    let after = scene.hair_strand_points("a").unwrap();
    assert!(after.iter().all(|s| s.iter().all(|p| p.iter().all(|c| c.is_finite()))));
    // Non-root points pushed outside the collider sphere.
    for strand in &after {
        for p in &strand[1..] {
            let d = glam::Vec3::from_array(*p).distance(collider.head);
            assert!(d >= 0.79, "hair point inside body collider: d={d} p={p:?}");
        }
    }
    assert_ne!(before, after, "hair must move under dynamics");
    assert!(scene.step_hair_entity("nope", 0.01, 0.0, &[], &[]).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_sim15_scene_geo_node_stack_evaluates() {
    use std::collections::BTreeMap;
    let mut scene = UnifiedScene::from_forma_script("gn_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "ext".to_string(),
        geometry::nodes::GeoNodeKind::ExternalMesh { input_key: "input".to_string() },
    );
    nodes.insert(
        "shift".to_string(),
        geometry::nodes::GeoNodeKind::Transform {
            input: "ext".to_string(),
            translate: [1.0, 0.0, 0.0],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
        },
    );
    let graph = geometry::nodes::GeometryNodeGraph {
        nodes,
        output_node: "shift".to_string(),
    };
    let n = scene.attach_geometry_node_graph("a", graph).expect("attach graph");
    assert_eq!(n, 1);
    assert_eq!(scene.geo_node_graph_count("a"), 1);
    // Direct stack evaluation translates the base by +1 in x.
    let base = scene.session.get_poly_part(&scene.entities["a"].forma_part).unwrap().clone();
    let out = scene.evaluate_geo_node_stack("a", &base, 0.0).unwrap();
    let base_min_x = base.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    let out_min_x = out.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    assert!((out_min_x - base_min_x - 1.0).abs() < 1e-9, "graph translate: {base_min_x} -> {out_min_x}");
    // evaluate_at integrates the stack (part verts shifted, finite).
    let frame = scene.evaluate_at(0.0).unwrap();
    let part = &frame.parts["a"];
    assert!(part.mesh_data.vertices.iter().all(|v| v.pos.iter().all(|c| c.is_finite())));
    let xs: Vec<f32> = part.mesh_data.vertices.iter().map(|v| v.pos[0]).collect();
    // Unshifted box spans x in [-1, 1]; the +1 graph translate moves it to [0, 2].
    assert!(xs.iter().cloned().fold(f32::INFINITY, f32::min) > -0.5, "evaluated part shifted +x: {xs:?}");
    // Missing output node / unknown entity are [CHECK] errors.
    assert!(scene
        .attach_geometry_node_graph(
            "a",
            geometry::nodes::GeometryNodeGraph {
                nodes: BTreeMap::new(),
                output_node: "missing".to_string(),
            },
        )
        .unwrap_err()
        .contains("[CHECK]"));
    assert_eq!(scene.clear_geometry_node_graphs("a").unwrap(), 1);
    assert_eq!(scene.geo_node_graph_count("a"), 0);
}

#[test]
fn kmot_sim21_scene_volume_converts_to_render_boxes_and_marches() {
    let mut scene = UnifiedScene::from_forma_script("vol21_test", Some("a = box(1, 1, 1)"))
        .expect("scene from forma script");
    let cfg = motion::VolumeSimConfig {
        dims: [10, 14, 10],
        bounds_min: [-0.5, 0.0, -0.5],
        bounds_max: [0.5, 1.4, 0.5],
        ..Default::default()
    };
    scene.attach_volume_sim("smoke", cfg).expect("attach volume");
    let emitter = motion::VolumeEmitter {
        center: [0.0, 0.2, 0.0],
        radius: 0.18,
        density_rate: 6.0,
        temperature_target: 2.5,
        fuel_rate: 1.5,
        velocity: [0.0, 0.4, 0.0],
        color: [0.9, 0.2, 0.05],
    };
    for _ in 0..14 {
        scene.step_volume_sim("smoke", 1.0 / 30.0, &[emitter.clone()]).unwrap();
    }
    let boxes = scene.volume_grid_boxes();
    assert_eq!(boxes.len(), 1);
    let b = &boxes[0];
    assert_eq!(b.dims, [10, 14, 10]);
    assert_eq!(b.color.len(), 10 * 14 * 10, "RGB smoke color preserved");
    // Ray through the plume attenuates and picks up warm emission.
    let (tr, rad) = render_cpu::cpu::volume::raymarch_volume_grids(
        &boxes,
        &[],
        render_cpu::ir::Vec3::ZERO,
        render_cpu::ir::Vec3::new(0.0, 0.35, -0.5),
        render_cpu::ir::Vec3::new(0.0, 0.0, 1.0),
        10.0,
        0.0,
    );
    assert!(tr < 0.99, "plume must attenuate the ray: tr={tr}");
    assert!(rad.x > 0.0 && rad.is_finite(), "plume radiance finite: {rad:?}");
    // Shadow transmittance agrees (<= 1, and < 1 through the plume).
    let shadow = render_cpu::cpu::volume::shadow_transmittance_volume_grids(
        &boxes,
        render_cpu::ir::Vec3::new(0.0, 0.35, -0.5),
        render_cpu::ir::Vec3::new(0.0, 0.0, 1.0),
        10.0,
    );
    assert!(shadow < 1.0 && shadow >= 0.0, "shadow transmittance {shadow}");
}

#[test]
fn kmot_sim20_cloth_point_cache_scrub_is_deterministic() {
    let mut scene = UnifiedScene::from_forma_script("cache_test", Some("a = box(2, 2, 2)"))
        .expect("scene from forma script");
    scene.attach_cloth_entity("a", "head", 0.3).expect("attach cloth");
    let baked = scene.bake_cloth_point_cache("a", 0, 29, 30.0).expect("bake cloth cache");
    assert_eq!(baked, 30);
    let fwd = scene.sample_cloth_cache("a", 0.5).expect("cache covers t=0.5");
    assert!(!fwd.is_empty());
    // Scrub backward then forward again: identical sample (cache, not re-sim).
    let _ = scene.evaluate_at(0.1).unwrap();
    let again = scene.sample_cloth_cache("a", 0.5).expect("cache still covers");
    assert_eq!(fwd, again, "point cache scrub must be bit-identical");
    // Invalidate from frame 15 (t=0.5) drops the tail.
    scene.invalidate_point_cache_from("a", 15).unwrap();
    assert!(scene.sample_cloth_cache("a", 0.9).is_none(), "invalidated tail must not sample");
    assert!(scene.sample_cloth_cache("a", 0.1).is_some(), "head of cache remains");
}

#[test]
fn mot_eval_consumes_softbody_particles_hair_volume_and_scrubs_rigid() {
    let mut scene = UnifiedScene::from_forma_script(
        "mot02_test",
        Some("soft = box(1, 1, 1)\nrigid = box(1, 1, 1)"),
    )
    .expect("scene");

    // 1. SoftBody deform + SoftBodyPositions in EvaluatedSceneFrame
    let rest_frame = scene.evaluate_at(0.0).expect("rest eval");
    let rest_verts: Vec<[f32; 3]> = rest_frame.parts["soft"]
        .mesh_data
        .vertices
        .iter()
        .map(|v| v.pos)
        .collect();
    scene
        .attach_softbody_entity("soft", motion::SoftBodyConfig::default(), vec![])
        .expect("attach softbody");
    for _ in 0..8 {
        scene
            .step_softbody_entity("soft", 1.0 / 30.0, None, &[], &[], Some(-10.0))
            .unwrap();
    }

    // 2. ParticleSystem
    let ids = motion::available_emitter_ids();
    let spec = motion::load_emitter_preset("spark_burst")
        .or_else(|_| motion::load_emitter_preset(ids.first().map(String::as_str).unwrap_or("rain")))
        .expect("emitter preset");
    scene
        .attach_particle_system(
            "soft",
            &spec,
            glam::Vec3::new(0.0, 1.0, 0.0),
            12,
            motion::ParticleSimConfig::default(),
        )
        .expect("attach particles");
    scene
        .step_particle_system("soft", 1.0 / 30.0, &[], &[], Some(0.0), &[])
        .unwrap();

    // 3. HairSystem
    scene
        .attach_hair_system(
            "soft",
            motion::HairEmitterSpec {
                root_count: 8,
                segments: 4,
                ..Default::default()
            },
            motion::HairSimParams::default(),
        )
        .expect("attach hair");

    // 4. VolumeGrid
    let vcfg = motion::VolumeSimConfig {
        dims: [6, 6, 6],
        bounds_min: [-0.5, 0.0, -0.5],
        bounds_max: [0.5, 1.0, 0.5],
        ..Default::default()
    };
    scene.attach_volume_sim("smoke", vcfg).expect("attach volume");
    scene
        .step_volume_sim(
            "smoke",
            1.0 / 30.0,
            &[motion::VolumeEmitter {
                center: [0.0, 0.3, 0.0],
                radius: 0.25,
                density_rate: 4.0,
                temperature_target: 1.5,
                fuel_rate: 0.5,
                velocity: [0.0, 0.2, 0.0],
                color: [1.0, 0.5, 0.2],
            }],
        )
        .unwrap();

    // 5. RigidBody with large 12fps steps + backward scrub verification
    scene.enable_jolt_ground_physics(-5.0);
    let body_id = scene
        .attach_rigid_body_entity(
            "rigid",
            scene_core::unified_scene::RigidBodyKind::Active,
            scene_core::unified_scene::RigidShapeKind::Box,
            1.0,
            0.4,
            0.1,
        )
        .expect("attach rigid");
    let rest_y = scene.jolt_world.as_ref().unwrap().body(body_id).unwrap().position.y;
    for _ in 0..3 {
        scene.step_rigid_bodies(1.0 / 12.0).unwrap();
    }
    let end_y = scene.jolt_world.as_ref().unwrap().body(body_id).unwrap().position.y;
    assert!(end_y < rest_y - 0.2, "12fps Jolt steps must fall full 0.25s: {rest_y} -> {end_y}");

    let frame_t0 = scene.evaluate_at(0.0).expect("scrub back to t=0");
    let frame_end = scene.evaluate_at(0.25).expect("eval at t=0.25");

    // Verify all 4 active sims appear in EvaluatedSceneFrame (`MOT-02`).
    assert!(frame_end.soft_body_positions.contains_key("soft"));
    assert!(!frame_end.particles["soft"].is_empty());
    assert!(frame_end.hair_strands["soft"].len() >= 8);
    assert!(frame_end.volume_grids.contains_key("smoke"));

    // Verify softbody deformation is reflected in evaluated part vertices (moved under gravity).
    let max_soft_disp = rest_verts
        .iter()
        .zip(frame_t0.parts["soft"].mesh_data.vertices.iter())
        .map(|(a, b)| {
            ((b.pos[0] - a[0]).powi(2) + (b.pos[1] - a[1]).powi(2) + (b.pos[2] - a[2]).powi(2)).sqrt()
        })
        .fold(0.0f32, f32::max);
    assert!(
        max_soft_disp > 0.01,
        "SoftBody deformed positions must flow into evaluated mesh (max_disp={max_soft_disp})"
    );

    // Verify backward scrub to t=0 restores rigid body initial rest Y vs t=0.25 fallen Y (`MOT-03`).
    let rigid_avg_y = |f: &scene_core::unified_scene::EvaluatedSceneFrame| -> f32 {
        let verts = &f.parts["rigid"].mesh_data.vertices;
        verts.iter().map(|v| v.pos[1]).sum::<f32>() / verts.len() as f32
    };
    assert!(
        rigid_avg_y(&frame_t0) > rigid_avg_y(&frame_end) + 0.15,
        "Backward scrub to t=0 must restore rest height vs t=0.25: t0={} end={}",
        rigid_avg_y(&frame_t0),
        rigid_avg_y(&frame_end)
    );
}
