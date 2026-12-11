//! CSG boolean regression tests.
use super::prelude::*;
use super::*;

#[test]
fn point_in_tri_tolerance_is_a_distance_even_past_a_short_edge() {
    // A long sliver whose short edge, 1e-4 long, closes it at x = 1.
    let t = Tri::from_verts(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1e-4, 0.0),
        0,
        0,
        0,
        None,
    )
    .unwrap();
    assert!(point_in_tri_3d(Vec3::new(0.999, 0.5e-4, 0.0), &t));
    // 1e-4 past the short edge, within the wedge of the long ones: outside.
    assert!(!point_in_tri_3d(Vec3::new(1.0001, 0.5e-4, 0.0), &t));
    // 1e-3 past its sharp corner, within 1e-7 of both long edges' lines: outside.
    assert!(!point_in_tri_3d(Vec3::new(-1e-3, -0.5e-7, 0.0), &t));
    // Within 1e-7 of an edge: in.
    assert!(
        point_in_tri_3d(Vec3::new(0.5, -0.5e-7, 0.0), &t)
            && point_in_tri_3d(Vec3::new(-0.5e-7, 0.0, 0.0), &t)
    );
}

#[test]
fn point_in_tri_exact_signs_both_windings() {
    // Kernel K7: projected orient2d signs must respect the triangle's own
    // orientation for both windings (normal +z here, -z below).
    for t in [
        Tri::from_verts(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0, 0, 0, None,
        )
        .unwrap(),
        Tri::from_verts(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            0, 0, 0, None,
        )
        .unwrap(),
    ] {
        assert!(point_in_tri_3d(Vec3::new(0.25, 0.25, 0.0), &t));
        assert!(point_in_tri_3d(Vec3::new(0.0, 0.5, 0.0), &t)); // on edge x=0
        assert!(point_in_tri_3d(Vec3::new(0.5, 0.5, 0.0), &t)); // on hypotenuse x+y=1
        assert!(!point_in_tri_3d(Vec3::new(-0.25, 0.25, 0.0), &t));
        assert!(!point_in_tri_3d(Vec3::new(0.75, 0.75, 0.0), &t));
    }
}

#[test]
fn actionable_bad_edge_pair_and_self_intersection_diagnostics() {
    // 1. Open box missing top face at z = +0.5 -> pinpoints centroid & coplanar plane
    let mut open_box = crate::primitives::make_box(2.0, 2.0, 1.0, 1);
    open_box
        .faces
        .retain(|f| !f.tags.iter().any(|t| t == "top"));
    let bad_diag = diagnose_bad_edges(&open_box).expect("open box must report bad edges");
    assert!(bad_diag.contains("at (0.000, 0.000, 0.500)"), "{bad_diag}");
    assert!(bad_diag.contains("coplanar at z=0.500"), "{bad_diag}");
    assert!(
        bad_diag.contains("extend cutter/overlap past z=0.500"),
        "{bad_diag}"
    );

    // Scene::set_part surfaces the diagnostic in InvariantViolation
    let mut scene = crate::scene::Scene::new();
    scene.strict_manifold = true;
    let err = scene.set_part("open", open_box).unwrap_err().to_string();
    assert!(err.contains("invariant violation on 'open'"), "{err}");
    assert!(err.contains("coplanar at z=0.500"), "{err}");

    // 2. Coplanar boolean pair detection
    let plate = crate::primitives::make_box(4.0, 2.0, 0.4, 1);
    let cutter = crate::primitives::make_cylinder(0.5, 0.4, 24, 2);
    let pair_diag = diagnose_boolean_pair(&plate, &cutter, BoolOp::Difference)
        .expect("coplanar caps must be diagnosed");
    assert!(
        pair_diag.contains("z=-0.200 (min)") && pair_diag.contains("z=0.200 (max)"),
        "{pair_diag}"
    );
    assert!(
        pair_diag.contains("extend cutter past coplanar face"),
        "{pair_diag}"
    );

    // 3. Self-intersecting mesh witness coordinates in Scene::set_part (folded 3-ring loft passes through bottom)
    let sq = vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut pinched =
        crate::primitives::make_loft(&[(0.0, sq.clone()), (1.0, sq.clone()), (2.0, sq)], 4, 2)
            .expect("loft builds 3-ring box");
    for v in &mut pinched.verts {
        if v.z > 1.5 {
            v.z = -0.5;
        }
    }
    let (ov, witness) = check_self_intersections_with_witness(&pinched, SELF_INTERSECTION_BUDGET);
    assert_eq!(ov, OverlapCheck::Overlap);
    let pt = witness.expect("expected self-intersection witness point");
    assert!(
        pt.is_finite() && pt.len() < 2.0,
        "unexpected witness {pt:?}"
    );
    let err2 = scene.set_part("pinched", pinched).unwrap_err().to_string();
    assert!(
        err2.contains("self-intersecting surface") && err2.contains("near ("),
        "{err2}"
    );
}
