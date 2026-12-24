use super::*;
use crate::core::skeleton::RigBone;

fn mesh_with_verts(pts: &[(f64, f64, f64)]) -> PolyMesh {
    let mut m = PolyMesh::new();
    for &(x, y, z) in pts {
        m.add_vert(geometry::core::math::Vec3::new(x, y, z));
    }
    m
}

fn two_bone_skeleton() -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b1",
        Some("b0".into()),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
    ))
    .unwrap();
    skel
}

#[test]
fn envelope_falloff_exact_values() {
    let head = Vec3::ZERO;
    let tail = Vec3::new(1.0, 0.0, 0.0);
    assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.1, 0.0), head, tail, 0.2, 0.2, 0.4), 1.0);
    let f = bone_envelope_weight(Vec3::new(0.5, 0.4, 0.0), head, tail, 0.2, 0.2, 0.4);
    assert!((f - 0.75).abs() < 1e-6, "falloff {f}");
    assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.7, 0.0), head, tail, 0.2, 0.2, 0.4), 0.0);
    let f = bone_envelope_weight(Vec3::new(1.3, 0.0, 0.0), head, tail, 0.2, 0.2, 0.4);
    assert!((f - 0.9375).abs() < 1e-6, "past-tail {f}");
    assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.3, 0.0), head, tail, 0.2, 0.2, 0.0), 0.0);
}

