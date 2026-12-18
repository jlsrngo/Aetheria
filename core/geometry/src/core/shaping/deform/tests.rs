use super::*;
use crate::core::model::primitives::make_sphere;

fn moved_any(a: &PolyMesh, b: &PolyMesh) -> bool {
    a.verts
        .iter()
        .zip(b.verts.iter())
        .any(|(x, y)| (*x - *y).len() > 1e-6)
}

#[test]
fn boundary_brush_bends_interior_around_fixed_ring() {
    // Kernel parity K11 (Blender sculpt_boundary.cc, Bend): on an open
    // grid sheet the boundary ring stays fixed (pivots) while interior
    // vertices rotate around their nearest ring vertex.
    let n = 7usize; // 7x7 grid, spacing 0.5, z = 0
    let mut mesh = PolyMesh::new();
    for r in 0..n {
        for c in 0..n {
            mesh.add_vert(Vec3::new(
                (c as f64 - 3.0) * 0.5,
                (r as f64 - 3.0) * 0.5,
                0.0,
            ));
        }
    }
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let a = r * n + c;
            mesh.faces.push(crate::mesh::Face::new(
                smallvec::smallvec![a, a + 1, a + n + 1, a + n],
                1,
                1,
            ));
        }
    }
    let center = Vec3::new(0.0, 0.0, 0.0);
    let out = deform_sculpt(&mesh, SculptMode::Boundary, center, 2.0, 0.15, Vec3::ZERO, 0, 3).unwrap();
    // Ring verts are pivots and stay fixed (at least the propagated
    // boundary segment under the brush); boundary verts beyond the
    // propagation stop (corners) are assigned interior verts and may bend.
    let mut fixed_border = 0usize;
    for r in 0..n {
        for c in 0..n {
            let border = r == 0 || c == 0 || r == n - 1 || c == n - 1;
            if border {
                let i = r * n + c;
                if (out.verts[i] - mesh.verts[i]).len() < 1e-9 {
                    fixed_border += 1;
                }
            }
        }
    }
    assert!(fixed_border >= 5, "propagated ring pivots must stay fixed, got {fixed_border}");
    // Interior verts bend out of plane.
    let center_i = 3 * n + 3;
    assert!(
        (out.verts[center_i] - mesh.verts[center_i]).len() > 1e-3,
        "interior center must bend: {:?}",
        out.verts[center_i]
    );
    assert!(out.verts.iter().all(|v| v.is_finite()));
}

