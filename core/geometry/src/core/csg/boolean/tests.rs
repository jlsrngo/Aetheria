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
            solver: "auto".into(),
            collection: Vec::new(),
            material_mode: "transfer".into(),
            hole_tolerant: false,
            double_threshold: 1e-6,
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
fn boolean_self_union_resolves_bowtie_prism_via_exact_imesh() {
    // Bowtie cross-section prism: the winding-rule solid is two
    // triangular prisms (cross-section area 1 each) touching at the
    // center vertical edge (1,1,0)-(1,1,1) — exact volume 2.0, zero
    // boundary edges, zero self-intersections, and the touching seam
    // legitimately has 4 incident faces.
    let mut m = PolyMesh::new();
    for &(x, y, z) in &[(0.0,0.0,0.0),(2.0,2.0,0.0),(2.0,0.0,0.0),(0.0,2.0,0.0),(0.0,0.0,1.0),(2.0,2.0,1.0),(2.0,0.0,1.0),(0.0,2.0,1.0)] {
        m.add_vert(Vec3::new(x, y, z));
    }
    for f in [[0,1,5,4],[1,2,6,5],[2,3,7,6],[3,0,4,7],[0,3,2,1],[4,5,6,7]] {
        m.add_face(smallvec::smallvec![f[0], f[1], f[2], f[3]], 1, None);
    }
    let resolved = boolean_self_union(&m, 1).expect("exact IMesh arrangement must resolve coplanar bowtie prism");
    let inv = crate::invariants::MeshInvariants::compute(&resolved);
    assert_eq!(inv.boundary_edges, 0, "bowtie resolved must have 0 boundary edges: {inv:?}");
    assert!(!has_self_intersections(&resolved), "bowtie resolved must not self-intersect");
    assert!(
        (inv.volume.abs() - 2.0).abs() < 1e-9,
        "bowtie resolved exact volume must be 2.0, got {}",
        inv.volume
    );
    // Every edge must have degree 2 (manifold) or 4 (center touching seam).
    let mut counts: std::collections::BTreeMap<(usize, usize), usize> = std::collections::BTreeMap::new();
    for f in &resolved.faces {
        for k in 0..f.verts.len() {
            let a = f.verts[k];
            let b = f.verts[(k + 1) % f.verts.len()];
            *counts.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
        }
    }
    assert!(counts.values().all(|&c| c == 2 || c == 4), "unexpected edge degrees: {counts:?}");
    assert!(counts.values().any(|&c| c == 4), "expected 4-face center seam edge");
}

#[test]
fn imesh_exact_coplanar_two_operand_and_face_hole_boolean() {
    // 1. Two coplanar boxes sharing z = [-1, 1] and y = [-1, 1], overlapping on x in [0, 1].
    let a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    let u = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).expect("exact coplanar union");
    let uinv = crate::invariants::MeshInvariants::compute(&u);
    assert!(uinv.watertight && uinv.non_manifold_edges == 0 && !has_self_intersections(&u), "union: {uinv:?}");
    assert!((uinv.volume - 12.0).abs() < 1e-9, "union volume 12, got {}", uinv.volume);

    let d = imesh_boolean_op(&a, &b, BoolOp::Difference, 1, false, false).expect("exact coplanar difference");
    let dinv = crate::invariants::MeshInvariants::compute(&d);
    assert!(dinv.watertight && dinv.non_manifold_edges == 0 && !has_self_intersections(&d), "diff: {dinv:?}");
    assert!((dinv.volume - 4.0).abs() < 1e-9, "diff volume 4, got {}", dinv.volume);

    let i = imesh_boolean_op(&a, &b, BoolOp::Intersect, 1, false, false).expect("exact coplanar intersect");
    let iinv = crate::invariants::MeshInvariants::compute(&i);
    assert!(iinv.watertight && iinv.non_manifold_edges == 0 && !has_self_intersections(&i), "intersect: {iinv:?}");
    assert!((iinv.volume - 4.0).abs() < 1e-9, "intersect volume 4, got {}", iinv.volume);

    // 2. Square tube punched cleanly through the center of a coplanar plate
    //    (exercises 2D planar hole-to-outer bridging on both z = ±1 caps).
    let plate = crate::primitives::make_box(4.0, 4.0, 2.0, 1);
    let punch = crate::primitives::make_box(1.0, 1.0, 2.0, 1);
    let holed = imesh_boolean_op(&plate, &punch, BoolOp::Difference, 1, false, false).expect("exact coplanar through-hole difference");
    let hinv = crate::invariants::MeshInvariants::compute(&holed);
    assert!(hinv.watertight && hinv.non_manifold_edges == 0 && !has_self_intersections(&holed), "holed: {hinv:?}");
    // Volume = (4*4 - 1*1) * 2 = 30.0.
    assert!((hinv.volume - 30.0).abs() < 1e-9, "holed plate volume 30, got {}", hinv.volume);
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