#[test]
fn envelope_weights_and_mixing() {
    let mut skel = two_bone_skeleton();
    for b in skel.bones.values_mut() {
        b.head_radius = 0.2;
        b.tail_radius = 0.2;
        b.envelope_dist = 0.4;
    }
    let mesh = mesh_with_verts(&[(0.5, 0.4, 0.0)]);
    let names = vec!["b0".to_string(), "b1".to_string()];
    let factors = compute_envelope_factors(&mesh, &skel, &names).unwrap();
    assert!((factors[0][0] - 0.75).abs() < 1e-6, "factors {:?}", factors[0]);
    assert_eq!(factors[0][1], 0.0);

    let weights = compute_envelope_weights(&mesh, &skel, &names).unwrap();
    assert_eq!(weights[0].bones[0], 0);
    assert!((weights[0].weights[0] - 1.0).abs() < 1e-6);

    let binding = SkinBinding {
        part_name: "p".into(),
        bone_names: names.clone(),
        vertex_weights: vec![VertexWeights {
            bones: [0, 1, 0, 0],
            weights: [0.5, 0.5, 0.0, 0.0],
        }],
    };
    skel.bones.get_mut("b1").unwrap().mult_vg_env = true;
    let mixed = mix_envelope_weights(&binding, &factors, &skel, EnvelopeMixMode::Multiply).unwrap();
    assert!((mixed.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
    assert_eq!(mixed.vertex_weights[0].weights[1], 0.0);

    let empty_binding = SkinBinding {
        part_name: "p".into(),
        bone_names: names.clone(),
        vertex_weights: vec![VertexWeights {
            bones: [0, 0, 0, 0],
            weights: [0.0; 4],
        }],
    };
    let mixed = mix_envelope_weights(
        &empty_binding,
        &factors,
        &skel,
        EnvelopeMixMode::Fallback,
    )
    .unwrap();
    assert!((mixed.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
}

#[test]
fn dqs_scaled_single_bone_exact_and_twist_volume() {
    let mut skel = RigSkeleton::new();
    let mut b0 = RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
    b0.scale = Vec3::new(2.0, 1.0, 1.0);
    skel.add_bone(b0).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let mesh = mesh_with_verts(&[(1.0, 0.0, 0.0)]);
    let binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into()],
        vertex_weights: vec![VertexWeights {
            bones: [0, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }],
    };
    let scaled = evaluate_dqs_skinning_scaled(&mesh, &skel, &poses, &binding).unwrap();
    assert!((scaled[0] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4, "scaled {:?}", scaled[0]);
    let rigid = evaluate_dqs_skinning(&mesh, &skel, &poses, &binding).unwrap();
    assert!((rigid[0] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4, "rigid ignores scale: {:?}", rigid[0]);

    let mut skel = two_bone_skeleton();
    skel.bones.get_mut("b1").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::X, std::f32::consts::PI);
    let poses = skel.evaluate_world_poses().unwrap();
    let mesh = mesh_with_verts(&[(1.0, 0.5, 0.0)]);
    let binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![VertexWeights {
            bones: [0, 1, 0, 0],
            weights: [0.5, 0.5, 0.0, 0.0],
        }],
    };
    let lbs = evaluate_lbs_skinning(&mesh, &poses, &binding).unwrap();
    assert!(lbs[0].y.abs() < 0.05 && lbs[0].z.abs() < 0.05, "LBS collapses: {:?}", lbs[0]);
    let dqs = evaluate_dqs_skinning_scaled(&mesh, &skel, &poses, &binding).unwrap();
    let radial = (dqs[0].y * dqs[0].y + dqs[0].z * dqs[0].z).sqrt();
    assert!(radial > 0.35, "DQS preserves twist radius: {radial} ({:?})", dqs[0]);
}

#[test]
fn deform_stack_compounds_and_masks() {
    let mut skel = RigSkeleton::new();
    let mut b0 = RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
    b0.scale = Vec3::new(2.0, 1.0, 1.0);
    skel.add_bone(b0).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let mesh = mesh_with_verts(&[(1.0, 0.0, 0.0)]);
    let binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into()],
        vertex_weights: vec![VertexWeights {
            bones: [0, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }],
    };
    let entry = |kind: DeformStackKind, mask: Option<Vec<f32>>| DeformStackEntry {
        kind,
        influence: 1.0,
        mask,
        invert_mask: false,
    };
    let out = evaluate_deform_stack(
        &mesh,
        &skel,
        &poses,
        &binding,
        &[
            entry(DeformStackKind::Lbs, None),
            entry(DeformStackKind::DqsScaled, None),
        ],
    )
    .unwrap();
    assert!((out[0] - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-3, "stack compound {:?}", out[0]);
    let out = evaluate_deform_stack(
        &mesh,
        &skel,
        &poses,
        &binding,
        &[
            entry(DeformStackKind::Lbs, None),
            entry(DeformStackKind::DqsScaled, Some(vec![0.0])),
        ],
    )
    .unwrap();
    assert!((out[0] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-3, "masked stage {:?}", out[0]);
    let out = evaluate_deform_stack(
        &mesh,
        &skel,
        &poses,
        &binding,
        &[entry(DeformStackKind::Cor, None)],
    )
    .unwrap();
    assert!(out[0].is_finite(), "cor finite {:?}", out[0]);
}

fn grid_mesh(nx: usize, ny: usize, spacing: f64, z: f64) -> PolyMesh {
    let mut m = PolyMesh::new();
    for j in 0..ny {
        for i in 0..nx {
            m.add_vert(geometry::core::math::Vec3::new(
                i as f64 * spacing,
                j as f64 * spacing,
                z,
            ));
        }
    }
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = j * nx + i;
            let (b, c, d) = (a + 1, a + nx + 1, a + nx);
            m.faces.push(geometry::core::model::mesh::Face::new(
                [a, b, c, d].into_iter().collect::<Vec<usize>>(),
                0,
                1,
            ));
        }
    }
    m
}

fn weight_of(vw: &VertexWeights, bone_slot: usize) -> f32 {
    let mut s = 0.0;
    for k in 0..4 {
        if vw.bones[k] == bone_slot {
            s += vw.weights[k];
        }
    }
    s
}

#[test]
fn bone_heat_transitions_between_bones() {
    let mesh = grid_mesh(7, 3, 0.5, 0.0);
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("b0", None, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b1",
        Some("b0".into()),
        Vec3::new(2.0, 0.5, 0.0),
        Vec3::new(3.0, 0.5, 0.0),
    ))
    .unwrap();
    let names = vec!["b0".to_string(), "b1".to_string()];
    let binding = bind_forma_mesh_bone_heat("p", &mesh, &skel, Some(&names)).unwrap();
    let at = |x: usize, y: usize| y * 7 + x;
    assert!(weight_of(&binding.vertex_weights[at(0, 1)], 0) > 0.9);
    assert!(weight_of(&binding.vertex_weights[at(6, 1)], 1) > 0.9);
    let mid_w0 = weight_of(&binding.vertex_weights[at(3, 1)], 0);
    let mid_w1 = weight_of(&binding.vertex_weights[at(3, 1)], 1);
    assert!(mid_w0 > 0.2 && mid_w0 < 0.8, "mid b0 weight {mid_w0}");
    assert!(mid_w1 > 0.2 && mid_w1 < 0.8, "mid b1 weight {mid_w1}");
    let mut prev = 2.0f32;
    for x in 0..7 {
        let w0 = weight_of(&binding.vertex_weights[at(x, 1)], 0);
        assert!(w0 <= prev + 1e-4, "monotone at x={x}: {w0} > {prev}");
        prev = w0;
    }
    assert!(compute_bone_heat_weights(&PolyMesh::new(), &skel, &names).is_err());
    assert!(compute_bone_heat_weights(&mesh, &skel, &["nope".into()]).is_err());
}

#[test]
fn bone_heat_ray_visibility_blocks_occluded_bone() {
    let mut mesh = PolyMesh::new();
    for y in [-2.0, 0.0, 2.0] {
        for x in [-2.0, 0.0, 2.0] {
            mesh.add_vert(geometry::core::math::Vec3::new(x, y, 0.0));
        }
    }
    for j in 0..2 {
        for i in 0..2 {
            let a = j * 3 + i;
            mesh.faces.push(geometry::core::model::mesh::Face::new(
                [a, a + 1, a + 4, a + 3].into_iter().collect::<Vec<usize>>(),
                0,
                1,
            ));
        }
    }
    let apex = mesh.add_vert(geometry::core::math::Vec3::new(0.0, 0.0, 0.5));
    let boundary = [0usize, 1, 2, 5, 8, 7, 6, 3];
    for w in boundary.windows(2) {
        mesh.faces.push(geometry::core::model::mesh::Face::new(
            [apex, w[0], w[1]].into_iter().collect::<Vec<usize>>(),
            0,
            1,
        ));
    }
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new(
        "far",
        None,
        Vec3::new(-1.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, -1.0),
    ))
    .unwrap();
    skel.add_bone(RigBone::new(
        "near",
        None,
        Vec3::new(0.0, 0.0, 2.0),
        Vec3::new(1.0, 0.0, 2.0),
    ))
    .unwrap();
    let names = vec!["far".to_string(), "near".to_string()];
    let positions: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face_corners(fi) {
            let f = &mesh.faces[fi].verts;
            tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
        }
    }
    assert!(
        !segment_visible_from_vertex(&positions, &tris, apex, Vec3::new(0.0, 0.0, -1.0)),
        "far bone below the wall must be occluded from the apex"
    );
    assert!(
        segment_visible_from_vertex(&positions, &tris, apex, Vec3::new(0.0, 0.0, 2.0)),
        "near bone above must be visible from the apex"
    );
    assert!(
        segment_visible_from_vertex(&positions, &tris, 4, Vec3::new(0.0, 0.0, -1.0)),
        "wall center sees the far bone below"
    );
    let weights = compute_bone_heat_weights(&mesh, &skel, &names).unwrap();
    for (vi, vw) in weights.iter().enumerate() {
        let s: f32 = vw.weights.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "vertex {vi} weights sum {s}");
    }
    assert!(weight_of(&weights[4], 0) > 0.5, "wall center far weight {}", weight_of(&weights[4], 0));
}

