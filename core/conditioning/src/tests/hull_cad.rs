use crate::cad::{align_principal, flatten_base, simplify_planar};
use crate::hull::decompose_convex_hulls;
use crate::mesh::{generate_scan_fixture, PbrMaterial};
use crate::physics::compute_physics_report;
use crate::repair::{
    fill_holes, fix_normals, normalize, prune_components, rotate_euler, weld,
};

#[test]
fn concave_arch_convex_decomposition_dramatically_reduces_concavity() {
    let mut m = generate_scan_fixture("arch", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, None, true, true);

    let single = decompose_convex_hulls(&m, 1, 0.01, 32);
    let multi = decompose_convex_hulls(&m, 6, 0.05, 32);

    assert!(
        single.concavity_ratio > 0.35,
        "single hull on U-arch must have large concavity: {}",
        single.concavity_ratio
    );
    assert!(
        multi.hulls.len() >= 3,
        "U-arch should split into >=3 hulls, got {}",
        multi.hulls.len()
    );
    assert!(
        multi.concavity_ratio < single.concavity_ratio * 0.35,
        "multi-hull decomposition must slash concavity: single={:.3} vs multi={:.3}",
        single.concavity_ratio,
        multi.concavity_ratio
    );
}

#[test]
fn rotated_arch_pca_decomposition_beats_axis_only_bounds() {
    let mut m = generate_scan_fixture("arch", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    // Rotate arch 45° around Z and 25° around X so doorway is completely off-axis!
    rotate_euler(&mut m, 25.0, 0.0, 45.0);
    normalize(&mut m, Some(2.0), true, true);

    let single = decompose_convex_hulls(&m, 1, 0.01, 32);
    let multi = decompose_convex_hulls(&m, 6, 0.06, 32);
    assert!(multi.hulls.len() >= 3);
    assert!(
        multi.concavity_ratio < single.concavity_ratio * 0.45,
        "PCA splits on rotated arch must slash concavity: single={:.3} vs multi={:.3}",
        single.concavity_ratio,
        multi.concavity_ratio
    );
}

#[test]
fn scan_to_cad_align_principal_snaps_tilted_part_and_pca_organic() {
    let mut bx = generate_scan_fixture("crate", 3, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut bx, 1e-5);
    fix_normals(&mut bx);
    let bb0 = bx.aabb();
    let sz0 = bb0.size();
    for v in &mut bx.verts {
        v.x = ((v.x - bb0.min.x) / sz0.x - 0.5) * 2.0;
        v.y = ((v.y - bb0.min.y) / sz0.y - 0.5) * 1.0;
        v.z = ((v.z - bb0.min.z) / sz0.z - 0.5) * 0.5;
    }
    let orig_vol = bx.stats().signed_volume;
    // Tilt arbitrarily off-axis!
    rotate_euler(&mut bx, 22.0, -14.0, 37.0);
    assert!(bx.aabb().size().z > 0.8, "tilted box AABB must be inflated");

    let rep = align_principal(&mut bx, "z", "auto");
    assert_eq!(rep.method, "faces");
    assert!(
        rep.axis_aligned_area_ratio > 0.999,
        "aligned ratio={}",
        rep.axis_aligned_area_ratio
    );
    let sz1 = bx.aabb().size();
    assert!(
        (sz1.x - 2.0).abs() < 1e-3 && (sz1.y - 1.0).abs() < 1e-3 && (sz1.z - 0.5).abs() < 1e-3,
        "aligned size={:?}",
        sz1
    );
    let st = bx.stats();
    assert!(st.watertight);
    assert!((st.signed_volume - orig_vol).abs() < 1e-5);

    // PCA fallback mode on organic statue preserves volume & watertightness
    let mut st_m = generate_scan_fixture("statue", 5, 0.005, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut st_m, 1e-4);
    fix_normals(&mut st_m);
    let svol = st_m.stats().signed_volume;
    rotate_euler(&mut st_m, 18.0, -12.0, 35.0);
    let rep_pca = align_principal(&mut st_m, "z", "pca");
    assert_eq!(rep_pca.method, "pca");
    assert!(rep_pca.rotation_deg > 10.0);
    assert!(st_m.stats().watertight);
    assert!((st_m.stats().signed_volume - svol).abs() < 1e-4);
}

#[test]
fn scan_to_cad_flatten_base_makes_round_statue_flat_and_stable() {
    let mut m = generate_scan_fixture("statue", 5, 0.006, 2, 2, 0.1, 1.0).unwrap();
    weld(&mut m, 1e-4);
    prune_components(&mut m, Some(1), 0.01);
    fix_normals(&mut m);
    fill_holes(&mut m, 64);
    normalize(&mut m, Some(1.6), true, true);
    // Rounded noisy statue bottom starts statically unstable on a point contact!
    assert!(!compute_physics_report(&m, Some(2700.0), None).stable);

    let cap_tris = flatten_base(&mut m, 0.04, None);
    assert!(cap_tris >= 4, "expected flat base cap tris, got {cap_tris}");
    let st = m.stats();
    assert!(
        st.watertight,
        "flatten_base must stay watertight: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );
    assert!(
        st.grounded,
        "flatten_base must ground min.z == 0, got {}",
        st.bbox.min.z
    );
    let flat_verts = m.verts.iter().filter(|v| v.z.abs() < 1e-9).count();
    assert!(
        flat_verts >= 6,
        "expected >=6 dead-flat z=0 base vertices, got {flat_verts}"
    );
    let phys = compute_physics_report(&m, Some(2700.0), None);
    assert!(
        phys.stable,
        "flattened statue must be statically stable, margin={}",
        phys.support_margin
    );
    assert!(
        phys.support_margin > 0.05,
        "expected positive support margin, got {}",
        phys.support_margin
    );
}

#[test]
fn scan_to_cad_simplify_planar_collapses_subdivided_box_to_12_exact_tris() {
    // 1) Heavily subdivided flat box -> exact 12 CAD triangles, 0.000% volume error!
    let mut bx = generate_scan_fixture("crate", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut bx, 1e-5);
    fix_normals(&mut bx);
    let orig_tris = bx.tris.len();
    let orig_vol = bx.stats().signed_volume;
    let orig_sz = bx.aabb().size();
    assert!(
        orig_tris >= 200,
        "expected >=200 subdivided box tris, got {orig_tris}"
    );

    let removed = simplify_planar(&mut bx, 2.0, 1e-4);
    assert!(removed > 180);
    let st = bx.stats();
    assert_eq!(
        st.tris, 12,
        "subdivided flat box should collapse to exact 12 CAD tris, got {}",
        st.tris
    );
    assert!(
        st.watertight,
        "simplify_planar must preserve watertightness"
    );
    assert!(
        (st.signed_volume - orig_vol).abs() < 1e-6,
        "volume drifted: {} vs {}",
        st.signed_volume,
        orig_vol
    );
    let sz = bx.aabb().size();
    assert!(
        (sz.x - orig_sz.x).abs() < 1e-6
            && (sz.y - orig_sz.y).abs() < 1e-6
            && (sz.z - orig_sz.z).abs() < 1e-6
    );

    // 2) Multi-material box preserves material seam cleanly without fusing materials!
    let mut mb = generate_scan_fixture("crate", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut mb, 1e-5);
    fix_normals(&mut mb);
    mb.materials = vec![
        PbrMaterial {
            name: "mat_a".into(),
            ..Default::default()
        },
        PbrMaterial {
            name: "mat_b".into(),
            ..Default::default()
        },
    ];
    let mid_z = mb.aabb().center().z;
    mb.tri_mat = mb
        .tris
        .iter()
        .map(|&t| {
            let cz = (mb.verts[t[0]].z + mb.verts[t[1]].z + mb.verts[t[2]].z) / 3.0;
            if cz < mid_z {
                0u16
            } else {
                1u16
            }
        })
        .collect();
    let mb_orig_tris = mb.tris.len();
    simplify_planar(&mut mb, 2.0, 1e-4);
    assert!(mb.stats().watertight);
    assert_eq!(mb.used_material_count(), 2);
    assert!(
        mb.tris.len() < mb_orig_tris / 3,
        "multi-material flat box should simplify strongly: {} -> {}",
        mb_orig_tris,
        mb.tris.len()
    );
}