#[test]
fn imesh_boolean_op_handles_dense_meshes_beyond_2000_tris() {
    // 180 disjoint 1x1x1 cubes (12 tris each = 2160 tris) unioned against an
    // overlapping bar (12 tris) => 2172 combined tris (> old 2000-tri cap),
    // exercising sweep-binning across separated spatial planes in <1s.
    let mut a = PolyMesh::new();
    for k in 0..180usize {
        let bx = crate::primitives::make_box(0.5, 0.5, 0.5, 1);
        let base_v = a.verts.len();
        let ox = (k as f64) * 1.0;
        for v in bx.verts {
            a.add_vert(v + Vec3::new(ox, 0.0, 0.0));
        }
        for f in bx.faces {
            a.add_face(
                f.verts
                    .into_iter()
                    .map(|i| i + base_v)
                    .collect::<smallvec::SmallVec<[usize; 4]>>(),
                1,
                None,
            );
        }
    }
    let mut b = crate::primitives::make_box(2.0, 0.5, 0.5, 1);
    for v in &mut b.verts {
        v.x += 0.5;
    }
    let u = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).expect(">2000-tri union must succeed");
    let inv = crate::invariants::MeshInvariants::compute(&u);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    // Cubes 0 and 1 at x=0 and x=1 (each 0.5^3=0.125) are absorbed into [-0.5, 1.5]x0.5x0.5 (vol 0.5)
    // plus remaining 178 disjoint cubes (178 * 0.125 = 22.25) => total volume 22.75.
    assert!((inv.volume - 22.75).abs() < 1e-6, "expected 22.75, got {}", inv.volume);
}

#[test]
fn geo01_exact_solver_preserves_coplanar_volume_identities() {
    // GEO-01 oracle: this quantized cyl/cyl pair is E4 corpus idx 4, where
    // the Auto chain drifts (measured rel identity error 4.75e-5 from
    // tolerance snapping / perturbation fallbacks). The opt-in Exact solver
    // must preserve |U| + |I| = |A| + |B| and |D| = |A| - |I| to 1e-9.
    fn vol(m: &PolyMesh) -> f64 {
        if m.faces.is_empty() {
            0.0
        } else {
            crate::invariants::MeshInvariants::compute(m).volume
        }
    }
    fn ok_topo(m: &PolyMesh) -> bool {
        if m.faces.is_empty() {
            return true;
        }
        let i = crate::invariants::MeshInvariants::compute(m);
        i.watertight
            && i.consistent_winding
            && i.non_manifold_edges == 0
            && i.boundary_edges == 0
            && i.nan_verts == 0
    }

    let a = crate::primitives::make_cylinder(0.25, 1.0, 32, 1);
    let mut b = crate::primitives::make_cylinder(0.5, 1.25, 32, 1);
    b.translate(Vec3::new(-0.75, 0.0, -0.25));
    let (va, vb) = (vol(&a), vol(&b));

    let u = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 2, BoolSolver::Exact, false, false).unwrap();
    let d = boolean_op_with_solver(&a, &b, BoolOp::Difference, None, 2, BoolSolver::Exact, false, false).unwrap();
    let i = boolean_op_with_solver(&a, &b, BoolOp::Intersect, None, 2, BoolSolver::Exact, false, false).unwrap();
    assert!(ok_topo(&u) && ok_topo(&d) && ok_topo(&i), "exact results must be clean solids");

    let (vu, vd, vi) = (vol(&u), vol(&d), vol(&i));
    let rel_ui = (vu + vi - va - vb).abs() / (va + vb).max(1e-9);
    let rel_d = (vd - (va - vi)).abs() / (va + vb).max(1e-9);
    assert!(rel_ui <= 1e-9, "exact union/intersect identity drifted: {rel_ui:.2e} > 1e-9");
    assert!(rel_d <= 1e-9, "exact difference identity drifted: {rel_d:.2e} > 1e-9");
}

