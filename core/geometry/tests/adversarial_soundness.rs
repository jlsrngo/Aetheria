
use geometry::core::boolean::{
    check_overlapping_components, check_self_intersections, OverlapCheck, SELF_INTERSECTION_BUDGET,
};
use geometry::core::curves::{eval_nurbs_3d, make_sweep_advanced};
use geometry::core::deform::{deform_lattice, deform_simple};
use geometry::core::invariants::MeshInvariants;
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::ops::shell_solid;
use geometry::core::primitives::{make_box, make_cylinder, make_sphere, make_sweep};
use geometry::core::remesh::{bisect_mesh, remesh_voxel};
use geometry::core::Scene;
use std::time::Instant;

fn add_tet(m: &mut PolyMesh, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
    let base = m.verts.len();
    for p in [a, b, c, d] {
        m.add_vert(p);
    }
    let flip = (b - a).cross(c - a).dot(d - a) > 0.0;
    let tris = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];
    for t in tris {
        let (i, j, k) = if flip { (t[0], t[2], t[1]) } else { (t[0], t[1], t[2]) };
        m.add_face(vec![base + i, base + j, base + k], 0, None);
    }
}

fn append_mesh(dst: &mut PolyMesh, src: &PolyMesh) {
    let base = dst.verts.len();
    for &v in &src.verts {
        dst.add_vert(v);
    }
    for f in &src.faces {
        let verts: Vec<usize> = f.verts.iter().map(|&vi| base + vi).collect();
        dst.add_face(verts, 0, None);
    }
}


#[test]
fn pinch_vertex_two_tetrahedra_detected_as_non_manifold() {
    let mut m = PolyMesh::new();
    let v0 = m.add_vert(Vec3::ZERO);

    let a1 = m.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let b1 = m.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let c1 = m.add_vert(Vec3::new(0.0, 0.0, 1.0));
    m.add_face(vec![v0, c1, b1], 0, None);
    m.add_face(vec![v0, a1, c1], 0, None);
    m.add_face(vec![v0, b1, a1], 0, None);
    m.add_face(vec![a1, b1, c1], 0, None);

    let a2 = m.add_vert(Vec3::new(-1.0, 0.0, 0.0));
    let b2 = m.add_vert(Vec3::new(0.0, -1.0, 0.0));
    let c2 = m.add_vert(Vec3::new(0.0, 0.0, -1.0));
    m.add_face(vec![v0, b2, c2], 0, None);
    m.add_face(vec![v0, c2, a2], 0, None);
    m.add_face(vec![v0, a2, b2], 0, None);
    m.add_face(vec![a2, c2, b2], 0, None);

    let inv = MeshInvariants::compute(&m);
    assert_eq!(inv.non_manifold_edges, 0, "all edges have degree 2");
    assert_eq!(inv.boundary_edges, 0, "no boundary edges");
    assert!(inv.consistent_winding, "winding is consistent on every edge");
    assert_eq!(inv.non_manifold_verts, 1, "shared apex must be flagged as 1 pinch vertex: {inv:?}");
    assert!(!inv.watertight, "pinched mesh must not be reported watertight");
    assert!(!inv.is_valid_solid(), "pinched mesh must fail is_valid_solid()");

    let mut s = Scene::new();
    s.strict_manifold = true;
    assert!(s.set_part("pinched_tets", m).is_err());
}

#[test]
fn pinch_vertex_two_cubes_sharing_corner_detected_as_non_manifold() {
    let mut c1 = make_box(1.0, 1.0, 1.0, 1);
    c1.translate(Vec3::new(0.5, 0.5, 0.5));
    let mut c2 = make_box(1.0, 1.0, 1.0, 2);
    c2.translate(Vec3::new(-0.5, -0.5, -0.5));

    let shared_v = c1
        .verts
        .iter()
        .position(|v| v.len() < 1e-9)
        .expect("c1 has a corner at origin");
    let c2_origin = c2
        .verts
        .iter()
        .position(|v| v.len() < 1e-9)
        .expect("c2 has a corner at origin");

    let mut idx_map = vec![0usize; c2.verts.len()];
    for (i, &p) in c2.verts.iter().enumerate() {
        idx_map[i] = if i == c2_origin { shared_v } else { c1.add_vert(p) };
    }
    for f in &c2.faces {
        let verts: Vec<usize> = f.verts.iter().map(|&vi| idx_map[vi]).collect();
        c1.add_face(verts, 0, None);
    }

    let inv = MeshInvariants::compute(&c1);
    assert_eq!(inv.non_manifold_edges, 0);
    assert_eq!(inv.boundary_edges, 0);
    assert_eq!(inv.non_manifold_verts, 1, "shared cube corner must be flagged: {inv:?}");
    assert!(!inv.watertight);
    assert!(!inv.is_valid_solid());

    let mut disjoint = make_box(1.0, 1.0, 1.0, 1);
    let mut far = make_box(1.0, 1.0, 1.0, 2);
    far.translate(Vec3::new(5.0, 0.0, 0.0));
    append_mesh(&mut disjoint, &far);
    let dinv = MeshInvariants::compute(&disjoint);
    assert_eq!(dinv.non_manifold_verts, 0);
    assert!(dinv.is_valid_solid(), "disjoint cubes must remain valid: {dinv:?}");
}


