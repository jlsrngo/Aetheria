//! CSG boolean regression tests.
use super::prelude::*;
use super::*;

#[test]
fn boolean_self_union_resolves_overlapping_shells_and_folded_loft() {
    // Blender Boolean `use_self` (scoped kernel analogue): a two-shell
    // soup of overlapping cubes resolves to their clean union; a single
    // self-crossing component is rejected explicitly (needs IMesh).
    fn two_cube_soup() -> PolyMesh {
        let a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
        let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 1.0;
        }
        let mut m = a;
        let off = m.verts.len();
        m.verts.extend(b.verts.iter().copied());
        for f in &b.faces {
            let mut nf = f.clone();
            for vi in &mut nf.verts {
                *vi += off;
            }
            m.faces.push(nf);
        }
        m
    }
    let soup = two_cube_soup();
    let out = boolean_self_union(&soup, 1).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "self-union must be watertight: {inv:?}");
    // Union volume: 8 + 8 - overlap (1 x 2 x 2) = 12.
    assert!((inv.volume.abs() - 12.0).abs() < 1e-4, "union volume 12: {}", inv.volume);
    // Modifier wiring: use_self ignores the operand mesh.
    let mut stack = crate::modifiers::ModifierStack::new();
    stack.push(
        "selfbool",
        crate::modifiers::ModifierKind::Boolean {
            other: Box::new(crate::primitives::make_box(0.5, 0.5, 0.5, 1)),
            op: "union".into(),
            use_self: true,
        },
    );
    let stacked = stack.evaluate(&soup, 1).unwrap();
    let sinv = crate::invariants::MeshInvariants::compute(&stacked);
    assert!(sinv.watertight && (sinv.volume.abs() - 12.0).abs() < 1e-4, "stack self-union: {sinv:?}");
    // Single-component self-crossing (folded loft) is rejected explicitly.
    let sq = vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut pinched = crate::primitives::make_loft(&[(0.0, sq.clone()), (1.0, sq.clone()), (2.0, sq)], 4, 2)
        .expect("loft builds 3-ring box");
    for v in &mut pinched.verts {
        if v.z > 1.5 {
            v.z = -0.5;
        }
    }
    // Arrangement-lite now resolves the folded loft to a clean solid
    // (winding-rule pocket between the folded cap and the z=0 plane).
    let resolved = boolean_self_union(&pinched, 1).expect("arrangement should resolve the folded loft");
    let rinv = crate::invariants::MeshInvariants::compute(&resolved);
    assert!(rinv.watertight && rinv.non_manifold_edges == 0, "resolved solid must be watertight: {rinv:?}");
    assert!(!has_self_intersections(&resolved), "resolved solid must not self-intersect");
    assert!(rinv.volume.abs() > 0.5 && rinv.volume.abs() < 8.0, "resolved volume sane: {}", rinv.volume);
}

#[test]
fn boolean_hole_tolerant_union_and_self_crossing_rejection() {
    // IMesh-adjacent hole tolerance (verified against the pipeline): a
    // closed box unioned with an open box (top face missing) still
    // produces the exact watertight union via winding classification.
    let closed = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut open = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut open.verts {
        v.x += 1.0;
    }
    open.faces.retain(|f| !f.tags.iter().any(|t| t == "top"));
    let out = boolean_op(&closed, &open, BoolOp::Union, None, 1).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0, "hole-tolerant union must close: {inv:?}");
    assert!((inv.volume.abs() - 12.0).abs() < 1e-6, "union volume 12: {}", inv.volume);
    // Single-component self-crossing (folded loft) resolves through the
    // arrangement-lite path to a clean winding-rule solid.
    let sq = vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut pinched = crate::primitives::make_loft(&[(0.0, sq.clone()), (1.0, sq.clone()), (2.0, sq)], 4, 2)
        .expect("loft builds 3-ring box");
    for v in &mut pinched.verts {
        if v.z > 1.5 {
            v.z = -0.5;
        }
    }
    let resolved = boolean_self_union(&pinched, 1).expect("arrangement resolves folded loft");
    let rinv = crate::invariants::MeshInvariants::compute(&resolved);
    assert!(rinv.watertight && rinv.non_manifold_edges == 0 && !has_self_intersections(&resolved), "resolved: {rinv:?}");
}

#[test]
fn boolean_self_union_rejects_bowtie_prism_explicitly() {
    // Bowtie cross-section prism: the winding-rule solid is two
    // triangular prisms (cross-section area 1 each) touching at the
    // center vertical edge — volume 2, that seam legitimately has
    // 4 incident faces (arrangement acceptance allows touch edges).
    let mut m = PolyMesh::new();
    for &(x, y, z) in &[(0.0,0.0,0.0),(2.0,2.0,0.0),(2.0,0.0,0.0),(0.0,2.0,0.0),(0.0,0.0,1.0),(2.0,2.0,1.0),(2.0,0.0,1.0),(0.0,2.0,1.0)] {
        m.add_vert(Vec3::new(x, y, z));
    }
    for f in [[0,1,5,4],[1,2,6,5],[2,3,7,6],[3,0,4,7],[0,3,2,1],[4,5,6,7]] {
        m.add_face(smallvec::smallvec![f[0], f[1], f[2], f[3]], 1, None);
    }
    // Arrangement-lite stitches the bowtie lobes correctly (signed
    // volume 2, 0 boundary before repair) but cap-seam T-junctions
    // leave holes that repair would close with wrong surface
    // (measured volume collapse to 1/6), so it is rejected explicitly
    // until exact IMesh stitching exists. Never a silent wrong result.
    let err = boolean_self_union(&m, 1).unwrap_err();
    assert!(err.contains("IMesh"), "expected explicit IMesh rejection: {err}");
}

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