#[test]
fn exact_boolean_hole_tolerant_flag_controls_watertight_assumption() {
    // Audit B6 residual: hole tolerance was implicit (auto-detected
    // closed-cycle vs f64 winding fallback). Blender exposes it as
    // watertight = !hole_tolerant: off forces the watertight solver
    // (open operands error explicitly), on uses the tolerant fallback.
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    a.faces.remove(0); // open shell: no longer closed-cycle
    // Operand B encloses A's missing top face, so the tolerant union
    // closes up (B's outer surface) instead of inheriting the hole.
    let mut b = crate::primitives::make_box(3.0, 3.0, 3.0, 1);
    for v in &mut b.verts {
        v.z += 0.5;
    }
    let strict = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false);
    assert!(
        strict.is_err(),
        "non-watertight operand without hole_tolerant must error, got Ok"
    );
    let tolerant = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, true)
        .expect("hole-tolerant exact union on open operand");
    assert!(!tolerant.faces.is_empty());
    // Closed operands are unaffected by the flag.
    let closed_a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    assert!(imesh_boolean_op(&closed_a, &b, BoolOp::Union, 1, false, false).is_ok());
}

#[test]
fn exact_boolean_nan_operand_errors_instead_of_panicking() {
    // Audit B14 residual: exact arithmetic on non-finite coordinates
    // panicked (BigRat::from_f64 assert) instead of returning Err.
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    a.verts[0] = Vec3::new(f64::NAN, 0.0, 0.0);
    let b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let err = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).unwrap_err();
    assert!(err.contains("exact"), "got: {err}");
}

#[test]
fn exact_plate_three_punches_volume() {
    // Audit B16 guard: holes in an exact arrangement cell must bridge
    // (or the cell must fail visibly) — silently filling a hole changes
    // the volume by a full punch (~0.78).
    let plate = crate::primitives::make_box(4.0, 4.0, 1.0, 1);
    let mut operand = crate::primitives::make_cylinder(0.5, 2.0, 24, 1);
    for v in &mut operand.verts {
        v.x -= 1.2;
    }
    for (x, y) in [(0.2f64, 0.6f64), (1.2, -0.4)] {
        let mut c = crate::primitives::make_cylinder(0.5, 2.0, 24, 1);
        for v in &mut c.verts {
            v.x += x;
            v.y += y;
        }
        operand.append_mesh(&c);
    }
    let out = imesh_boolean_op(&plate, &operand, BoolOp::Difference, 1, false, false).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    // 16 - 3 * (24-gon area 0.7765 * height 1) = 13.670
    assert!(
        (inv.volume.abs() - 13.67).abs() < 0.05,
        "three-punch plate volume must be ~13.67, got {} (a filled hole adds ~0.78)",
        inv.volume
    );
}