#[test]
fn bbw_handles_bounds_and_transition() {
    let mesh = grid_mesh(7, 3, 0.5, 0.0);
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("b0", None, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b1",
        Some("b0".into()),
        Vec3::new(2.0, 0.5, 0.0),
        Vec3::new(3.0, 0.5, 0.0),
    ))
    .unwrap();
    let names = vec!["b0".to_string(), "b1".to_string()];
    let weights = compute_bbw_weights(&mesh, &skel, &names, &BbwParams::default()).unwrap();
    let at = |x: usize, y: usize| y * 7 + x;
    assert!(weight_of(&weights[at(1, 1)], 0) > 0.99, "handle b0 pure");
    assert!(weight_of(&weights[at(5, 1)], 1) > 0.99, "handle b1 pure");
    for (vi, vw) in weights.iter().enumerate() {
        let s: f32 = vw.weights.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "vert {vi} sum {s}");
        assert!(vw.weights.iter().all(|&w| (0.0..=1.0).contains(&w)));
    }
    let mut prev = 2.0f32;
    for x in 0..7 {
        let w0 = weight_of(&weights[at(x, 1)], 0);
        assert!(w0 <= prev + 1e-4, "monotone at x={x}: {w0} > {prev}");
        prev = w0;
    }
    let mid0 = weight_of(&weights[at(3, 1)], 0);
    assert!(mid0 > 0.15 && mid0 < 0.85, "middle blends: {mid0}");
    assert!(compute_bbw_weights(&PolyMesh::new(), &skel, &names, &BbwParams::default()).is_err());
    assert!(compute_bbw_weights(&mesh, &skel, &["nope".into()], &BbwParams::default()).is_err());
    let binding = bind_forma_mesh_bbw("p", &mesh, &skel, Some(&names), &BbwParams::default()).unwrap();
    assert_eq!(binding.vertex_weights.len(), mesh.verts.len());
}