#[test]
fn malformed_deserialized_mesh_oob_indices_never_panics() {
    let valid = make_box(1.0, 1.0, 1.0, 1);
    let mut val: serde_json::Value = serde_json::to_value(&valid).unwrap();
    val["faces"][0]["verts"][2] = serde_json::json!(9999);
    let malformed: PolyMesh = serde_json::from_value(val).unwrap();

    let inv = MeshInvariants::compute(&malformed);
    assert!(!inv.watertight, "OOB face index must not be watertight: {inv:?}");
    assert!(!inv.consistent_winding, "OOB face index must fail consistent_winding: {inv:?}");
    assert!(!inv.is_valid_solid(), "OOB face index must fail is_valid_solid: {inv:?}");
    assert!(inv.degenerate_faces >= 1);

    let mut empty_verts = PolyMesh::new();
    empty_verts.add_face(vec![0, 1, 2, 3], 0, None);
    let inv2 = MeshInvariants::compute(&empty_verts);
    assert!(!inv2.watertight);
    assert!(!inv2.consistent_winding);
    assert!(!inv2.is_valid_solid());

    let mut boundary_oob = PolyMesh::new();
    boundary_oob.add_vert(Vec3::new(0.0, 0.0, 0.0));
    boundary_oob.add_vert(Vec3::new(1.0, 0.0, 0.0));
    boundary_oob.add_vert(Vec3::new(0.0, 1.0, 0.0));
    boundary_oob.add_face(vec![0, 1, 3], 0, None);
    let inv3 = MeshInvariants::compute(&boundary_oob);
    assert!(!inv3.watertight);
    assert!(!inv3.is_valid_solid());
}


#[test]
fn bvh_exponentially_skewed_centroids_no_stack_overflow() {
    let handle = std::thread::Builder::new()
        .name("bvh-skew-test".into())
        .stack_size(256 * 1024)
        .spawn(|| {
            let mut m_pow2 = PolyMesh::new();
            for k in 0..500i32 {
                let x = 2.0_f64.powi(k);
                let s = 0.05 * x;
                let base = m_pow2.verts.len();
                m_pow2.add_vert(Vec3::new(x, 0.0, 0.0));
                m_pow2.add_vert(Vec3::new(x + s, 0.0, 0.0));
                m_pow2.add_vert(Vec3::new(x, s, 0.0));
                m_pow2.add_face(vec![base, base + 1, base + 2], 0, None);
            }
            assert_eq!(
                check_self_intersections(&m_pow2, SELF_INTERSECTION_BUDGET),
                OverlapCheck::Clear,
                "500 disjoint 2^k triangles must clear cleanly without stack overflow"
            );

            let mut m_tets = PolyMesh::new();
            let mut x = 1.0_f64;
            for _ in 0..500 {
                let s = 0.02 * x;
                add_tet(
                    &mut m_tets,
                    Vec3::new(x, 0.0, 0.0),
                    Vec3::new(x + s, 0.0, 0.0),
                    Vec3::new(x, s, 0.0),
                    Vec3::new(x, 0.0, s),
                );
                x *= 1.5;
            }
            assert_eq!(
                check_overlapping_components(&m_tets),
                OverlapCheck::Clear,
                "500 exponentially skewed disjoint tetrahedra must clear"
            );

            add_tet(
                &mut m_tets,
                Vec3::new(1.005, 0.005, -0.01),
                Vec3::new(1.015, 0.005, -0.01),
                Vec3::new(1.005, 0.015, -0.01),
                Vec3::new(1.005, 0.005, 0.03),
            );
            assert_eq!(
                check_overlapping_components(&m_tets),
                OverlapCheck::Overlap,
                "overlapping tet among exponentially skewed components must still be detected"
            );
        })
        .expect("spawn thread");

    handle.join().expect("BVH build must not overflow stack on exponentially skewed centroids");
}