#[test]
fn boolean_material_index_mode_keeps_base_palette() {
    // Audit B9 residual: Blender material_mode=Index keeps the base
    // palette (operand slots remap by material match / slot index),
    // while Transfer (default) appends operand palettes.
    use crate::Material;
    let mat = |name: &str| Material {
        name: name.to_string(),
        ..Default::default()
    };
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    a.materials = vec![mat("red")];
    b.materials = vec![mat("red"), mat("blue")];
    for f in &mut a.faces {
        f.mat_id = 0;
    }
    b.faces[0].mat_id = 0;
    for f in &mut b.faces[1..] {
        f.mat_id = 1;
    }
    let transfer = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 2, BoolSolver::Exact, false, false)
        .unwrap();
    assert_eq!(transfer.materials.len(), 3, "transfer appends operand palette");
    assert!(
        transfer.faces.iter().any(|f| f.mat_id == 2),
        "blue faces remap to appended slot"
    );
    let index = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 2, BoolSolver::Exact, true, false)
        .unwrap();
    assert_eq!(index.materials.len(), 1, "index mode keeps base palette only");
    assert!(
        index.faces.iter().all(|f| f.mat_id == 0),
        "index mode collapses operand slots to base"
    );
    // Float path agrees on palette policy.
    let index_f =
        boolean_op_with_solver(&a, &b, BoolOp::Union, None, 2, BoolSolver::Float, true, false).unwrap();
    assert_eq!(index_f.materials.len(), 1);
    assert!(index_f.faces.iter().all(|f| f.mat_id == 0));
}

#[test]
fn geo01_exact_solver_coplanar_box_difference_is_exact() {
    // Coplanar half-overlap difference of two 2x2x2 cubes: exact volume 4.
    let a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    let d = boolean_op_with_solver(&a, &b, BoolOp::Difference, None, 1, BoolSolver::Exact, false, false).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&d);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    assert!(
        (inv.volume - 4.0).abs() <= 1e-12,
        "exact coplanar difference volume must be 4, got {:.15}",
        inv.volume
    );
}

#[test]
fn auto_coplanar_difference_prefers_exact_volume() {
    // Audit B3 regression: Auto on a coplanar contact must defer to the
    // exact arrangement first (capped), not accept a perturbed float
    // result whose volume drifts by ~1e-4 relative.
    let a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    let d = boolean_op(&a, &b, BoolOp::Difference, None, 1).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&d);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    assert!(
        (inv.volume - 4.0).abs() <= 1e-9,
        "auto coplanar difference volume must be exact 4, got {:.15}",
        inv.volume
    );
}

#[test]
fn auto_geo01_pair_volume_identities_within_1e6() {
    // Audit B3 regression on the GEO-01 culprit pair (E4 corpus idx 4):
    // the Auto chain previously accepted a perturbed/snapped float
    // result with 4.75e-5 relative identity drift. Loose bound 1e-6
    // (exact path yields 1e-9; pure float yields ~5e-5).
    fn vol(m: &PolyMesh) -> f64 {
        if m.faces.is_empty() {
            0.0
        } else {
            crate::invariants::MeshInvariants::compute(m).volume
        }
    }
    let a = crate::primitives::make_cylinder(0.25, 1.0, 32, 1);
    let mut b = crate::primitives::make_cylinder(0.5, 1.25, 32, 1);
    b.translate(Vec3::new(-0.75, 0.0, -0.25));
    let (va, vb) = (vol(&a), vol(&b));
    let u = boolean_op(&a, &b, BoolOp::Union, None, 2).unwrap();
    let d = boolean_op(&a, &b, BoolOp::Difference, None, 2).unwrap();
    let i = boolean_op(&a, &b, BoolOp::Intersect, None, 2).unwrap();
    let (vu, vd, vi) = (vol(&u), vol(&d), vol(&i));
    let rel_ui = (vu + vi - va - vb).abs() / (va + vb).max(1e-9);
    let rel_d = (vd - (va - vi)).abs() / (va + vb).max(1e-9);
    assert!(rel_ui <= 1e-6, "auto union/intersect identity drifted: {rel_ui:.2e} > 1e-6");
    assert!(rel_d <= 1e-6, "auto difference identity drifted: {rel_d:.2e} > 1e-6");
}