#[test]
fn mesh_deform_cage_linear_precision_and_translation() {
    let inner = mesh_with_verts(&[(0.25, 0.1, -0.2)]);
    let (cage_verts, cage_faces) = bounding_box_cage(&inner, 0.75);
    let binding = bind_mesh_deform(&inner, &cage_verts, &cage_faces).unwrap();
    let w = &binding.weights[0];
    let sum: f32 = w.iter().sum();
    assert!((sum - 1.0).abs() < 1e-5, "mvc partition {sum}");
    let mut recon = Vec3::ZERO;
    for (j, &wj) in w.iter().enumerate() {
        recon += cage_verts[j] * wj;
    }
    assert!(
        (recon - Vec3::new(0.25, 0.1, -0.2)).length() < 1e-4,
        "mvc linear precision: {recon:?}"
    );
    let posed: Vec<Vec3> = cage_verts.iter().map(|c| *c + Vec3::new(0.0, 2.0, 0.0)).collect();
    let out = evaluate_mesh_deform(&inner, &binding, &posed).unwrap();
    assert!((out[0] - Vec3::new(0.25, 2.1, -0.2)).length() < 1e-4, "translated {:?}", out[0]);
    let out = evaluate_mesh_deform(&inner, &binding, &cage_verts).unwrap();
    assert!((out[0] - Vec3::new(0.25, 0.1, -0.2)).length() < 1e-4);
}

#[test]
fn surface_deform_barycentric_translation() {
    let target_rest = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ];
    let mesh = mesh_with_verts(&[(0.5, 0.5, 1.0), (3.0, 3.0, 1.0)]);
    let pins = bind_surface_deform(&mesh, &target_rest, &[[0, 1, 2]]).unwrap();
    assert_eq!(pins.len(), 2);
    assert!(pins[0].bary.iter().all(|b| *b >= -1e-6 && *b <= 1.0 + 1e-6));
    let bary_sum: f32 = pins[0].bary.iter().sum();
    assert!((bary_sum - 1.0).abs() < 1e-5);
    let posed: Vec<Vec3> = target_rest.iter().map(|p| *p + Vec3::new(0.0, 0.0, 5.0)).collect();
    let out = evaluate_surface_deform(&mesh, &pins, &target_rest, &posed).unwrap();
    assert!((out[0] - Vec3::new(0.5, 0.5, 6.0)).length() < 1e-4, "surf deform {:?}", out[0]);
    assert!((out[1] - Vec3::new(3.0, 3.0, 6.0)).length() < 1e-4, "clamped vert {:?}", out[1]);
}

