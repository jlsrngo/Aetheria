use aetheria_render::physics_intent::{compile_physics_intent_json, validate_intent_json_raw};
use aetheria_render::rigid_body::{
    simulate_physics_scene, validate_physics_scene, CompoundPartSpec, PhysicsBodySpec,
    PhysicsSceneSpec, PhysicsShapeSpec,
};
use aetheria_render::resolve_physics_mesh_refs;
use aetheria_render::schema::PropSpec;
use serde_json::json;

fn build_concave_bowl_trimesh(
    inner_r: f32,
    bottom_y: f32,
    rings: usize,
    segs: usize,
) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    // Open-top hemispherical bowl whose lowest inner point is at (0, bottom_y, 0)
    // and center of curvature is at (0, bottom_y + inner_r, 0).
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let center_y = bottom_y + inner_r;
    vertices.push([0.0, bottom_y, 0.0]);
    for r in 1..=rings {
        let phi = (r as f32 / rings as f32) * (std::f32::consts::FRAC_PI_2 * 0.85);
        let ring_r = inner_r * phi.sin();
        let y = center_y - inner_r * phi.cos();
        for s in 0..segs {
            let theta = (s as f32 / segs as f32) * std::f32::consts::TAU;
            vertices.push([ring_r * theta.cos(), y, ring_r * theta.sin()]);
        }
    }
    // Bottom fan
    for s in 0..segs {
        let next = (s + 1) % segs;
        indices.push([0, 1 + next as u32, 1 + s as u32]);
    }
    // Ring quads
    for r in 1..rings {
        let row0 = 1 + (r - 1) * segs;
        let row1 = 1 + r * segs;
        for s in 0..segs {
            let next = (s + 1) % segs;
            let a = (row0 + s) as u32;
            let b = (row0 + next) as u32;
            let c = (row1 + next) as u32;
            let d = (row1 + s) as u32;
            indices.push([a, b, c]);
            indices.push([a, c, d]);
        }
    }
    (vertices, indices)
}

fn build_stairs_trimesh(steps: usize, step_h: f32, step_d: f32, half_w: f32) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for i in 0..steps {
        let y0 = i as f32 * step_h;
        let y1 = (i + 1) as f32 * step_h;
        let z0 = i as f32 * step_d;
        let z1 = (i + 1) as f32 * step_d;
        let base = vertices.len() as u32;
        // Top tread + front riser
        vertices.extend_from_slice(&[
            [-half_w, y0, z0],
            [half_w, y0, z0],
            [half_w, y1, z0],
            [-half_w, y1, z0],
            [-half_w, y1, z1],
            [half_w, y1, z1],
        ]);
        // Riser
        indices.push([base, base + 1, base + 2]);
        indices.push([base, base + 2, base + 3]);
        // Tread
        indices.push([base + 3, base + 2, base + 5]);
        indices.push([base + 3, base + 5, base + 4]);
    }
    (vertices, indices)
}