#[test]
fn auto_boolean_dirty_result_is_explicit_error_not_ok() {
    // Audit B2 regression: a NaN-poisoned operand makes the float result
    // dirty with no valid fallback; Auto must return Err (Blender-style
    // explicit manifold failure), never Ok(dirty).
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    a.verts[0] = Vec3::new(f64::NAN, 0.0, 0.0);
    let b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let err = boolean_op(&a, &b, BoolOp::Difference, None, 1)
        .expect_err("dirty boolean must error, not return Ok(dirty)");
    assert!(
        err.contains("failed validation"),
        "expected explicit validation error, got: {err}"
    );
}

#[test]
fn exact_boolean_preserves_both_operand_materials() {
    // Audit B5 regression: exact results must carry per-face mat_id from
    // both operands (merged palette), not collapse everything to slot 0.
    // Audit REG-N10: real palettes — A has 1 material, B has 2 with its
    // faces on slot 1, so merged B faces must land on slot 2 of a
    // 3-entry palette (offset really applied, not dangling indices).
    let named = |name: &str| {
        let mut m = crate::mesh::Material::default();
        m.name = name.to_string();
        m
    };
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    a.materials = vec![named("A0")];
    for f in &mut a.faces {
        f.mat_id = 0;
    }
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    b.materials = vec![named("B0"), named("B1")];
    for v in &mut b.verts {
        v.x += 1.0;
    }
    for f in &mut b.faces {
        f.mat_id = 1;
    }
    let u = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 2, BoolSolver::Exact, false, false).unwrap();
    assert_eq!(u.materials.len(), 3, "B5: merged palette must be A(1) + B(2)");
    assert_eq!(u.materials[2].name, "B1", "B5: merged palette order A then B");
    assert!(
        u.faces.iter().any(|f| f.mat_id == 0),
        "B5: A-material faces must survive exact union"
    );
    assert!(
        u.faces.iter().any(|f| f.mat_id == 2),
        "B5: B faces must be remapped to merged slot 2 (got mat_ids {:?})",
        u.faces.iter().map(|f| f.mat_id).collect::<std::collections::BTreeSet<_>>()
    );
}

#[test]
fn exact_boolean_interpolates_source_corner_uvs() {
    // Audit B5 residual: exact arrangement must retain/interpolate source
    // corner UVs instead of emitting every generated triangle without UVs.
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    for f in &mut a.faces {
        f.uvs = f
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| [0.2 + i as f32 * 0.1, 0.3 + i as f32 * 0.1])
            .collect();
    }
    for f in &mut b.faces {
        f.uvs = f
            .verts
            .iter()
            .enumerate()
            .map(|(i, _)| [0.6 + i as f32 * 0.05, 0.1 + i as f32 * 0.05])
            .collect();
    }
    let out = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 1, BoolSolver::Exact, false, false).unwrap();
    assert!(
        out.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "B5: every exact-result face must retain a UV at each corner"
    );
    assert!(
        out.faces.iter().flat_map(|f| &f.uvs).all(|uv| uv[0].is_finite() && uv[1].is_finite()),
        "B5: exact-result UVs must stay finite"
    );
}