#[test]
fn dynamic_weight_modifiers() {
    let mut binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![VertexWeights {
            bones: [0, 1, 0, 0],
            weights: [0.8, 0.2, 0.0, 0.0],
        }],
    };
    let mut edited = binding.clone();
    weight_vg_edit(&mut edited, 0.2, 0.8, WeightEditFalloff::Linear);
    assert!((edited.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
    assert_eq!(edited.vertex_weights[0].weights[1], 0.0);

    let other = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![VertexWeights {
            bones: [1, 0, 0, 0],
            weights: [0.8, 0.2, 0.0, 0.0],
        }],
    };
    weight_vg_mix(&mut binding, &other, 0.5, WeightMixMode::Average).unwrap();
    let w0 = weight_of(&binding.vertex_weights[0], 0);
    let w1 = weight_of(&binding.vertex_weights[0], 1);
    assert!((w0 - 0.5).abs() < 1e-5 && (w1 - 0.5).abs() < 1e-5, "averaged {w0} {w1}");
    let mut bad = other.clone();
    bad.bone_names = vec!["x".into()];
    assert!(weight_vg_mix(&mut binding, &bad, 0.5, WeightMixMode::Add).is_err());

    let skel = two_bone_skeleton();
    let mesh = mesh_with_verts(&[(0.0, 0.1, 0.0), (2.0, 0.1, 0.0)]);
    let mut prox_binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
        ],
    };
    weight_vg_proximity(&mut prox_binding, &mesh, &skel, 1.0).unwrap();
    assert!(weight_of(&prox_binding.vertex_weights[0], 0) > 0.8, "near b0 wins");
    let mask = bone_weight_mask(&prox_binding, "b0").unwrap();
    assert!(mask[0] > 0.8 && mask[1] < 0.2, "mask {mask:?}");
    assert!(bone_weight_mask(&prox_binding, "nope").is_err());
}

fn tri_mesh(verts: &[(f64, f64, f64)], faces: &[[usize; 3]]) -> PolyMesh {
    let mut m = mesh_with_verts(verts);
    for f in faces {
        m.faces.push(geometry::core::model::mesh::Face::new(
            f.iter().copied().collect::<Vec<usize>>(),
            0,
            1,
        ));
    }
    m
}

#[test]
fn weight_brush_modes_and_culling() {
    let mesh = tri_mesh(
        &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)],
        &[[0, 1, 2]],
    );
    let mk_binding = |w0: f32, w1: f32| SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
        ],
    };
    let mut b = mk_binding(0.2, 0.8);
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Mix,
        0,
        0.8,
        None,
        None,
    )
    .unwrap();
    assert!((weight_of(&b.vertex_weights[0], 0) - 0.5).abs() < 1e-5);
    let mut b = mk_binding(0.2, 0.8);
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Add,
        0,
        0.3,
        None,
        None,
    )
    .unwrap();
    assert!((weight_of(&b.vertex_weights[0], 0) - 0.5 / 1.3).abs() < 1e-5);
    let mut b = mk_binding(0.2, 0.8);
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Subtract,
        0,
        0.5,
        None,
        None,
    )
    .unwrap();
    assert_eq!(weight_of(&b.vertex_weights[0], 0), 0.0);
    assert_eq!(weight_of(&b.vertex_weights[0], 1), 1.0);
    let mut b = mk_binding(0.2, 0.8);
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Mix,
        0,
        0.8,
        Some(Vec3::new(0.0, 0.0, -1.0)),
        None,
    )
    .unwrap();
    assert!((weight_of(&b.vertex_weights[0], 0) - 0.2).abs() < 1e-6, "culled must not change");
    let mut b = mk_binding(0.2, 0.8);
    let mask = [false, true, true];
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Mix,
        0,
        0.8,
        None,
        Some(&mask),
    )
    .unwrap();
    assert!((weight_of(&b.vertex_weights[0], 0) - 0.2).abs() < 1e-6, "masked vert unchanged");
    let mut b = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.9, 0.1, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
        ],
    };
    weight_paint_stroke(
        &mut b,
        &mesh,
        &[Vec3::ZERO],
        10.0,
        WeightFalloff::Constant,
        WeightBrushMode::Blur,
        0,
        1.0,
        None,
        None,
    )
    .unwrap();
    assert!(weight_of(&b.vertex_weights[0], 0) < 0.1, "blurred down: {}", weight_of(&b.vertex_weights[0], 0));
    assert!(weight_paint_stroke(
        &mut b,
        &mesh,
        &[],
        1.0,
        WeightFalloff::Sphere,
        WeightBrushMode::Mix,
        0,
        0.5,
        None,
        None,
    )
    .is_err());
}

