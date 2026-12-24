use super::*;
use crate::Material;
use crate::core::primitives::make_box;

#[test]
fn exact_boolean_rejects_palette_overflow_instead_of_aliasing_mat_ids() {
    let mut a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 1);
    b.verts.iter_mut().for_each(|v| v.x += 1.0);
    a.materials = (0..40_000)
        .map(|i| Material {
            name: format!("a{i}"),
            ..Default::default()
        })
        .collect();
    b.materials = (0..40_000)
        .map(|i| Material {
            name: format!("b{i}"),
            ..Default::default()
        })
        .collect();
    for f in &mut b.faces {
        f.mat_id = 39_999;
    }
    let err = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).unwrap_err();
    assert!(err.contains("65535"), "unexpected error: {err}");
}

#[test]
fn arrange_plane_pinched_holes_drop_no_cells() {
    fn pt(x: i64, y: i64) -> ExactPt2 {
        ExactPt2 {
            u: BigRat::from_i64(x),
            v: BigRat::from_i64(y),
        }
    }
    fn segs_of(polys: &[&[(i64, i64)]]) -> Vec<(ExactPt2, ExactPt2)> {
        let mut out = Vec::new();
        for poly in polys {
            for w in poly.windows(2) {
                out.push((pt(w[0].0, w[0].1), pt(w[1].0, w[1].1)));
            }
            let n = poly.len();
            out.push((pt(poly[n - 1].0, poly[n - 1].1), pt(poly[0].0, poly[0].1)));
        }
        out
    }
    let outer: &[(i64, i64)] = &[(0, 0), (4, 0), (4, 4), (0, 4)];
    let cases: Vec<(&str, Vec<(ExactPt2, ExactPt2)>, usize)> = vec![
        (
            "control-hole",
            segs_of(&[outer, &[(1, 1), (1, 3), (3, 3), (3, 1)]]),
            2,
        ),
        (
            "shared-edge-hole",
            segs_of(&[outer, &[(0, 1), (2, 1), (2, 3), (0, 3)]]),
            2,
        ),
        (
            "vertex-on-outer-hole",
            segs_of(&[outer, &[(2, 0), (3, 2), (1, 2)]]),
            2,
        ),
        (
            "base-on-outer-hole",
            segs_of(&[outer, &[(1, 0), (3, 2), (3, 0)]]),
            2,
        ),
        (
            "two-holes-column",
            segs_of(&[outer, &[(1, 2), (1, 3), (3, 3), (3, 2)], &[(1, 0), (1, 1), (3, 1), (3, 0)]]),
            3,
        ),
    ];
    for (name, segs, expect) in &cases {
        let (cells, dropped) = arrange_plane_2d(segs.clone(), Vec::new());
        assert!(!dropped, "{name}: no cell may be dropped");
        assert_eq!(cells.len(), *expect, "{name}: bounded face count");
    }
}

#[test]
fn exact_disjoint_intersect_empty_ok_union_nonempty() {
    let a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 10.0;
    }
    let inter = imesh_boolean_op(&a, &b, BoolOp::Intersect, 1, false, false).unwrap();
    assert!(inter.faces.is_empty(), "disjoint intersect is legitimately empty");
    let union = imesh_boolean_op(&a, &b, BoolOp::Union, 1, false, false).unwrap();
    assert!(!union.faces.is_empty(), "disjoint union keeps both shells");
}