fn balanced_pm45_fin_mesh(n_per_dir: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let l = 10.0;
    let w = (0.25 * l * 0.5 / n_per_dir as f64).min(0.0005);
    for k in 0..n_per_dir {
        let c = k as f64 * (l * 0.5 / n_per_dir as f64);
        add_tet(
            &mut m,
            Vec3::new(c, 0.0, 0.0),
            Vec3::new(c + w, 0.0, 0.0),
            Vec3::new(c + l, l, 0.0),
            Vec3::new(c, 0.0, w),
        );
        add_tet(
            &mut m,
            Vec3::new(c, l, 1.0),
            Vec3::new(c + w, l, 1.0),
            Vec3::new(c + l, 0.0, 1.0),
            Vec3::new(c, l, 1.0 + w),
        );
    }
    m
}

#[test]
fn balanced_pm45_diagonal_fins_clear_and_detect_overlap() {
    let mut fins = balanced_pm45_fin_mesh(5000);
    let t0 = Instant::now();
    let r = check_overlapping_components(&fins);
    let dt = t0.elapsed().as_secs_f64();
    assert_eq!(
        r,
        OverlapCheck::Clear,
        "balanced +/-45 deg disjoint fins must return Clear, not Unverified (took {dt:.3}s)"
    );
    let limit = if cfg!(debug_assertions) { 10.0 } else { 2.0 };
    assert!(dt < limit, "balanced +/-45 deg fins took {dt:.2}s (limit {limit:.1}s)");

    add_tet(
        &mut fins,
        Vec3::new(4.0, 6.0, -0.5),
        Vec3::new(4.2, 6.0, -0.5),
        Vec3::new(9.0, 2.0, 0.5),
        Vec3::new(4.0, 6.2, -0.5),
    );
    assert_eq!(
        check_overlapping_components(&fins),
        OverlapCheck::Overlap,
        "crossing fin in balanced +/-45 deg layout must return Overlap"
    );
}


#[test]
fn micro_scale_nested_boxes_and_self_intersections_detected() {
    for &scale in &[1e-4, 1e-6, 1e-8] {
        let mut nested = make_box(scale, scale, scale, 1);
        let inner = make_box(0.5 * scale, 0.5 * scale, 0.5 * scale, 2);
        append_mesh(&mut nested, &inner);
        assert_eq!(
            check_overlapping_components(&nested),
            OverlapCheck::Overlap,
            "nested positive boxes at scale={scale:e} must be detected as Overlap, not Clear"
        );

        let mut far_nested = nested.clone();
        far_nested.translate(Vec3::new(100.0, -50.0, 25.0));
        assert_eq!(
            check_overlapping_components(&far_nested),
            OverlapCheck::Overlap,
            "far-translated nested boxes at scale={scale:e} must be detected as Overlap"
        );

        let mut apart = make_box(scale, scale, scale, 1);
        let mut other = make_box(scale, scale, scale, 2);
        other.translate(Vec3::new(3.0 * scale, 0.0, 0.0));
        append_mesh(&mut apart, &other);
        assert_eq!(
            check_overlapping_components(&apart),
            OverlapCheck::Clear,
            "disjoint micro-scale boxes at scale={scale:e} must be Clear"
        );
    }

    let outer_micro = make_box(1e-4, 1e-4, 1e-4, 1);
    let shelled_micro = shell_solid(&outer_micro, 1e-5, false, 2).expect("micro shell succeeds");
    assert_eq!(
        check_overlapping_components(&shelled_micro),
        OverlapCheck::Clear,
        "valid 1e-4 m closed shell with negative inner cavity must stay Clear"
    );

    let s = 1e-4;
    let mut self_x = make_box(s, s, s, 1);
    let i0 = self_x.add_vert(Vec3::new(-2.0 * s, 0.0, 0.0));
    let i1 = self_x.add_vert(Vec3::new(2.0 * s, 0.0, 0.0));
    let i2 = self_x.add_vert(Vec3::new(0.0, 2.0 * s, 0.0));
    self_x.add_face(vec![i0, i1, i2], 99, None);
    assert_eq!(
        check_self_intersections(&self_x, SELF_INTERSECTION_BUDGET),
        OverlapCheck::Overlap,
        "1e-4 m self-intersecting geometry must be detected as Overlap"
    );
}