#[test]
fn weight_hygiene_ops() {
    let mut binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.8, 0.2, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.75, 0.25, 0.0, 0.0] },
        ],
    };
    normalize_all_weights(&mut binding);
    assert_eq!(binding.vertex_weights[0].weights[0], 1.0);
    clean_weights(&mut binding, 0.3);
    assert_eq!(weight_of(&binding.vertex_weights[1], 1), 0.0);
    assert_eq!(weight_of(&binding.vertex_weights[1], 0), 1.0);
    limit_total_weights(&mut binding, 1);
    assert_eq!(binding.vertex_weights[2].weights.iter().filter(|&&w| w > 0.0).count(), 1);
    quantize_weights(&mut binding, 2);
    for vw in &binding.vertex_weights {
        assert!(vw.weights.iter().all(|w| (*w * 2.0).fract().abs() < 1e-4));
    }
    levels_weights(&mut binding, 0.0, 1.0, 1.0, 0.0, 1.0);
    prune_bone_weights(&mut binding, "b1", 0.99);
    assert_eq!(weight_of(&binding.vertex_weights[2], 1), 0.0);
}

#[test]
fn mirror_weights_and_transfer() {
    let mesh = mesh_with_verts(&[(-1.0, 0.0, 0.0), (1.0, 0.0, 0.0)]);
    let pairs = compute_mirror_pairs(&mesh, 'x', 0.1);
    assert_eq!(pairs.get(&0), Some(&1));
    assert_eq!(pairs.get(&1), Some(&0));
    let mut binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.7, 0.3, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [0.1, 0.9, 0.0, 0.0] },
        ],
    };
    mirror_weights(&mut binding, &pairs, "b0", "b1").unwrap();
    assert!((weight_of(&binding.vertex_weights[1], 1) - 0.875).abs() < 1e-5);

    let src = mesh_with_verts(&[(0.0, 0.0, 0.0), (2.0, 0.0, 0.0)]);
    let src_binding = SkinBinding {
        part_name: "s".into(),
        bone_names: vec!["b0".into(), "b1".into()],
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
        ],
    };
    let dst = mesh_with_verts(&[(0.1, 0.0, 0.0), (1.9, 0.0, 0.0)]);
    let names = vec!["b0".to_string(), "b1".to_string()];
    let out = transfer_weights(&src, &src_binding, &dst, &names, WeightTransferMode::NearestVertex).unwrap();
    assert_eq!(weight_of(&out.vertex_weights[0], 0), 1.0);
    assert_eq!(weight_of(&out.vertex_weights[1], 1), 1.0);
    let dst3 = mesh_with_verts(&[(0.0, 0.0, 0.0)]);
    assert!(transfer_weights(&src, &src_binding, &dst3, &names, WeightTransferMode::Topology).is_err());

    let src_tri = tri_mesh(
        &[(0.0, 0.0, 0.0), (2.0, 0.0, 0.0), (0.0, 2.0, 0.0)],
        &[[0, 1, 2]],
    );
    let src_b = SkinBinding {
        part_name: "s".into(),
        bone_names: names.clone(),
        vertex_weights: vec![
            VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
        ],
    };
    let dst_pt = mesh_with_verts(&[(0.5, 0.5, 1.0)]);
    let out = transfer_weights(
        &src_tri,
        &src_b,
        &dst_pt,
        &names,
        WeightTransferMode::NearestFaceInterpolated,
    )
    .unwrap();
    assert!((weight_of(&out.vertex_weights[0], 0) - 0.75).abs() < 0.05, "b0 {}", weight_of(&out.vertex_weights[0], 0));
    assert!((weight_of(&out.vertex_weights[0], 1) - 0.25).abs() < 0.05);
    let out = transfer_weights(&src_tri, &src_b, &dst_pt, &names, WeightTransferMode::Projected).unwrap();
    let s: f32 = out.vertex_weights[0].weights.iter().sum();
    assert!((s - 1.0).abs() < 1e-4 && out.vertex_weights[0].weights.iter().all(|w| w.is_finite()));
}

fn twist_chain() -> RigSkeleton {
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    skel.add_bone(RigBone::new(
        "b1",
        Some("b0".into()),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
    ))
    .unwrap();
    skel.add_bone(RigBone::new(
        "b2",
        Some("b1".into()),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(3.0, 0.0, 0.0),
    ))
    .unwrap();
    skel
}