#[test]
fn boundary_submodes_expand_inflate_grab_twist_smooth() {
    // Kernel parity K11 (Blender `sculpt_boundary.cc`,
    // `BRUSH_BOUNDARY_DEFORM_*`): on the open grid sheet the ring pivots
    // stay fixed while interior verts follow the selected deform family.
    let n = 7usize;
    let mut mesh = PolyMesh::new();
    for r in 0..n {
        for c in 0..n {
            mesh.add_vert(Vec3::new(
                (c as f64 - 3.0) * 0.5,
                (r as f64 - 3.0) * 0.5,
                0.0,
            ));
        }
    }
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let a = r * n + c;
            mesh.faces.push(crate::mesh::Face::new(
                smallvec::smallvec![a, a + 1, a + n + 1, a + n],
                1,
                1,
            ));
        }
    }
    let center = Vec3::new(0.0, 0.0, 0.0);
    let center_i = 3 * n + 3;
    let run = |deform: SculptBoundaryDeform, strength: f64, dir: Vec3| {
        deform_sculpt_ex(
            &mesh,
            SculptMode::Boundary,
            center,
            2.0,
            strength,
            dir,
            0,
            SculptParams {
                boundary_deform: deform,
                ..Default::default()
            },
            3,
        )
        .unwrap()
    };
    // Expand slides the center vert toward the boundary (in-plane).
    let expanded = run(SculptBoundaryDeform::Expand, 0.2, Vec3::ZERO);
    assert!(
        expanded.verts[center_i].z.abs() < 1e-9,
        "expand stays in plane: {:?}",
        expanded.verts[center_i]
    );
    assert!(
        (expanded.verts[center_i] - mesh.verts[center_i]).len() > 1e-3,
        "expand moves center"
    );
    // Inflate pushes along the +Z vertex normals.
    let inflated = run(SculptBoundaryDeform::Inflate, 0.2, Vec3::ZERO);
    assert!(
        inflated.verts[center_i].z > 1e-3,
        "inflate moves center +Z: {:?}",
        inflated.verts[center_i]
    );
    // Grab follows the stroke direction.
    let grabbed = run(SculptBoundaryDeform::Grab, 0.2, Vec3::new(0.0, 0.0, 1.0));
    assert!(
        grabbed.verts[center_i].z > 1e-3,
        "grab moves center along dir: {:?}",
        grabbed.verts[center_i]
    );
    // Twist rotates around the boundary-centroid axis (Blender:
    // axis = centroid - initial boundary vert). Brush near the corner
    // so the propagated ring segment bends and the axis is well defined;
    // rotation preserves the distance to that axis line (x = 1.5 here).
    let twist_i = 5 * n + 4;
    let twisted = deform_sculpt_ex(
        &mesh,
        SculptMode::Boundary,
        Vec3::new(1.2, 1.2, 0.0),
        1.6,
        1.0,
        Vec3::ZERO,
        0,
        SculptParams {
            boundary_deform: SculptBoundaryDeform::Twist,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    assert!(
        (twisted.verts[twist_i] - mesh.verts[twist_i]).len() > 1e-3,
        "twist moves off-center vert"
    );
    let axis_dist = |p: Vec3| ((p.x - 1.5) * (p.x - 1.5) + p.z * p.z).sqrt();
    assert!(
        (axis_dist(twisted.verts[twist_i]) - axis_dist(mesh.verts[twist_i])).abs() < 1e-9,
        "twist preserves distance to the rotation axis"
    );
    // Smooth pulls a bumped center vert toward its neighbour average.
    let mut bumped = mesh.clone();
    bumped.verts[center_i].z = 0.5;
    let smoothed = deform_sculpt_ex(
        &bumped,
        SculptMode::Boundary,
        center,
        2.0,
        0.8,
        Vec3::ZERO,
        0,
        SculptParams {
            boundary_deform: SculptBoundaryDeform::Smooth,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    assert!(
        smoothed.verts[center_i].z < 0.45,
        "smooth reduces the bump: {}",
        smoothed.verts[center_i].z
    );
}

#[test]
fn snake_hook_thumb_pose_and_slide_relax_change_geometry() {
    let base = make_sphere(1.0, 24, 12, 1);
    let top = Vec3::new(0.0, 1.0, 0.0);

    let hooked = deform_sculpt(
        &base,
        SculptMode::SnakeHook,
        top,
        0.8,
        0.4,
        Vec3::new(0.0, 1.0, 0.0),
        0,
        2,
    )
    .unwrap();
    assert!(moved_any(&base, &hooked));
    let hook_max_y = hooked
        .verts
        .iter()
        .map(|v| v.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        hook_max_y > 1.05,
        "snake hook pulls top verts out: {hook_max_y}"
    );

    let thumbed = deform_sculpt(&base, SculptMode::Thumb, top, 0.8, 0.3, Vec3::X, 0, 3).unwrap();
    assert!(moved_any(&base, &thumbed));

    let posed = deform_sculpt(&base, SculptMode::Pose, top, 1.2, 0.8, Vec3::ZERO, 0, 4).unwrap();
    assert!(moved_any(&base, &posed));

    let relaxed = deform_sculpt(
        &base,
        SculptMode::SlideRelax,
        top,
        1.2,
        0.7,
        Vec3::ZERO,
        0,
        5,
    )
    .unwrap();
    assert!(moved_any(&base, &relaxed));
    // SlideRelax is tangential: vertex radii stay close to the unit sphere.
    for (a, b) in relaxed.verts.iter().zip(base.verts.iter()) {
        assert!(
            (a.len() - b.len()).abs() < 0.25,
            "radial drift {} -> {}",
            b.len(),
            a.len()
        );
    }

    let sharp = deform_sculpt(
        &base,
        SculptMode::DrawSharp,
        top,
        0.8,
        0.3,
        Vec3::ZERO,
        0,
        6,
    )
    .unwrap();
    assert!(moved_any(&base, &sharp));
    let rotated = deform_sculpt(&base, SculptMode::Rotate, top, 0.8, 0.8, Vec3::Y, 0, 7).unwrap();
    assert!(moved_any(&base, &rotated));
    // Boundary brush on a closed sphere has no boundary verts: mesh unchanged.
    let bounded =
        deform_sculpt(&base, SculptMode::Boundary, top, 2.0, 0.7, Vec3::ZERO, 0, 8).unwrap();
    assert!(
        !moved_any(&base, &bounded),
        "closed sphere has no boundary verts to relax"
    );

    let filled = deform_sculpt(&base, SculptMode::Fill, top, 0.8, 1.2, Vec3::ZERO, 0, 9).unwrap();
    assert!(moved_any(&base, &filled));
    let drawn = deform_sculpt(&base, SculptMode::Draw, top, 0.8, 0.3, Vec3::ZERO, 0, 10).unwrap();
    assert!(moved_any(&base, &drawn));
    let elastic = deform_sculpt(
        &base,
        SculptMode::ElasticDeform,
        top,
        0.8,
        0.6,
        Vec3::Y,
        0,
        11,
    )
    .unwrap();
    assert!(moved_any(&base, &elastic));
    let nudged = deform_sculpt(&base, SculptMode::Nudge, top, 0.8, 0.3, Vec3::X, 0, 12).unwrap();
    assert!(moved_any(&base, &nudged));
    // Nudge is tangential: radii stay close to the unit sphere.
    for (a, b) in nudged.verts.iter().zip(base.verts.iter()) {
        assert!(
            (a.len() - b.len()).abs() < 0.3,
            "nudge radial drift {} -> {}",
            b.len(),
            a.len()
        );
    }

    // Mask paints per-vertex weights into PolyMesh::sculpt_mask near brush center.
    let masked = deform_sculpt(&base, SculptMode::Mask, top, 0.8, 1.0, Vec3::ZERO, 0, 13).unwrap();
    let any_masked = masked.sculpt_mask.iter().any(|&m| m > 0.5);
    assert!(any_masked, "mask brush must paint sculpt_mask near the top");

    // FaceSets paints faces within the brush radius with a fresh
    // persistent id and one deterministic color (audit D5; was
    // whole-component recolor with no stored id).
    let faced = deform_sculpt(
        &base,
        SculptMode::FaceSets,
        top,
        0.8,
        0.42,
        Vec3::ZERO,
        0,
        14,
    )
    .unwrap();
    assert!(faced.faces.iter().any(|f| f.face_set == 1), "radius faces painted");
    assert!(faced.faces.iter().any(|f| f.face_set == 0), "far faces untouched");
    let first_color = faced
        .faces
        .iter()
        .find(|f| f.face_set == 1)
        .expect("painted face")
        .colors[0];
    assert!(faced
        .faces
        .iter()
        .filter(|f| f.face_set == 1)
        .all(|f| !f.colors.is_empty() && f.colors.iter().all(|c| *c == first_color)));
}

#[test]
fn remaining_brushes_change_geometry_as_documented() {
    let base = make_sphere(1.0, 24, 12, 1);
    let top = Vec3::new(0.0, 1.0, 0.0);

    // Clay builds up along normals near the top.
    let clay = deform_sculpt(&base, SculptMode::Clay, top, 0.8, 0.2, Vec3::ZERO, 0, 21).unwrap();
    assert!(moved_any(&base, &clay));
    assert!(
        clay.verts
            .iter()
            .map(|v| v.y)
            .fold(f64::NEG_INFINITY, f64::max)
            > 1.02
    );

    let thumb = deform_sculpt(&base, SculptMode::ClayThumb, top, 0.8, 0.3, Vec3::X, 0, 22).unwrap();
    assert!(moved_any(&base, &thumb));

    // Topology rake/slide move verts tangentially (radii roughly preserved).
    for (mode, seed) in [
        (SculptMode::TopologyRake, 23),
        (SculptMode::TopologySlide, 24),
        (SculptMode::SurfaceSmooth, 25),
    ] {
        let out = deform_sculpt(&base, mode, top, 1.0, 0.7, Vec3::X, 0, seed).unwrap();
        assert!(moved_any(&base, &out), "{mode:?} must move verts");
        for (a, b) in out.verts.iter().zip(base.verts.iter()) {
            assert!(
                (a.len() - b.len()).abs() < 0.45,
                "{mode:?} radial drift {} -> {}",
                b.len(),
                a.len()
            );
        }
    }

    // Draw vector displacement moves along tangent +X near the top when explicit VDM vectors are supplied.
    let vdisp = vec![Vec3::new(1.0, 0.0, 0.0); base.verts.len()];
    let dvd = deform_sculpt_ex(
        &base,
        SculptMode::DrawVectorDisplacement,
        top,
        0.8,
        0.3,
        Vec3::X,
        0,
        SculptParams {
            vector_displacement: Some(&vdisp),
            ..Default::default()
        },
        26,
    )
    .unwrap();
    assert!(moved_any(&base, &dvd));
    let top_idx = base
        .verts
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (**a - top).len_sq().partial_cmp(&(**b - top).len_sq()).unwrap())
        .map(|(i, _)| i)
        .unwrap();
    let top_vert = dvd.verts[top_idx];
    assert!(
        top_vert.x - base.verts[top_idx].x > 0.05,
        "top vert displaced toward +X: {:?} -> {top_vert:?}",
        base.verts[top_idx]
    );

    // Enhance details / multires eraser / smear move verts on a displaced sphere.
    let displaced_base =
        deform_sculpt(&base, SculptMode::Inflate, top, 1.2, 0.2, Vec3::ZERO, 0, 27).unwrap();
    let enh = deform_sculpt(&displaced_base, SculptMode::EnhanceDetails, top, 1.0, 0.7, Vec3::X, 0, 28).unwrap();
    assert!(moved_any(&displaced_base, &enh), "EnhanceDetails must move verts");
    for (mode, seed) in [
        (SculptMode::MultiresDisplacementEraser, 29),
        (SculptMode::MultiresDisplacementSmear, 30),
    ] {
        let out = deform_sculpt_ex(
            &displaced_base,
            mode,
            top,
            1.0,
            0.7,
            Vec3::X,
            0,
            SculptParams {
                base_positions: Some(&base.verts),
                ..Default::default()
            },
            seed,
        )
        .unwrap();
        assert!(moved_any(&displaced_base, &out), "{mode:?} must move verts");
    }

    // Scene project projects vertices onto target mesh along ray direction.
    let proj_tgt = make_sphere(0.6, 16, 8, 1);
    let projected = deform_sculpt_ex(
        &base,
        SculptMode::SceneProject,
        top,
        1.2,
        1.0,
        Vec3::Y,
        0,
        SculptParams {
            project_target: Some(&proj_tgt),
            ..Default::default()
        },
        31,
    )
    .unwrap();
    assert!(moved_any(&base, &projected));

    // SmoothMask blurs painted sculpt_mask: after Mask, SmoothMask spreads weights to neighbors.
    let masked = deform_sculpt(
        &base,
        SculptMode::Mask,
        Vec3::new(0.0, 1.0, 0.0),
        0.8,
        1.0,
        Vec3::ZERO,
        0,
        32,
    )
    .unwrap();
    let smoothed = deform_sculpt(
        &masked,
        SculptMode::SmoothMask,
        top,
        1.6,
        1.0,
        Vec3::ZERO,
        0,
        33,
    )
    .unwrap();
    let max_mask_before = masked.sculpt_mask.iter().copied().fold(0.0f32, f32::max);
    let nonzero_before = masked.sculpt_mask.iter().filter(|&&m| m > 0.01).count();
    let nonzero_after = smoothed.sculpt_mask.iter().filter(|&&m| m > 0.01).count();
    assert!(max_mask_before > 0.5);
    assert!(
        nonzero_after >= nonzero_before,
        "smooth mask spreads weights: {nonzero_before} -> {nonzero_after}"
    );
}

#[test]
fn sculpt_falloff_parameterization_changes_displacement() {
    // Falloff oracle values at u=0.5.
    assert!((SculptFalloff::Linear.evaluate(0.5, 1.0) - 0.5).abs() < 1e-12);
    assert!((SculptFalloff::Quadratic.evaluate(0.5, 1.0) - 0.25).abs() < 1e-12);
    assert!((SculptFalloff::Smoothstep.evaluate(0.5, 1.0) - 0.5).abs() < 1e-12);
    assert!(
        (SculptFalloff::WendlandC2.evaluate(0.5, 1.0) - 0.1875).abs() < 1e-12
    );
    assert!((SculptFalloff::Sphere.evaluate(0.5, 1.0) - 0.75f64.sqrt()).abs() < 1e-12);
    assert!((SculptFalloff::Cosine.evaluate(0.5, 1.0) - 0.5).abs() < 1e-12);
    assert_eq!(SculptFalloff::Constant.evaluate(2.0, 1.0), 1.0);

    // Grab with Linear falloff moves a vertex at distance 0.5*radius by
    // exactly strength * 0.5 along dir, vs Wendland's smaller amount.
    let base = make_sphere(1.0, 24, 12, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let grab = |falloff: SculptFalloff| {
        deform_sculpt_ex(
            &base,
            SculptMode::Grab,
            center,
            2.0,
            1.0,
            Vec3::Z,
            0,
            SculptParams {
                falloff,
                ..Default::default()
            },
            1,
        )
        .unwrap()
    };
    let lin = grab(SculptFalloff::Linear);
    let wen = grab(SculptFalloff::WendlandC2);
    // Total displacement is larger under Linear (stronger mid-radius).
    let sum_lin: f64 = lin
        .verts
        .iter()
        .zip(&base.verts)
        .map(|(a, b)| (a.z - b.z).abs())
        .sum();
    let sum_wen: f64 = wen
        .verts
        .iter()
        .zip(&base.verts)
        .map(|(a, b)| (a.z - b.z).abs())
        .sum();
    assert!(
        sum_lin > sum_wen * 1.2,
        "linear falloff stronger mid-radius: {sum_lin} vs {sum_wen}"
    );
    // Default deform_sculpt equals explicit WendlandC2 ex.
    let plain = deform_sculpt(&base, SculptMode::Grab, center, 2.0, 1.0, Vec3::Z, 0, 1).unwrap();
    assert_eq!(plain.verts, wen.verts);
}

#[test]
fn sculpt_mask_and_face_set_restrictions_scale_displacement() {
    let base = make_sphere(1.0, 24, 12, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    // Full mask everywhere -> no displacement at all.
    let full_mask = vec![1.0f32; base.verts.len()];
    let masked = deform_sculpt_ex(
        &base,
        SculptMode::Grab,
        center,
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            mask: Some(&full_mask),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    assert!(!moved_any(&base, &masked), "fully masked sculpt must not move verts");
    // Half mask -> half of the unmasked displacement at the source vertex.
    let half_mask = vec![0.5f32; base.verts.len()];
    let half = deform_sculpt_ex(
        &base,
        SculptMode::Grab,
        center,
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            mask: Some(&half_mask),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    let free = deform_sculpt(&base, SculptMode::Grab, center, 2.0, 1.0, Vec3::Z, 0, 1).unwrap();
    for i in 0..half.verts.len() {
        let expect = base.verts[i] + (free.verts[i] - base.verts[i]) * 0.5;
        assert!((half.verts[i] - expect).len() < 1e-12);
    }
    // Wrong-length mask is a CHECK error.
    assert!(deform_sculpt_ex(
        &base,
        SculptMode::Grab,
        center,
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            mask: Some(&[0.0f32; 3]),
            ..Default::default()
        },
        1
    )
    .is_err());
    // Face-set restriction: seed far from the brush center component still
    // allows the (single-component) sphere to move, but a seed on the opposite
    // hemisphere of a two-component mesh leaves the brushed component still.
    let mut two = base.clone();
    let shifted = base.clone();
    let mut shifted = shifted;
    for v in &mut shifted.verts {
        v.x += 10.0;
    }
    two.append_mesh(&shifted);
    let restricted = deform_sculpt_ex(
        &two,
        SculptMode::Grab,
        Vec3::new(10.0, 1.0, 0.0),
        2.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            restrict_seed: Some(Vec3::new(10.0, 1.0, 0.0)),
            ..Default::default()
        },
        1,
    )
    .unwrap();
    // First component (near origin) untouched; second component moved.
    let n = base.verts.len();
    assert_eq!(&restricted.verts[..n], &two.verts[..n]);
    assert!(
        restricted.verts[n..]
            .iter()
            .zip(&two.verts[n..])
            .any(|(a, b)| (*a - *b).len() > 1e-6),
        "seeded component must be sculpted"
    );
}

#[test]
fn sculpt_stroke_interpolates_dabs_along_path() {
    let base = make_sphere(1.0, 24, 12, 1);
    let path = [
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 0.5, 0.0),
    ];
    let stroked = deform_sculpt_stroke(
        &base,
        SculptMode::Grab,
        &path,
        0.8,
        0.3,
        Vec3::Z,
        0,
        SculptParams::default(),
        1,
    )
    .unwrap();
    assert!(moved_any(&base, &stroked));
    // Vertices near both ends of the path moved (continuous stroke coverage).
    let near = |target: Vec3| {
        stroked
            .verts
            .iter()
            .zip(&base.verts)
            .filter(|(_a, b)| (**b - target).len() < 0.45)
            .any(|(a, b)| (*a - *b).len() > 1e-6)
    };
    assert!(near(path[0]), "stroke start coverage");
    assert!(near(path[2]), "stroke end coverage");
    assert!(near(path[1]), "stroke middle coverage");
    // Single-point stroke equals the single-dab evaluation.
    let single = deform_sculpt_stroke(
        &base,
        SculptMode::Grab,
        &[path[1]],
        0.8,
        0.3,
        Vec3::Z,
        0,
        SculptParams::default(),
        1,
    )
    .unwrap();
    let dab = deform_sculpt(&base, SculptMode::Grab, path[1], 0.8, 0.3, Vec3::Z, 0, 1).unwrap();
    assert_eq!(single.verts, dab.verts);
    assert!(deform_sculpt_stroke(
        &base,
        SculptMode::Grab,
        &[],
        0.8,
        0.3,
        Vec3::Z,
        0,
        SculptParams::default(),
        1
    )
    .is_err());
}

fn flat_strip() -> PolyMesh {
    // 3x2 grid in z=0, verts (x, y, 0), x in 0..3, y in 0..2, CCW from +Z.
    let mut mesh = PolyMesh::new();
    for y in 0..2 {
        for x in 0..3 {
            mesh.add_vert(Vec3::new(x as f64, y as f64, 0.0));
        }
    }
    mesh.faces.push(crate::core::Face::new(smallvec::smallvec![0, 1, 4, 3], 1, 1));
    mesh.faces.push(crate::core::Face::new(smallvec::smallvec![1, 2, 5, 4], 1, 1));
    mesh
}

#[test]
fn elastic_grab_propagates_beyond_brush_radius() {
    let base = make_sphere(1.0, 24, 12, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let elastic = deform_sculpt(&base, SculptMode::ElasticDeform, center, 0.8, 0.6, Vec3::Y, 0, 1).unwrap();
    let grab = deform_sculpt(&base, SculptMode::Grab, center, 0.8, 0.6, Vec3::Y, 0, 1).unwrap();
    // Far-side vertices (distance > 1.5 from center): Grab leaves them fixed,
    // elastic propagation moves them slightly.
    let mut elastic_far = 0.0f64;
    for i in 0..base.verts.len() {
        let b = base.verts[i];
        if (b - center).len() > 1.5 {
            assert!((grab.verts[i] - b).len() < 1e-12, "grab must not touch far verts");
            elastic_far = elastic_far.max((elastic.verts[i] - b).len());
        }
    }
    assert!(elastic_far > 1e-4, "elastic displacement should diffuse far: {elastic_far}");
    // Core displacement is still dominated by the pinned region.
    assert!(moved_any(&base, &elastic));
}

#[test]
fn elastic_deform_kelvinlet_decay_profile() {
    // Audit K11-Kelvinlet: displacement follows the regularized Kelvinlet
    // profile K(r)/K(0) (Blender BKE_kelvinlet_grab formula 6, nu=0.4,
    // rs = brush radius), not mesh Jacobi diffusion.
    let n_dim = 21usize;
    let mut mesh = PolyMesh::new();
    for row in 0..n_dim {
        for col in 0..n_dim {
            mesh.add_vert(Vec3::new(col as f64 - 10.0, row as f64 - 10.0, 0.0));
        }
    }
    for row in 0..n_dim - 1 {
        for col in 0..n_dim - 1 {
            let a = row * n_dim + col;
            mesh.faces.push(crate::core::Face::new(
                smallvec::smallvec![a, a + 1, a + 1 + n_dim, a + n_dim],
                1,
                1,
            ));
        }
    }
    let center = Vec3::ZERO;
    let ci = 10 * n_dim + 10;
    let out = deform_sculpt(&mesh, SculptMode::ElasticDeform, center, 2.0, 1.0, Vec3::Z, 0, 1).unwrap();
    // Center: full strength by normalization.
    assert!((out.verts[ci].z - 1.0).abs() < 1e-12, "center z={}", out.verts[ci].z);
    // Analytic Kelvinlet ratio at r = rs = 2 (a=1, b=1/(4(1-0.4))):
    // K(2)/K(0) with re=sqrt(8), K(0) at re=2.
    let b = 1.0f64 / (4.0 * 0.6);
    let k_of = |r: f64| -> f64 {
        let re = (r * r + 4.0).sqrt();
        (1.0 - b) / re + (b * r * r) / re.powi(3) + 4.0 / (2.0 * re.powi(3))
    };
    let expected_r2 = k_of(2.0) / k_of(0.0);
    let at_r2 = out.verts[ci + 2].z;
    assert!((at_r2 - expected_r2).abs() < 1e-9, "r=2 z={at_r2} expected {expected_r2}");
    // Monotone decay with a long 1/r tail beyond the brush radius.
    let at_r4 = out.verts[ci + 4].z;
    let at_r8 = out.verts[ci + 8].z;
    assert!(at_r2 > at_r4 && at_r4 > at_r8 && at_r8 > 0.0, "decay {at_r2} {at_r4} {at_r8}");
    assert!((at_r8 - k_of(8.0) / k_of(0.0)).abs() < 1e-9, "r=8 z={at_r8}");
    // Displacement is purely along +Z (dir): x/y untouched everywhere.
    for (o, m) in out.verts.iter().zip(mesh.verts.iter()) {
        assert_eq!(o.x, m.x);
        assert_eq!(o.y, m.y);
    }
}

#[test]
fn elastic_deform_bi_triscale_scale_twist_match_kelvinlet_formulas() {
    // Audit K11-Kelvinlet variants (Blender `kelvinlet.cc`):
    // `BKE_kelvinlet_grab_biscale` / `_grab_triscale` (formula 6 fade
    // families at rs, 2rs, 4rs) and RK4-integrated `_scale` (formula 16)
    // / `_twist` (formula 15).
    let n_dim = 21usize;
    let mut mesh = PolyMesh::new();
    for row in 0..n_dim {
        for col in 0..n_dim {
            mesh.add_vert(Vec3::new(col as f64 - 10.0, row as f64 - 10.0, 0.0));
        }
    }
    for row in 0..n_dim - 1 {
        for col in 0..n_dim - 1 {
            let a = row * n_dim + col;
            mesh.faces.push(crate::core::Face::new(
                smallvec::smallvec![a, a + 1, a + 1 + n_dim, a + n_dim],
                1,
                1,
            ));
        }
    }
    let center = Vec3::ZERO;
    let ci = 10 * n_dim + 10;
    let run = |variant: SculptElasticDeform, strength: f64| {
        deform_sculpt_ex(
            &mesh,
            SculptMode::ElasticDeform,
            center,
            2.0,
            strength,
            Vec3::Z,
            0,
            SculptParams {
                elastic_deform: variant,
                ..Default::default()
            },
            1,
        )
        .unwrap()
    };
    // Analytic formula-6 fades (a=1 scale, b=1/(4(1-nu)), nu=0.4).
    let b = 1.0f64 / (4.0 * 0.6);
    let kelvin_at = |r: f64, rs_i: f64| -> f64 {
        let re = (r * r + rs_i * rs_i).sqrt();
        (1.0 - b) / re + (b * r * r) / re.powi(3) + (rs_i * rs_i) / (2.0 * re.powi(3))
    };
    let kc = 2.0 * (3.0 - 2.0 * b);
    let fade_bi = |r: f64| -> f64 {
        let u = kelvin_at(r, 2.0) - kelvin_at(r, 4.0);
        u * kc / (1.0 / 2.0 - 1.0 / 4.0)
    };
    let fade_tri = |r: f64| -> f64 {
        let w1 = -((64.0 - 4.0) / (64.0 - 16.0));
        let w2 = (16.0 - 4.0) / (64.0 - 16.0);
        let u = kelvin_at(r, 2.0) + w1 * kelvin_at(r, 4.0) + w2 * kelvin_at(r, 8.0);
        let denom = 1.0 / 2.0 + w1 / 4.0 + w2 / 8.0;
        u * kc / denom
    };
    let grab = run(SculptElasticDeform::Grab, 1.0);
    let bi = run(SculptElasticDeform::GrabBiscale, 1.0);
    let tri = run(SculptElasticDeform::GrabTriscale, 1.0);
    // All grab variants displace the center by exactly `strength` (the
    // K(0) normalization convention shared with the Grab mode).
    for out in [&bi, &tri] {
        assert!((out.verts[ci].z - 1.0).abs() < 1e-12, "center z={}", out.verts[ci].z);
    }
    assert!((bi.verts[ci + 2].z - fade_bi(2.0) / fade_bi(0.0)).abs() < 1e-9);
    assert!((tri.verts[ci + 2].z - fade_tri(2.0) / fade_tri(0.0)).abs() < 1e-9);
    // Multi-scale fades are more compact than the single-scale tail.
    assert!(tri.verts[ci + 4].z < bi.verts[ci + 4].z && bi.verts[ci + 4].z < grab.verts[ci + 4].z);
    // Scale (formula 16): radial field, zero at the center, decaying.
    let scaled = run(SculptElasticDeform::Scale, 2.0);
    let disp2 = scaled.verts[ci + 2] - mesh.verts[ci + 2];
    assert!(disp2.x > 0.0 && disp2.y.abs() < 1e-12 && disp2.z.abs() < 1e-12, "scale outward: {disp2:?}");
    assert!((scaled.verts[ci] - mesh.verts[ci]).len() < 1e-12, "scale center fixed");
    let disp8 = scaled.verts[ci + 8] - mesh.verts[ci + 8];
    assert!(disp8.x > 0.0 && disp8.len() < disp2.len(), "scale decays: {} vs {}", disp8.len(), disp2.len());
    let scaled_neg = run(SculptElasticDeform::Scale, -2.0);
    assert!((scaled_neg.verts[ci + 2] - mesh.verts[ci + 2]).x < 0.0, "negative strength inverts scale");
    // Twist (formula 15): tangential field around the brush normal (+Z
    // on this flat grid), zero at the center, staying in plane.
    let twisted = run(SculptElasticDeform::Twist, 2.0);
    let tdisp = twisted.verts[ci + 2] - mesh.verts[ci + 2];
    assert!(tdisp.y > 0.0 && tdisp.z.abs() < 1e-12, "twist tangential: {tdisp:?}");
    assert!((twisted.verts[ci] - mesh.verts[ci]).len() < 1e-12, "twist center fixed");
}

#[test]
fn cloth_fold_xpbd_preserves_edges_and_matches_session() {
    // Audit K11-ClothFold (Blender `sculpt_cloth.cc`): local XPBD solve
    // with deformation anchors (sinusoidal pleats) + structural
    // distance constraints; verts outside the brush stay pinned.
    let n = 15usize;
    let mut mesh = PolyMesh::new();
    for r in 0..n {
        for c in 0..n {
            mesh.add_vert(Vec3::new(
                (c as f64 - 7.0) * 0.5,
                (r as f64 - 7.0) * 0.5,
                0.0,
            ));
        }
    }
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let a = r * n + c;
            mesh.faces.push(crate::mesh::Face::new(
                smallvec::smallvec![a, a + 1, a + n + 1, a + n],
                1,
                1,
            ));
        }
    }
    let center = Vec3::ZERO;
    let radius = 2.0;
    let strength = 0.35;
    let dir = Vec3::X;
    let out = deform_sculpt(&mesh, SculptMode::ClothFold, center, radius, strength, dir, 0, 1).unwrap();
    // Fold still forms out of plane inside the brush.
    let max_z = out.verts.iter().map(|v| v.z.abs()).fold(0.0f64, f64::max);
    assert!(max_z > 0.02, "cloth fold must displace out of plane: {max_z}");
    // Verts well outside the brush are pinned exactly.
    for (o, m) in out.verts.iter().zip(mesh.verts.iter()) {
        if (*m - center).len() > radius + 0.5 {
            assert_eq!(o, m, "outside verts must stay pinned");
        }
    }
    // Edge preservation: solver stretch vs the raw sinusoidal anchors.
    let tangent = Vec3::new(0.0, -1.0, 0.0);
    let freq = std::f64::consts::TAU * 2.5 / radius;
    let anchor = |p: Vec3| -> Vec3 {
        let d = (p - center).len();
        if d >= radius {
            return p;
        }
        let w = SculptFalloff::WendlandC2.evaluate(d, radius);
        p + Vec3::Z * (((p - center).dot(tangent) * freq).sin() * strength * w)
    };
    let mut edges = std::collections::BTreeSet::new();
    for f in &mesh.faces {
        for k in 0..f.verts.len() {
            let (a, b) = (f.verts[k], f.verts[(k + 1) % f.verts.len()]);
            edges.insert((a.min(b), a.max(b)));
        }
    }
    let max_stretch = |pos: &[Vec3]| -> f64 {
        edges
            .iter()
            .map(|&(a, b)| {
                let l0 = (mesh.verts[a] - mesh.verts[b]).len();
                ((pos[a] - pos[b]).len() / l0 - 1.0).abs()
            })
            .fold(0.0f64, f64::max)
    };
    let anchors: Vec<Vec3> = mesh.verts.iter().map(|&p| anchor(p)).collect();
    let solver_stretch = max_stretch(&out.verts);
    let anchor_stretch = max_stretch(&anchors);
    assert!(
        solver_stretch < anchor_stretch * 0.5,
        "XPBD projection must cut edge stretch: solver {solver_stretch} vs anchors {anchor_stretch}"
    );
    // Session path shares the same solver: fresh-session parity.
    let mut sess = SculptSession::new(mesh.clone(), radius);
    sess.apply_dab(SculptMode::ClothFold, center, radius, strength, dir, SculptParams::default(), 1)
        .unwrap();
    let sess_out = sess.into_mesh();
    for (i, (a, b)) in sess_out.verts.iter().zip(out.verts.iter()).enumerate() {
        assert!((*a - *b).len() < 1e-7, "session parity vert {i}: {a:?} vs {b:?}");
    }
}

#[test]
fn pose_bends_around_limb_perpendicular_axis() {
    let base = flat_strip();
    let out = deform_sculpt(
        &base,
        SculptMode::Pose,
        Vec3::new(0.0, 0.5, 0.0),
        3.0,
        1.2,
        Vec3::X,
        0,
        1,
    )
    .unwrap();
    // Limb along +X bends around axis limb x normal = -Y (old axis was the
    // normal, which would twist in-plane instead); the joint column stays
    // flat. Analytic oracle (audit K11-Pose, dynamic segments): the three
    // geodesic tiers are the strip columns, pivots at the column centroids
    // (0,0.5)/(1,0.5)/(2,0.5), and the tip vertex accumulates an equal
    // 1/3 share of its falloff angle about each pivot, in order.
    let rot = |p: Vec3, piv: Vec3, ang: f64| -> Vec3 {
        let rel = p - piv;
        let ax = Vec3::new(0.0, -1.0, 0.0);
        piv + rel * ang.cos() + ax.cross(rel) * ang.sin() + ax * (rel.dot(ax) * (1.0 - ang.cos()))
    };
    let w_tip =
        SculptFalloff::WendlandC2.evaluate((Vec3::new(2.0, 0.0, 0.0) - Vec3::new(0.0, 0.5, 0.0)).len(), 3.0);
    let ang = 1.2 * w_tip;
    let mut tip = Vec3::new(2.0, 0.0, 0.0);
    for piv in [Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0), Vec3::new(2.0, 0.5, 0.0)] {
        tip = rot(tip, piv, ang / 3.0);
    }
    assert!(
        (out.verts[2] - tip).len() < 1e-9,
        "tip {:?} != analytic {tip:?}",
        out.verts[2]
    );
    assert!(out.verts[2].z > 0.04, "tip bends upward: z={}", out.verts[2].z);
    assert!((out.verts[5].z - tip.z).abs() < 1e-9, "tip row1 z={}", out.verts[5].z);
    assert!(out.verts[0].z.abs() < 1e-9 && out.verts[3].z.abs() < 1e-9);
}

#[test]
fn pose_single_segment_region_rotates_full_angle_about_center() {
    // Audit K11-Pose distinguishing case: brush center at the strip end,
    // limb dir pointing away from the mesh, so every affected vertex has
    // geodesic coordinate g = 0 and the dynamic chain has ONE segment.
    // The old fixed-tier code rotated tier-0 verts by only 0.5*ang about
    // the first pivot; a single-segment chain must apply the full falloff
    // angle about the center pivot (Blender IKChain with one segment).
    let base = flat_strip();
    let center = Vec3::new(2.0, 0.5, 0.0);
    let out = deform_sculpt(&base, SculptMode::Pose, center, 3.0, 1.2, Vec3::X, 0, 1).unwrap();
    let w_tip = SculptFalloff::WendlandC2.evaluate((Vec3::new(0.0, 0.0, 0.0) - center).len(), 3.0);
    let theta = 1.2 * w_tip;
    // Rodrigues about axis (0,-1,0) at pivot=center for tip vertex (0,0,0):
    // rel = (-2,-0.5,0), axis.rel = 0.5, axis x rel = (0,0,-2).
    let rel = Vec3::new(-2.0, -0.5, 0.0);
    let ax = Vec3::new(0.0, -1.0, 0.0);
    let expected = center
        + rel * theta.cos()
        + ax.cross(rel) * theta.sin()
        + ax * (rel.dot(ax) * (1.0 - theta.cos()));
    assert!(
        (out.verts[0] - expected).len() < 1e-9,
        "far tip {:?} != analytic {expected:?}",
        out.verts[0]
    );
    // Distinguishes from the fixed-tier model (0.5*theta about center):
    // the single segment bends strictly further.
    assert!(
        out.verts[0].z < -2.0 * (theta / 2.0).sin(),
        "tip z={} must exceed fixed-tier 0.5-weight prediction",
        out.verts[0].z
    );
    // Root vertex on the pivot axis line through center stays put.
    assert!(out.verts[2].z.abs() < 1e-9 && out.verts[5].z.abs() < 1e-9);
}

#[test]
fn topology_slide_moves_along_best_aligned_edge() {
    let base = flat_strip();
    let out = deform_sculpt(
        &base,
        SculptMode::TopologySlide,
        Vec3::new(1.0, 0.5, 0.0),
        2.0,
        1.0,
        Vec3::X,
        0,
        1,
    )
    .unwrap();
    // Vertex (1,0) idx1: distance 0.5 from center -> Wendland w; slides along
    // its +X edge by edge_len * strength * w, staying in the plane.
    let w = SculptFalloff::WendlandC2.evaluate(0.5, 2.0);
    assert!((out.verts[1].x - (1.0 + w)).abs() < 1e-12, "slide x={}", out.verts[1].x);
    assert!(out.verts[1].z.abs() < 1e-12);
    // Vertex (0,0) has no +X-aligned downhill benefit beyond its edge to (1,0):
    // it also slides +X (best neighbor is (1,0)).
    assert!(out.verts[0].x > 0.0);
}

#[test]
fn surface_smooth_masks_by_facing_angle() {
    let base = make_sphere(1.0, 24, 12, 1);
    let center = Vec3::new(0.0, 1.0, 0.0);
    let out = deform_sculpt(&base, SculptMode::SurfaceSmooth, center, 2.5, 1.0, Vec3::Z, 0, 1).unwrap();
    // Back-facing vertices (y < -0.5 on the unit sphere) get zero displacement
    // from the angle mask despite being inside the brush radius.
    for (a, b) in out.verts.iter().zip(&base.verts) {
        if b.y < -0.5 {
            assert!((*a - *b).len() < 1e-9, "back-facing vert moved: {a:?} vs {b:?}");
        }
    }
    assert!(moved_any(&base, &out), "front-facing region still smooths");
}

#[test]
fn sculpt_topology_and_view_normal_automask_plus_layer_persistent_base() {
    use crate::core::model::primitives::make_box;
    // Two separate sheets only 0.2 apart along Z inside a radius=2.0 Grab brush:
    // topology_automask must sculpt only the connected sheet nearest `center`.
    let a = make_box(2.0, 2.0, 0.2, 1);
    let mut b = make_box(2.0, 2.0, 0.2, 1);
    let mut combined = a;
    let off_b = combined.verts.len();
    for v in &mut b.verts {
        v.z += 0.5;
        combined.verts.push(*v);
    }
    for f in &b.faces {
        let mut nf = f.clone();
        for vi in &mut nf.verts {
            *vi += off_b;
        }
        combined.faces.push(nf);
    }
    let topo_out = deform_sculpt_ex(
        &combined,
        SculptMode::Grab,
        Vec3::new(0.0, 0.0, 0.0),
        3.0,
        1.0,
        Vec3::X,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            topology_automask: true,
            ..Default::default()
        },
        2,
    )
    .unwrap();
    assert!(topo_out.verts[0].x > combined.verts[0].x + 0.5, "primary sheet must move");
    assert_eq!(topo_out.verts[off_b], combined.verts[off_b], "separate topological island must stay protected");

    // view_normal_automask protects vertices facing away from camera +Y.
    let sphere = make_sphere(1.0, 16, 10, 1);
    let view_out = deform_sculpt_ex(
        &sphere,
        SculptMode::Grab,
        Vec3::ZERO,
        5.0,
        1.0,
        Vec3::Z,
        0,
        SculptParams {
            falloff: SculptFalloff::Constant,
            view_normal: Some(Vec3::Y),
            view_normal_automask: 1.0,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    let front_move = sphere
        .verts
        .iter()
        .zip(&view_out.verts)
        .filter(|(p, _)| p.y > 0.7)
        .map(|(a, b)| (*b - *a).len())
        .fold(0.0f64, f64::max);
    let back_move = sphere
        .verts
        .iter()
        .zip(&view_out.verts)
        .filter(|(p, _)| p.y < -0.7)
        .map(|(a, b)| (*b - *a).len())
        .fold(0.0f64, f64::max);
    assert!(front_move > 0.5 && back_move < 1e-9, "front={front_move} back={back_move}");

    // MultiplaneScrape respects custom scrape_angle_deg.
    let s1 = deform_sculpt_ex(
        &sphere,
        SculptMode::MultiplaneScrape,
        Vec3::new(0.0, 0.0, 1.0),
        0.9,
        1.0,
        Vec3::X,
        0,
        SculptParams {
            scrape_angle_deg: 10.0,
            ..Default::default()
        },
        4,
    )
    .unwrap();
    let s2 = deform_sculpt_ex(
        &sphere,
        SculptMode::MultiplaneScrape,
        Vec3::new(0.0, 0.0, 1.0),
        0.9,
        1.0,
        Vec3::X,
        0,
        SculptParams {
            scrape_angle_deg: 60.0,
            ..Default::default()
        },
        5,
    )
    .unwrap();
    let max_diff = s1
        .verts
        .iter()
        .zip(&s2.verts)
        .map(|(u, v)| (*u - *v).len())
        .fold(0.0f64, f64::max);
    assert!(max_diff > 1e-3, "different scrape_angle_deg should differ: {max_diff}");

    // Persistent Layer height cap over overlapping stroke dabs in SculptSession.
    let mut sess = SculptSession::new(sphere.clone(), 0.5);
    for _ in 0..4 {
        sess.apply_dab(
            SculptMode::Layer,
            Vec3::new(0.0, 0.0, 1.0),
            0.8,
            0.25,
            Vec3::Z,
            SculptParams::default(),
            6,
        )
        .unwrap();
    }
    let layer_out = sess.into_mesh();
    let max_disp = layer_out
        .verts
        .iter()
        .zip(&sphere.verts)
        .map(|(a, b)| (*a - *b).len())
        .fold(0.0f64, f64::max);
    assert!(max_disp <= 0.25 + 1e-6, "persistent Layer plateau must cap at 0.25, got {max_disp}");
}

#[test]
fn simple_deform_bend_honors_limits_with_rigid_overhang() {
    let bar = crate::ops::subsurf::subsurf_catmull_clark(
        &crate::core::model::primitives::make_box(4.0, 0.5, 0.5, 1),
        2,
        1,
    );
    let out = deform_simple_opts(
        &bar,
        "bend",
        'z',
        90.0,
        0.0,
        0,
        &SimpleDeformOptions {
            limits: [0.25, 0.75],
            ..Default::default()
        },
        2,
    )
    .unwrap();
    let full = deform_simple_opts(&bar, "bend", 'z', 90.0, 0.0, 0, &SimpleDeformOptions::default(), 3).unwrap();
    assert!(out.verts.iter().all(|v| v.is_finite()));
    assert!(
        out.verts.iter().zip(&full.verts).any(|(a, b)| (*a - *b).len() > 1e-3),
        "bend limits=[0.25, 0.75] must differ from full-range bend"
    );
    // SculptSession parity for SlideRelax/Flatten negative strength + hardness.
    let mut s_sess = SculptSession::new(make_sphere(1.0, 24, 12, 1), 0.5);
    let moved = s_sess
        .apply_dab(
            SculptMode::SlideRelax,
            Vec3::new(0.0, 0.0, 1.0),
            0.7,
            -0.3,
            Vec3::Z,
            SculptParams {
                hardness: 0.5,
                ..Default::default()
            },
            4,
        )
        .unwrap();
    assert!(moved > 0, "SculptSession SlideRelax must honor negative strength + hardness");
}