#[test]
fn exact_boolean_preserves_named_uv_layers() {
    // Audit B5 residual: exact arrangement must carry named UV layers from both
    // operands (Blender preserves multiple TEXCOORD_N; Rust currently drops all
    // but active layer). Batch 40 oracle: Blender Exact union preserves 2 UV
    // layers across 56 corners; Rust must match.
    let mut a = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    // Setup: A has active UV + "Layer1"; B has active UV + "Layer2".
    for f in &mut a.faces {
        f.uvs = vec![[0.1, 0.1]; f.verts.len()];
    }
    let mut a_layer1 = Vec::with_capacity(a.faces.len());
    for f in &a.faces {
        a_layer1.push(vec![[0.9, 0.9]; f.verts.len()]);
    }
    a.uv_layers.insert("Layer1".into(), a_layer1);
    for f in &mut b.faces {
        f.uvs = vec![[0.2, 0.2]; f.verts.len()];
    }
    let mut b_layer2 = Vec::with_capacity(b.faces.len());
    for f in &b.faces {
        b_layer2.push(vec![[0.8, 0.8]; f.verts.len()]);
    }
    b.uv_layers.insert("Layer2".into(), b_layer2);
    let out = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 1, BoolSolver::Exact, false, false).unwrap();
    assert!(
        out.uv_layers.contains_key("Layer1") && out.uv_layers.contains_key("Layer2"),
        "B5: exact-result must preserve named UV layers from both operands (got keys: {:?})",
        out.uv_layers.keys().collect::<Vec<_>>()
    );
    assert!(
        out.uv_layers.values().all(|layer| layer.len() == out.faces.len()),
        "B5: every named layer must have an entry per output face"
    );
}

#[test]
fn b4_thickness_heuristic_discards_valid_thin_intersect() {
    // Audit B4: thickness < 5e-4*b_ext + 1e-4 discards result as artifact.
    // Large cutter (10×10×10) intersect thin plate (2×2×0.1) fully inside
    // → valid 0.4 volume but thickness 2V/A ≈ 0.1 triggers heuristic.
    let plate = crate::core::primitives::make_box(2.0, 2.0, 0.1, 1);
    let cutter = crate::core::primitives::make_box(10.0, 10.0, 10.0, 1);
    let res = boolean_op(&plate, &cutter, BoolOp::Intersect, None, 1).unwrap();
    let vol = res.signed_volume().abs();
    assert!(
        vol > 0.35,
        "B4: thin plate intersect must preserve ~0.4 volume, got {vol} (heuristic discarded as empty)"
    );
    assert!(res.faces.len() > 0, "B4: result must have geometry");
}