#[test]
fn twist_bake_inserts_chain_and_redistributes() {
    let mut skel = twist_chain();
    let mesh = mesh_with_verts(&[(1.1, 0.0, 0.0), (1.9, 0.0, 0.0), (0.5, 0.0, 0.0)]);
    let mut binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
        vertex_weights: vec![
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
        ],
    };
    let ids = bake_twist_bones_for_mesh(
        &mut skel,
        std::slice::from_mut(&mut binding),
        &mesh,
        "b1",
        2,
    )
    .unwrap();
    assert_eq!(ids, vec!["b1_twist_1".to_string(), "b1_twist_2".to_string()]);
    assert_eq!(skel.bones["b1_twist_1"].parent.as_deref(), Some("b1"));
    assert_eq!(skel.bones["b1_twist_2"].parent.as_deref(), Some("b1_twist_1"));
    assert_eq!(skel.bones["b2"].parent.as_deref(), Some("b1_twist_2"));
    assert_eq!(skel.bones["b1_twist_1"].head, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(skel.bones["b1_twist_1"].tail, Vec3::new(1.5, 0.0, 0.0));
    let slot_of = |_vw: &VertexWeights, name: &str| -> usize {
        binding.bone_names.iter().position(|n| n == name).unwrap()
    };
    assert_eq!(binding.vertex_weights[0].bones[0], slot_of(&binding.vertex_weights[0], "b1_twist_1"));
    assert_eq!(binding.vertex_weights[1].bones[0], slot_of(&binding.vertex_weights[1], "b1_twist_2"));
    assert_eq!(weight_of(&binding.vertex_weights[2], 0), 1.0, "b0 vertex untouched");
    assert!(bake_twist_bones_for_mesh(
        &mut skel,
        std::slice::from_mut(&mut binding),
        &mesh,
        "b1",
        2,
    )
    .is_err());
}

#[test]
fn twist_distribution_splits_twist_keeps_swing() {
    let mut skel = twist_chain();
    let mesh = mesh_with_verts(&[(1.5, 0.0, 0.0)]);
    let mut binding = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
        vertex_weights: vec![VertexWeights {
            bones: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }],
    };
    let ids = bake_twist_bones_for_mesh(
        &mut skel,
        std::slice::from_mut(&mut binding),
        &mesh,
        "b1",
        2,
    )
    .unwrap();
    skel.bones.get_mut("b1").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
    distribute_twist_pose(&mut skel, "b1", &ids).unwrap();
    let q_angle = |q: Quat| 2.0 * q.w.clamp(-1.0, 1.0).acos();
    assert!(q_angle(skel.bones["b1"].local_rotation()) < 1e-3, "limb keeps swing only");
    for tid in &ids {
        let tq = skel.bones[tid].local_rotation();
        assert!(
            (q_angle(tq) - std::f32::consts::FRAC_PI_4).abs() < 1e-3,
            "twist share 45deg: {} got {}",
            tid,
            q_angle(tq)
        );
    }
    let poses = skel.evaluate_world_poses().unwrap();
    assert!(
        (q_angle(poses["b2"].world_rot) - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "tip cumulative twist {}",
        q_angle(poses["b2"].world_rot)
    );

    let mut skel = twist_chain();
    let mut binding2 = SkinBinding {
        part_name: "p".into(),
        bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
        vertex_weights: vec![VertexWeights {
            bones: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }],
    };
    let ids2 = bake_twist_bones_for_mesh(
        &mut skel,
        std::slice::from_mut(&mut binding2),
        &mesh,
        "b1",
        2,
    )
    .unwrap();
    skel.bones.get_mut("b1").unwrap().local_rot =
        Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2)
            * Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
    distribute_twist_pose(&mut skel, "b1", &ids2).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let dir = (poses["b1"].world_tail - poses["b1"].world_head).normalize();
    assert!((dir - Vec3::Y).length() < 1e-3, "swing keeps limb pointing +Y: {dir:?}");
}