#[test]
fn f2_concave_bowl_stairs_ccd_determinism_and_counterexamples() {
    // F2(i): Sphere r=0.10m falls into concave bowl (bottom_y=0.0)
    let (bowl_v, bowl_i) = build_concave_bowl_trimesh(0.6, 0.0, 10, 24);
    let mut bowl = PhysicsBodySpec::fixed_floor("bowl", 0.0);
    bowl.shape = PhysicsShapeSpec::TriMesh {
        vertices: bowl_v,
        indices: bowl_i,
    };
    bowl.restitution = 0.0;
    bowl.friction = 0.8;

    let mut ball = PhysicsBodySpec::sphere("ball", 1.0, 0.10);
    ball.position = [0.12, 0.55, 0.05];
    ball.restitution = 0.0;
    ball.friction = 0.8;
    ball.linear_damping = 0.8;
    ball.angular_damping = 1.5;

    let bowl_scene = PhysicsSceneSpec {
        bodies: vec![bowl, ball],
        ..Default::default()
    };
    let sim1 = simulate_physics_scene(&bowl_scene, 8.0, 30.0).expect("bowl sim1");
    let sim2 = simulate_physics_scene(&bowl_scene, 8.0, 30.0).expect("bowl sim2");
    assert_eq!(
        serde_json::to_vec(&sim1).unwrap(),
        serde_json::to_vec(&sim2).unwrap(),
        "F2(v) bowl sim must be byte-identical"
    );
    let last_ball = &sim1.frames.last().unwrap().bodies["ball"];
    let speed = (last_ball.linear_velocity[0].powi(2)
        + last_ball.linear_velocity[1].powi(2)
        + last_ball.linear_velocity[2].powi(2))
    .sqrt();
    let y_err = (last_ball.position[1] - 0.10).abs();
    println!(
        "F2_I_BOWL center_y={:.5}m err={:.5}m speed={:.6}m/s",
        last_ball.position[1], y_err, speed
    );
    assert!(y_err <= 0.002, "F2(i) bowl height err {y_err} > 2mm");
    assert!(speed < 1e-3, "F2(i) bowl speed {speed} >= 1e-3 m/s");

    // F2(ii): Box 0.3m on 4-step staircase
    let (stair_v, stair_i) = build_stairs_trimesh(4, 0.25, 0.5, 1.0);
    let mut stairs = PhysicsBodySpec::fixed_floor("stairs", 0.0);
    stairs.shape = PhysicsShapeSpec::TriMesh {
        vertices: stair_v,
        indices: stair_i,
    };
    stairs.restitution = 0.0;
    stairs.friction = 0.9;

    let mut crate_b = PhysicsBodySpec::cuboid("crate", 2.0, [0.15, 0.15, 0.15]);
    crate_b.position = [0.0, 1.5, 1.25]; // directly above step 2 (z in [1.0, 1.5], top y=0.75)
    crate_b.restitution = 0.0;
    crate_b.friction = 0.9;
    crate_b.enable_ccd = true;

    let stair_scene = PhysicsSceneSpec {
        bodies: vec![stairs, crate_b],
        ..Default::default()
    };
    let stair_sim = simulate_physics_scene(&stair_scene, 2.5, 30.0).expect("stair sim");
    let min_y = stair_sim
        .frames
        .iter()
        .map(|f| f.bodies["crate"].position[1])
        .fold(f32::INFINITY, f32::min);
    let final_crate = &stair_sim.frames.last().unwrap().bodies["crate"];
    let expected_step_center_y = 0.75 + 0.15;
    let rest_pen = (expected_step_center_y - final_crate.position[1]).max(0.0);
    let peak_impact_pen = (expected_step_center_y - min_y).max(0.0);
    println!(
        "F2_II_STAIRS final_y={:.5}m min_y={:.5}m rest_pen={:.5}m peak_impact_pen={:.5}m",
        final_crate.position[1], min_y, rest_pen, peak_impact_pen
    );
    assert!(rest_pen <= 0.002, "F2(ii) resting stair penetration {rest_pen} > 2mm");
    assert!(min_y > 0.75, "F2(ii) crate passed through step surface (min_y={min_y})");
    assert!(
        (final_crate.position[1] - expected_step_center_y).abs() <= 0.002,
        "F2(ii) crate did not rest on step 2"
    );

    // F2(iii): 100 CCD launches vs 5cm TriMesh wall -> 0 tunnels
    let wall_v = vec![
        [-2.0, 0.0, -0.025],
        [2.0, 0.0, -0.025],
        [2.0, 2.0, -0.025],
        [-2.0, 2.0, -0.025],
        [-2.0, 0.0, 0.025],
        [2.0, 0.0, 0.025],
        [2.0, 2.0, 0.025],
        [-2.0, 2.0, 0.025],
    ];
    let wall_i = vec![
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
    let mut tunnels = 0usize;
    for seed in 0..100u64 {
        let speed = 5.0 + ((seed * 37) % 21) as f32;
        let mut wall = PhysicsBodySpec::fixed_floor("wall", 0.0);
        wall.shape = PhysicsShapeSpec::TriMesh {
            vertices: wall_v.clone(),
            indices: wall_i.clone(),
        };
        let mut proj = PhysicsBodySpec::sphere("proj", 1.0, 0.04);
        proj.position = [0.0, 1.0, -0.5];
        proj.linear_velocity = [0.0, 0.0, speed];
        proj.enable_ccd = true;
        let ccd_scene = PhysicsSceneSpec {
            gravity: [0.0, 0.0, 0.0],
            bodies: vec![wall, proj],
            ..Default::default()
        };
        let s = simulate_physics_scene(&ccd_scene, 0.4, 60.0).expect("ccd");
        let max_z = s
            .frames
            .iter()
            .map(|f| f.bodies["proj"].position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        if max_z > 0.025 {
            tunnels += 1;
        }
    }
    assert_eq!(tunnels, 0, "F2(iii) CCD tunnels = {tunnels}");

    // F2(iv): Counterexamples -> [PERIKSA]
    let mut dyn_tm = PhysicsBodySpec::sphere("dyn_tm", 1.0, 0.2);
    dyn_tm.shape = PhysicsShapeSpec::TriMesh {
        vertices: wall_v.clone(),
        indices: wall_i.clone(),
    };
    let err_dyn = validate_physics_scene(&PhysicsSceneSpec {
        bodies: vec![dyn_tm],
        ..Default::default()
    })
    .unwrap_err();
    assert!(err_dyn.contains("[PERIKSA]"), "expected [PERIKSA], got {err_dyn}");

    let mut degen_tm = PhysicsBodySpec::fixed_floor("degen", 0.0);
    degen_tm.shape = PhysicsShapeSpec::TriMesh {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        indices: vec![[0, 1, 2]], // collinear -> zero area
    };
    let err_degen = validate_physics_scene(&PhysicsSceneSpec {
        bodies: vec![degen_tm],
        ..Default::default()
    })
    .unwrap_err();
    assert!(err_degen.contains("[PERIKSA]"), "expected [PERIKSA], got {err_degen}");

    let mut over_budget = PhysicsBodySpec::fixed_floor("huge", 0.0);
    over_budget.shape = PhysicsShapeSpec::TriMesh {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        indices: vec![[0, 1, 2]; 20_001],
    };
    let err_budget = validate_physics_scene(&PhysicsSceneSpec {
        bodies: vec![over_budget],
        ..Default::default()
    })
    .unwrap_err();
    assert!(err_budget.contains("[PERIKSA]"), "expected [PERIKSA], got {err_budget}");

    // Unknown MeshRef -> [PERIKSA] + didYouMean
    let mut ref_body = PhysicsBodySpec::fixed_floor("ref", 0.0);
    ref_body.shape = PhysicsShapeSpec::MeshRef {
        source: "prop:bwl".to_string(),
    };
    let err_ref = resolve_physics_mesh_refs(
        &PhysicsSceneSpec {
            bodies: vec![ref_body],
            ..Default::default()
        },
        &[PropSpec {
            id: "bowl".to_string(),
            kind: "crate".to_string(),
            ..Default::default()
        }],
        None,
    )
    .unwrap_err();
    assert!(
        err_ref.contains("[PERIKSA]") && err_ref.contains("didYouMean") && err_ref.contains("bowl"),
        "expected didYouMean bowl, got {err_ref}"
    );
}

#[test]
fn f3_compound_l_shape_analytic_and_counterexamples() {
    // L-shaped compound: base bar (1.0 x 0.2 x 0.4, half [0.5, 0.1, 0.2]) at local (0, 0.1, 0)
    // + upright leg (0.2 x 0.6 x 0.4, half [0.1, 0.3, 0.2]) at local (-0.4, 0.5, 0).
    let mut l_body = PhysicsBodySpec::cuboid("l_shape", 2.0, [0.5, 0.1, 0.2]);
    l_body.position = [0.0, 0.6, 0.0];
    l_body.restitution = 0.0;
    l_body.friction = 0.8;
    l_body.shape = PhysicsShapeSpec::Compound {
        parts: vec![
            CompoundPartSpec {
                shape: Box::new(PhysicsShapeSpec::Box {
                    half_extents_m: [0.5, 0.1, 0.2],
                }),
                position: [0.0, 0.0, 0.0],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            },
            CompoundPartSpec {
                shape: Box::new(PhysicsShapeSpec::Box {
                    half_extents_m: [0.1, 0.3, 0.2],
                }),
                position: [-0.4, 0.4, 0.0],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            },
        ],
    };

    let scene = PhysicsSceneSpec {
        bodies: vec![PhysicsBodySpec::fixed_floor("floor", 0.0), l_body],
        ..Default::default()
    };
    let s1 = simulate_physics_scene(&scene, 2.0, 30.0).expect("l_shape 1");
    let s2 = simulate_physics_scene(&scene, 2.0, 30.0).expect("l_shape 2");
    assert_eq!(
        serde_json::to_vec(&s1).unwrap(),
        serde_json::to_vec(&s2).unwrap(),
        "F3 compound must be byte-identical"
    );
    let final_y = s1.frames.last().unwrap().bodies["l_shape"].position[1];
    // Part 0 bottom is at body_y - 0.1 = 0 -> resting body_y = 0.10m
    println!("F3_COMPOUND_L_REST_Y={:.5}m (expected 0.10000m)", final_y);
    assert!(
        (final_y - 0.10).abs() <= 0.002,
        "F3 L-shape height {final_y} != 0.10 +/- 2mm"
    );

    // Reject > 16 parts and Plane inside Compound
    let mut too_many = PhysicsBodySpec::cuboid("many", 1.0, [0.1, 0.1, 0.1]);
    too_many.shape = PhysicsShapeSpec::Compound {
        parts: vec![
            CompoundPartSpec {
                shape: Box::new(PhysicsShapeSpec::Sphere { radius_m: 0.1 }),
                position: [0.0, 0.0, 0.0],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            };
            17
        ],
    };
    assert!(validate_physics_scene(&PhysicsSceneSpec {
        bodies: vec![too_many],
        ..Default::default()
    })
    .unwrap_err()
    .contains("[PERIKSA]"));

    let mut has_plane = PhysicsBodySpec::cuboid("plane_part", 1.0, [0.1, 0.1, 0.1]);
    has_plane.shape = PhysicsShapeSpec::Compound {
        parts: vec![CompoundPartSpec {
            shape: Box::new(PhysicsShapeSpec::Plane {
                normal: [0.0, 1.0, 0.0],
            }),
            position: [0.0, 0.0, 0.0],
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
        }],
    };
    assert!(validate_physics_scene(&PhysicsSceneSpec {
        bodies: vec![has_plane],
        ..Default::default()
    })
    .unwrap_err()
    .contains("[PERIKSA]"));
}

#[test]
fn f8_physics_intent_rejects_inline_vertices_and_accepts_collider_ref() {
    let bad_vertices = json!({
        "intent": "ball_in_bowl",
        "objects": {
            "bowl": {
                "kind": "fixed",
                "vertices": [[0.0, 0.0, 0.0]]
            }
        }
    });
    assert!(validate_intent_json_raw(&bad_vertices)
        .unwrap_err()
        .contains("[PERIKSA]"));

    let bad_positions = json!({
        "intent": "ball_in_bowl",
        "objects": {
            "bowl": {
                "positions": [[0.0, 0.0, 0.0]]
            }
        }
    });
    assert!(validate_intent_json_raw(&bad_positions)
        .unwrap_err()
        .contains("[PERIKSA]"));

    let good_ref = json!({
        "intent": "bowl_collider_ref",
        "objects": {
            "bowl": {
                "kind": "fixed",
                "collider": "prop:bowl"
            }
        }
    });
    validate_intent_json_raw(&good_ref).expect("collider ref allowed");
    // Unresolved MeshRef in direct compile_physics_intent_json fails loudly with [PERIKSA]
    let err = compile_physics_intent_json(good_ref).unwrap_err();
    assert!(err.contains("[PERIKSA]"));
}
