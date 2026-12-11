use super::*;
use crate::core::model::primitives::make_sphere;

fn moved_any(a: &PolyMesh, b: &PolyMesh) -> bool {
    a.verts
        .iter()
        .zip(b.verts.iter())
        .any(|(x, y)| (*x - *y).len() > 1e-6)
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

    // Mask paints alpha near the brush center only.
    let masked = deform_sculpt(&base, SculptMode::Mask, top, 0.8, 1.0, Vec3::ZERO, 0, 13).unwrap();
    let any_masked = masked
        .faces
        .iter()
        .any(|f| f.colors.iter().any(|c| c[3] > 0.5));
    assert!(any_masked, "mask brush must paint alpha near the top");

    // FaceSets colors the whole connected component one color.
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
    assert!(faced.faces.iter().all(|f| !f.colors.is_empty()));
    let first_color = faced.faces[0].colors[0];
    assert!(faced
        .faces
        .iter()
        .all(|f| f.colors.iter().all(|c| *c == first_color)));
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

    // Draw vector displacement moves along +X near the top.
    let dvd = deform_sculpt(
        &base,
        SculptMode::DrawVectorDisplacement,
        top,
        0.8,
        0.3,
        Vec3::X,
        0,
        26,
    )
    .unwrap();
    assert!(moved_any(&base, &dvd));
    let top_vert = dvd
        .verts
        .iter()
        .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
        .unwrap();
    assert!(
        top_vert.x > 0.05,
        "top verts displaced toward +X: {top_vert:?}"
    );

    // Enhance details / multires eraser / smear move verts on a displaced sphere.
    let displaced_base =
        deform_sculpt(&base, SculptMode::Inflate, top, 1.2, 0.2, Vec3::ZERO, 0, 27).unwrap();
    for (mode, seed) in [
        (SculptMode::EnhanceDetails, 28),
        (SculptMode::MultiresDisplacementEraser, 29),
        (SculptMode::MultiresDisplacementSmear, 30),
    ] {
        let out = deform_sculpt(&displaced_base, mode, top, 1.0, 0.7, Vec3::X, 0, seed).unwrap();
        assert!(moved_any(&displaced_base, &out), "{mode:?} must move verts");
    }

    // Scene project flattens toward the brush plane (verts near top move in Y toward center plane y=1... plane through top perpendicular Y: y values shrink toward 1 from above-side verts).
    let projected = deform_sculpt(
        &base,
        SculptMode::SceneProject,
        top,
        1.2,
        1.0,
        Vec3::Y,
        0,
        31,
    )
    .unwrap();
    assert!(moved_any(&base, &projected));

    // SmoothMask blurs painted alpha: after Mask, SmoothMask spreads alpha to neighbors.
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
    let max_alpha_before = masked
        .faces
        .iter()
        .flat_map(|f| f.colors.iter())
        .map(|c| c[3])
        .fold(0.0f32, f32::max);
    let nonzero_before = masked
        .faces
        .iter()
        .filter(|f| f.colors.iter().any(|c| c[3] > 0.01))
        .count();
    let nonzero_after = smoothed
        .faces
        .iter()
        .filter(|f| f.colors.iter().any(|c| c[3] > 0.01))
        .count();
    assert!(max_alpha_before > 0.5);
    assert!(
        nonzero_after >= nonzero_before,
        "smooth mask spreads alpha: {nonzero_before} -> {nonzero_after}"
    );
}