#[test]
fn rig05_bone_heat_runs_sparse_pcg_above_1500_verts() {
    let mut rows = Vec::new();
    for r in 0..42 {
        let mut row = Vec::new();
        for c in 0..42 {
            row.push(geometry::core::math::Vec3::new(
                (c as f64) / 41.0 * 2.0 - 1.0,
                (r as f64) / 41.0 * 2.0 - 1.0,
                0.0,
            ));
        }
        rows.push(row);
    }
    let mesh = geometry::core::primitives::make_sheet(&rows, 0.01, false, 1).unwrap();
    assert!(mesh.verts.len() > 1500, "verts={}", mesh.verts.len());
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("left", None, Vec3::new(-0.8, 0.0, 0.1), Vec3::new(-0.2, 0.0, 0.1)))
        .unwrap();
    skel.add_bone(RigBone::new("right", None, Vec3::new(0.2, 0.0, 0.1), Vec3::new(0.8, 0.0, 0.1)))
        .unwrap();
    let names = vec!["left".to_string(), "right".to_string()];
    let weights = compute_bone_heat_weights(&mesh, &skel, &names).unwrap();
    assert_eq!(weights.len(), mesh.verts.len());
    for vw in &weights {
        let sum: f32 = vw.weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4 && vw.weights.iter().all(|w| w.is_finite()), "sum={sum}");
    }
}

#[test]
fn rig02_deform_stack_supports_bbone_and_envelope() {
    let mesh = geometry::core::primitives::make_box(0.4, 1.0, 0.4, 2);
    let mut skel = RigSkeleton::new();
    let mut b = RigBone::new("b", None, Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, 0.5, 0.0));
    b.envelope_dist = 1.0;
    b.local_rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
    skel.add_bone(b).unwrap();
    let poses = skel.evaluate_world_poses().unwrap();
    let names = vec!["b".to_string()];
    let vw = compute_envelope_weights(&mesh, &skel, &names).unwrap();
    let binding = SkinBinding {
        part_name: "p".into(),
        bone_names: names,
        vertex_weights: vw,
    };
    let env_out = evaluate_deform_stack(
        &mesh,
        &skel,
        &poses,
        &binding,
        &[DeformStackEntry {
            kind: DeformStackKind::Envelope,
            influence: 1.0,
            mask: None,
            invert_mask: false,
        }],
    )
    .unwrap();
    let bb_out = evaluate_deform_stack(
        &mesh,
        &skel,
        &poses,
        &binding,
        &[DeformStackEntry {
            kind: DeformStackKind::BBone,
            influence: 1.0,
            mask: None,
            invert_mask: false,
        }],
    )
    .unwrap();
    assert_eq!(env_out.len(), mesh.verts.len());
    assert_eq!(bb_out.len(), mesh.verts.len());
    assert!(env_out.iter().all(|p| p.is_finite()) && bb_out.iter().all(|p| p.is_finite()));
}

#[test]
fn rig05_bbw_runs_sparse_biharmonic_above_1500_verts() {
    let mut rows = Vec::new();
    for r in 0..30 {
        let mut row = Vec::new();
        for c in 0..30 {
            row.push(geometry::core::math::Vec3::new(
                (c as f64) / 29.0 * 2.0 - 1.0,
                (r as f64) / 29.0 * 2.0 - 1.0,
                0.0,
            ));
        }
        rows.push(row);
    }
    let mesh = geometry::core::primitives::make_sheet(&rows, 0.01, false, 1).unwrap();
    assert!(mesh.verts.len() > 1500);
    let mut skel = RigSkeleton::new();
    skel.add_bone(RigBone::new("left", None, Vec3::new(-0.8, 0.0, 0.1), Vec3::new(-0.2, 0.0, 0.1)))
        .unwrap();
    skel.add_bone(RigBone::new("right", None, Vec3::new(0.2, 0.0, 0.1), Vec3::new(0.8, 0.0, 0.1)))
        .unwrap();
    let names = vec!["left".to_string(), "right".to_string()];
    let weights = compute_bbw_weights(&mesh, &skel, &names, &BbwParams::default()).unwrap();
    assert_eq!(weights.len(), mesh.verts.len());
    for vw in &weights {
        let sum: f32 = vw.weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4 && vw.weights.iter().all(|w| w.is_finite()), "sum={sum}");
    }
}