#[test]
fn b6_hole_tolerant_flag_exposed() {
    // Audit B6: hole_tolerant explicit API exposure. Verify parameter
    // exists and is callable (actual winding vs parity semantics tested
    // elsewhere; this confirms the flag reached public API).
    let a = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let b = crate::core::primitives::make_box(1.0, 1.0, 1.0, 1);
    // Both flags must compile and run without panic
    let res_strict = super::ops::boolean_op_ex(&a, &b, BoolOp::Union, None, 1, false);
    let res_tolerant = super::ops::boolean_op_ex(&a, &b, BoolOp::Union, None, 1, true);
    assert!(res_strict.is_ok(), "B6: watertight case must succeed with hole_tolerant=false");
    assert!(res_tolerant.is_ok(), "B6: watertight case must succeed with hole_tolerant=true");
}

    #[test]
    fn b12_nested_operand_float_matches_exact_winding() {
        use crate::core::primitives::make_box;
        // AUDIT PROBE (temporary): B = outer box + inner box (same
        // winding) as one operand; A offset half-overlapping the inner
        // shell. Winding semantics: inner region is solid (wn=2), so
        // Union = outer box (64). Parity semantics leaves a cavity.
        let a = {
            let mut m = make_box(2.0, 2.0, 2.0, 1);
            for v in &mut m.verts { v.x += 1.0; }
            m
        };
        let mut b = make_box(4.0, 4.0, 4.0, 1);
        let inner = make_box(2.0, 2.0, 2.0, 1);
        b.append_mesh(&inner);
        let float_out = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 1, BoolSolver::Float, false, false).unwrap();
        let exact_out = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 1, BoolSolver::Exact, false, false).unwrap();
        let vf = crate::invariants::MeshInvariants::compute(&float_out).volume.abs();
        let ve = crate::invariants::MeshInvariants::compute(&exact_out).volume.abs();
        // Float result is clean-solid validated by the solver chain;
        // volume equality with exact is the B12 regression assert.
        assert!((ve - 64.0).abs() < 1e-6, "exact winding union volume: {ve}");
        assert!(
            (vf - ve).abs() < 1e-2,
            "float signed-crossing classification must match exact winding (micro-perturbation drift ~1e-4 rel allowed): float={vf} exact={ve}"
        );
    }

    #[test]
    fn slice_b_manifold_solver_pwn_coplanar_and_hollow_parity() {
        use crate::core::primitives::make_box;
        use crate::invariants::MeshInvariants;

        // B1 / B10: Manifold solver succeeds on clean closed 2-manifold boxes and rejects open shells.
        let mut a = make_box(2.0, 2.0, 2.0, 1);
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 1.0;
        }
        let m_out = boolean_op_with_solver(
            &a,
            &b,
            BoolOp::Union,
            None,
            1,
            BoolSolver::Manifold,
            false,
            false,
        )
        .unwrap();
        let minv = MeshInvariants::compute(&m_out);
        assert!(minv.watertight && minv.non_manifold_edges == 0);
        assert!((minv.volume.abs() - 12.0).abs() < 1e-6);

        let mut open = make_box(2.0, 2.0, 2.0, 1);
        open.faces.pop();
        let err = boolean_op_with_solver(
            &open,
            &b,
            BoolOp::Union,
            None,
            1,
            BoolSolver::Manifold,
            false,
            true,
        )
        .unwrap_err();
        assert!(err.contains("[CHECK] manifold boolean"), "got: {err}");

        // B7: mesh_is_pwn rejects even-degree non-PWN (inconsistent face orientation on an edge).
        let mut flipped = make_box(2.0, 2.0, 2.0, 1);
        flipped.faces[0].verts.reverse();
        assert!(!super::imesh::mesh_is_pwn(&flipped));
        let pwn_err = super::imesh::imesh_boolean_op(&flipped, &b, BoolOp::Union, 1, false, false)
            .unwrap_err();
        assert!(pwn_err.contains("PWN"), "got: {pwn_err}");

        // B3: Auto on coplanar touching boxes returns exact volume without perturbation drift!
        let coplanar_b = make_box(2.0, 2.0, 2.0, 1);
        for f in &mut a.faces {
            f.mat_id = 0;
        }
        let mut c2 = coplanar_b.clone();
        for v in &mut c2.verts {
            v.x += 1.0;
        }
        let auto_out = boolean_op(&a, &c2, BoolOp::Difference, None, 1).unwrap();
        let auto_vol = MeshInvariants::compute(&auto_out).volume.abs();
        assert!(
            (auto_vol - 4.0).abs() < 1e-7,
            "coplanar Auto diff must avoid perturbation drift: {auto_vol}"
        );

        // B12: Nested hollow shell (`inner.flip_winding()`) subtracts inner cavity (64 - 8 = 56).
        let mut hollow = make_box(4.0, 4.0, 4.0, 1);
        let mut cavity = make_box(2.0, 2.0, 2.0, 1);
        cavity.flip_winding();
        hollow.append_mesh(&cavity);
        let tiny_tool = make_box(0.5, 0.5, 0.5, 1);
        for solver in [BoolSolver::Exact, BoolSolver::Manifold, BoolSolver::Float] {
            let mut shifted = tiny_tool.clone();
            for v in &mut shifted.verts {
                v.x += 1.5;
            }
            let u = boolean_op_with_solver(&hollow, &shifted, BoolOp::Union, None, 1, solver, false, false)
                .unwrap();
            let vol = MeshInvariants::compute(&u).volume.abs();
            assert!((vol - 56.0).abs() < 1e-2, "solver={solver:?} hollow vol={vol}");
        }

        // B15: double_threshold validation & custom tolerance scaling.
        let bad_dt = boolean_op_opts(
            &a,
            &b,
            BoolOp::Union,
            None,
            1,
            BoolOptions {
                double_threshold: -1.0,
                ..BoolOptions::default()
            },
        )
        .unwrap_err();
        assert!(bad_dt.contains("double_threshold"), "got: {bad_dt}");
        let ok_dt = boolean_op_opts(
            &a,
            &b,
            BoolOp::Union,
            None,
            1,
            BoolOptions {
                solver: BoolSolver::Float,
                double_threshold: 1e-5,
                ..BoolOptions::default()
            },
        )
        .unwrap();
        assert!((MeshInvariants::compute(&ok_dt).volume.abs() - 12.0).abs() < 1e-2);
    }

    #[test]
    fn slice_b_b5_full_attribute_preservation_exact_and_float() {
        use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
        use crate::core::primitives::make_box;
        use crate::mesh::Material;

        let setup_mesh = |dx: f64, mat_name: &str, tag: &str, mask_val: f32, mask_name: &str| {
            let mut m = make_box(2.0, 2.0, 2.0, 1);
            for v in &mut m.verts {
                v.x += dx;
            }
            m.materials = vec![Material {
                name: mat_name.into(),
                ..Default::default()
            }];
            m.active_uv_layer = Some("UVMap".into());
            let mut layer2 = Vec::with_capacity(m.faces.len());
            for (fi, f) in m.faces.iter_mut().enumerate() {
                f.tags.push(tag.into());
                f.face_set = (dx as u32) + 3;
                f.uvs = (0..f.verts.len())
                    .map(|c| [c as f32 * 0.25, fi as f32 * 0.1])
                    .collect();
                f.colors = (0..f.verts.len())
                    .map(|c| [c as f32 * 0.2, 0.8, 0.4, 1.0])
                    .collect();
                f.corner_normals = vec![crate::math::Vec3::Y; f.verts.len()];
                layer2.push(
                    (0..f.verts.len())
                        .map(|c| [0.5 + c as f32 * 0.1, 0.25])
                        .collect(),
                );
            }
            m.uv_layers.insert("LightMap".into(), layer2);
            m.mark_sharp_faces(&[0]);
            m.sculpt_mask = vec![mask_val; m.verts.len()];
            m.set_vertex_crease(0, 0.75);
            m.uv_seams.insert(crate::core::model::mesh::edge_key(0, 1));
            m.set_named_attribute(NamedAttribute::new(
                mask_name,
                AttributeDomain::Point,
                AttributeStorage::Float(vec![mask_val as f64; m.verts.len()]),
            ))
            .unwrap();
            m
        };

        let a = setup_mesh(0.0, "MatA", "tag_a", 0.4, "custom_attr");
        let b = setup_mesh(1.0, "MatB", "tag_b", 0.9, "custom_attr");

        for solver in [BoolSolver::Exact, BoolSolver::Float] {
            let out = boolean_op_with_solver(&a, &b, BoolOp::Union, None, 1, solver, false, false)
                .unwrap();
            assert_eq!(out.materials.len(), 2, "solver={solver:?}");
            assert!(out.uv_layers.contains_key("LightMap"), "solver={solver:?}");
            assert!(!out.sharp_faces.is_empty(), "solver={solver:?}");
            assert_eq!(out.sculpt_mask.len(), out.verts.len(), "solver={solver:?}");
            assert!(out.named_attributes.get("custom_attr").is_some(), "solver={solver:?}");
            assert!(
                out.faces.iter().all(|f| f.colors.len() == f.verts.len()),
                "solver={solver:?} corner colors missing"
            );
            assert!(
                out.faces.iter().all(|f| f.corner_normals.len() == f.verts.len()),
                "solver={solver:?} corner normals missing"
            );
            if solver == BoolSolver::Exact {
                assert!(
                    out.faces.iter().any(|f| f.tags.iter().any(|t| t == "tag_b")),
                    "exact tags lost"
                );
                assert!(out.faces.iter().any(|f| f.face_set == 4), "exact face_set lost");
            }
        }
    }