fn assert_valid_positive_solid(label: &str, m: &PolyMesh) {
    let inv = MeshInvariants::compute(m);
    assert!(
        inv.is_valid_solid()
            && inv.watertight
            && inv.consistent_winding
            && inv.non_manifold_edges == 0
            && inv.non_manifold_verts == 0
            && inv.boundary_edges == 0
            && inv.nan_verts == 0
            && inv.signed_volume > 0.0,
        "{label} failed solid invariants: {inv:?}"
    );
}

#[test]
fn under_fuzzed_ops_produce_valid_watertight_solids() {
    let box_m = make_box(2.0, 1.5, 1.0, 1);
    let rv_box = remesh_voxel(&box_m, 0.2, 2).expect("remesh_voxel on box");
    assert_valid_positive_solid("remesh_voxel(box)", &rv_box);

    let sph = make_sphere(1.0, 16, 12, 3);
    let rv_sph = remesh_voxel(&sph, 0.18, 4).expect("remesh_voxel on sphere");
    assert_valid_positive_solid("remesh_voxel(sphere)", &rv_sph);

    let cyl = make_cylinder(0.8, 2.0, 24, 5);
    let bi_z = bisect_mesh(&cyl, Vec3::Z, 0.25, false, 6).expect("bisect_mesh Z");
    assert_valid_positive_solid("bisect_mesh(Z)", &bi_z);

    let bi_oblique = bisect_mesh(&box_m, Vec3::new(1.0, 1.0, 0.5), 0.1, true, 7)
        .expect("bisect_mesh oblique");
    assert_valid_positive_solid("bisect_mesh(oblique)", &bi_oblique);

    let bar = make_box(0.5, 0.5, 3.0, 8);
    let bent = deform_simple(&bar, "bend", 'z', 45.0, 0.0, 12, 9).expect("deform bend");
    assert_valid_positive_solid("deform_simple(bend)", &bent);

    let twisted = deform_simple(&bar, "twist", 'z', 90.0, 0.0, 12, 10).expect("deform twist");
    assert_valid_positive_solid("deform_simple(twist)", &twisted);

    let tapered = deform_simple(&bar, "taper", 'z', 0.0, 0.4, 8, 11).expect("deform taper");
    assert_valid_positive_solid("deform_simple(taper)", &tapered);

    let corners = [
        Vec3::new(-1.0, -0.75, -0.5),
        Vec3::new(1.0, -0.75, -0.5),
        Vec3::new(-1.0, 0.75, -0.5),
        Vec3::new(1.0, 0.75, -0.5),
        Vec3::new(-0.6, -0.5, 0.8),
        Vec3::new(0.8, -0.5, 0.9),
        Vec3::new(-0.6, 0.5, 0.8),
        Vec3::new(0.8, 0.5, 0.9),
    ];
    let ffd = deform_lattice(&box_m, &corners, 12).expect("deform_lattice");
    assert_valid_positive_solid("deform_lattice", &ffd);

    let ctrl = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.5, 0.2),
        Vec3::new(2.0, -0.4, 1.0),
        Vec3::new(3.0, 0.3, 1.8),
        Vec3::new(4.0, 0.0, 2.0),
    ];
    let weights = vec![1.0, 1.5, 0.8, 1.2, 1.0];
    let path = eval_nurbs_3d(&ctrl, Some(&weights), 3, 20).expect("eval_nurbs_3d");
    assert_eq!(path.len(), 21);

    let profile = [
        (-0.15, -0.10),
        (0.15, -0.10),
        (0.15, 0.10),
        (-0.15, 0.10),
    ];
    let sw = make_sweep(&profile, &path, false, 13).expect("make_sweep along NURBS");
    assert_valid_positive_solid("eval_nurbs_3d + make_sweep", &sw);

    let sw_adv = make_sweep_advanced(&profile, &path, 0.6, 60.0, false, 14)
        .expect("make_sweep_advanced along NURBS");
    assert_valid_positive_solid("eval_nurbs_3d + make_sweep_advanced", &sw_adv);
}
