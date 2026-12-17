use crate::bvh::TriBvh;
use crate::io::{
    export_obj, export_usda, parse_obj,
};
use crate::local::{local_remesh, LocalRemeshOptions, LocalSelection};
use crate::math::Vec3;
use crate::mesh::{generate_scan_fixture, AssetState, Mesh, PbrMaterial};
use crate::quad::{quadrify_mesh, QuadOptions};
use crate::repair::{
    fix_normals, normalize, prune_components, weld,
};
use crate::subdiv::{subdivide_loop, SubdivOptions};
use crate::uv::unwrap_and_pack_uvs;
use crate::voxel::voxel_remesh;
use std::sync::Arc;

#[test]
fn voxel_remesh_eliminates_self_intersections_and_internal_cavities() {
    // Construct a pathological GenAI soup: two overlapping intersecting solids + an inverted
    // internal trapped cavity + 2 PBR materials!
    let mut s1 = generate_scan_fixture("statue", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut s1, 1e-4);
    fix_normals(&mut s1);
    normalize(&mut s1, Some(1.0), true, true);

    let mut s2 = generate_scan_fixture("crate", 3, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut s2, 1e-4);
    fix_normals(&mut s2);
    for v in &mut s2.verts {
        v.x = v.x * 0.55 + 0.25;
        v.y = v.y * 0.55 + 0.05;
        v.z = (v.z + 0.5) * 0.55 + 0.20;
    }

    // Trapped internal inverted cavity inside s1!
    let mut inner = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut inner, 1e-4);
    for v in &mut inner.verts {
        v.x *= 0.15;
        v.y *= 0.15;
        v.z = v.z * 0.15 + 0.50;
    }
    for t in &mut inner.tris {
        t.swap(1, 2); // inverted normals!
    }

    let mut soup = Mesh::new("genai_soup");
    soup.materials = vec![
        PbrMaterial {
            name: "body_clay".into(),
            ..Default::default()
        },
        PbrMaterial {
            name: "box_metal".into(),
            ..Default::default()
        },
    ];
    for (mid, part) in [(0u16, &s1), (1u16, &s2), (0u16, &inner)] {
        let base = soup.verts.len();
        soup.verts.extend_from_slice(&part.verts);
        for &t in &part.tris {
            soup.tris.push([base + t[0], base + t[1], base + t[2]]);
            soup.tri_mat.push(mid);
        }
    }

    let si_before = TriBvh::build(&soup).count_self_intersections(&soup, 100);
    assert!(
        si_before >= 10,
        "overlapping soup must start with self-intersections, got {si_before}"
    );
    assert_eq!(soup.stats().components, 3);

    // Voxel remesh turns it into a single watertight, 0-self-intersection outer manifold solid!
    voxel_remesh(&mut soup, 48, 2, true);
    let st = soup.stats();
    assert!(
        st.watertight,
        "voxel_remesh must produce watertight mesh: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );
    assert_eq!(
        st.components, 1,
        "internal trapped cavity must be erased -> 1 component, got {}",
        st.components
    );
    let si_after = TriBvh::build(&soup).count_self_intersections(&soup, 20);
    assert_eq!(
        si_after, 0,
        "voxel_remesh must eliminate all self-intersections, got {si_after}"
    );
    assert_eq!(
        soup.used_material_count(),
        2,
        "voxel_remesh must preserve multi-material assignments via BVH transfer"
    );
}

#[test]
fn quadrify_recovers_100pct_clean_quads_on_subdivided_crate_and_exports_obj_usda() {
    let mut m = generate_scan_fixture("crate", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.0), true, true);
    let orig_tris = m.tris.len();
    assert_eq!(orig_tris % 2, 0);

    let qr = quadrify_mesh(&m, QuadOptions::default());
    assert_eq!(
        qr.quads.len(),
        orig_tris / 2,
        "subdivided crate should pair 100% into quads"
    );
    assert_eq!(qr.residual_tris.len(), 0);
    assert!((qr.quad_tri_ratio - 1.0).abs() < 1e-9);
    assert!(
        qr.mean_angle_dev_deg < 0.5,
        "expected ~90° corners, got dev={:.2}°",
        qr.mean_angle_dev_deg
    );
    assert!(qr.angle_outliers_pct < 1e-6);
    assert!(qr.mean_dihedral_deg < 0.5);
    assert_eq!(qr.non_manifold_edges, 0);

    let asset = AssetState {
        mesh: m.clone(),
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: Some(Arc::new(qr)),
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };

    let obj = export_obj(&asset);
    let quad_lines = obj
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tri_lines = obj
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert_eq!(
        quad_lines,
        orig_tris / 2,
        "OBJ must emit native 4-vertex quad faces"
    );
    assert_eq!(tri_lines, 0);
    let rt = parse_obj(&obj, "quad_rt").unwrap();
    assert_eq!(
        rt.tris.len(),
        orig_tris,
        "OBJ quad roundtrip must preserve exact triangle count"
    );
    assert!(
        rt.stats().watertight,
        "re-triangulated quad OBJ must remain watertight"
    );

    let usda = export_usda(&asset, 1.0);
    assert!(
        usda.contains("int[] faceVertexCounts = [4, 4,"),
        "USDA must emit native quad faceVertexCounts"
    );
    assert!(
        !usda.contains("faceVertexCounts = [3"),
        "pure quad mesh should have no triangle counts in Visual"
    );
}

#[test]
fn quadrify_respects_uv_seams_materials_and_parts_and_handles_organic_meshes() {
    // Multi-part, multi-material, UV-packed assembly
    let mut c1 = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut c1, 1e-4);
    fix_normals(&mut c1);
    let mut c2 = c1.clone();
    for v in &mut c2.verts {
        v.x += 1.0; // touching face-to-face along x!
    }

    let mut asm = Mesh::new("asm");
    asm.materials = vec![
        PbrMaterial {
            name: "steel".into(),
            ..Default::default()
        },
        PbrMaterial {
            name: "brass".into(),
            ..Default::default()
        },
    ];
    asm.part_names = vec!["left_box".into(), "right_box".into()];
    for (pid, part) in [(0u16, &c1), (1u16, &c2)] {
        let base = asm.verts.len();
        asm.verts.extend_from_slice(&part.verts);
        for &t in &part.tris {
            asm.tris.push([base + t[0], base + t[1], base + t[2]]);
            asm.tri_mat.push(pid);
            asm.tri_part.push(pid);
        }
    }
    unwrap_and_pack_uvs(&mut asm, 45.0, 0.01);
    let qr = quadrify_mesh(&asm, QuadOptions::default());
    assert_eq!(qr.non_manifold_edges, 0);
    assert!(
        qr.quad_tri_ratio >= 0.99,
        "expected ~100% quad pairing on 2-part boxes, got {:.3}",
        qr.quad_tri_ratio
    );
    for q in &qr.quads {
        assert_eq!(asm.tri_part[q.src_tris[0]], asm.tri_part[q.src_tris[1]]);
        assert_eq!(asm.tri_mat[q.src_tris[0]], asm.tri_mat[q.src_tris[1]]);
    }

    let asset = AssetState {
        mesh: asm.clone(),
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: Some(Arc::new(qr)),
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let obj = export_obj(&asset);
    assert!(obj.contains("o left_box") && obj.contains("o right_box"));
    assert!(obj.contains("usemtl steel") && obj.contains("usemtl brass"));
    let quad_uv_lines = obj
        .lines()
        .filter(|l| l.starts_with("f ") && l.contains('/') && l.split_whitespace().count() == 5)
        .count();
    assert_eq!(quad_uv_lines, asm.tris.len() / 2);
    let rt = parse_obj(&obj, "asm_rt").unwrap();
    assert_eq!(rt.tris.len(), asm.tris.len());
    assert!(rt.has_uvs());
    assert_eq!(rt.used_part_count(), 2);

    let usda = export_usda(&asset, 1.0);
    assert!(
        usda.contains("def Xform \"left_box\"") && usda.contains("def Xform \"right_box\"")
    );
    assert!(usda.contains("int[] faceVertexCounts = [4, 4,"));
    assert!(usda.contains("texCoord2f[] primvars:st = ["));

    // Organic / curved fixtures (statue + arch)
    for kind in ["statue", "arch"] {
        let mut m = generate_scan_fixture(kind, 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
        weld(&mut m, 1e-4);
        fix_normals(&mut m);
        normalize(&mut m, Some(1.8), true, true);
        let q = quadrify_mesh(&m, QuadOptions::default());
        assert_eq!(
            q.non_manifold_edges, 0,
            "{kind} must have 0 non-manifold edges"
        );
        assert!(
            q.quad_tri_ratio >= 0.70,
            "{kind} quad_ratio too low: {:.3}",
            q.quad_tri_ratio
        );
        assert!(
            q.angle_outliers_pct <= 5.0,
            "{kind} AngOut% too high: {:.2}%",
            q.angle_outliers_pct
        );
    }
}

#[test]
fn quadrify_augmenting_path_recovers_full_matching_on_4_tri_strip() {
    // 4 planar triangles in a strip where middle pair (t1, t2) is slightly more square than
    // outer pairs, tempting naive greedy to pick (t1, t2) and leave t0 & t3 stranded.
    // Leaf peeling + augmenting path optimization must recover 2 quads (100% paired).
    let mut m = Mesh::new("strip");
    m.verts = vec![
        Vec3::new(0.0, 0.0, 0.0), // 0
        Vec3::new(1.0, 0.0, 0.0), // 1
        Vec3::new(2.0, 0.0, 0.0), // 2
        Vec3::new(0.1, 1.0, 0.0), // 3
        Vec3::new(1.0, 1.0, 0.0), // 4
        Vec3::new(1.9, 1.0, 0.0), // 5
    ];
    // t0=(0,1,3), t1=(1,4,3), t2=(1,2,4), t3=(2,5,4)
    m.tris = vec![[0, 1, 3], [1, 4, 3], [1, 2, 4], [2, 5, 4]];
    let qr = quadrify_mesh(&m, QuadOptions::default());
    assert_eq!(
        qr.quads.len(),
        2,
        "4-tri strip must match into 2 quads, got {}",
        qr.quads.len()
    );
    assert_eq!(qr.residual_tris.len(), 0);
    assert_eq!(qr.non_manifold_edges, 0);
}

#[test]
fn local_remesh_sphere_locks_k_preserves_uvs_and_achieves_100pct_ic() {
    let mut m = generate_scan_fixture("statue", 6, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.8), true, true);
    unwrap_and_pack_uvs(&mut m, 45.0, 0.01);
    m.colors = m
        .verts
        .iter()
        .map(|v| {
            [
                (v.x + 0.5) as f32,
                (v.y + 0.5) as f32,
                (v.z / 1.8) as f32,
                1.0,
            ]
        })
        .collect();

    // Snapshot faces & vertices far below z = 1.0 (guaranteed strictly inside K for sphere at z=1.55, r=0.28)
    let orig_verts = m.verts.clone();
    let orig_colors = m.colors.clone();
    let k_tris_snap: Vec<([usize; 3], [crate::math::Vec2; 3])> = m
        .tris
        .iter()
        .enumerate()
        .filter(|&(_, &t)| {
            m.verts[t[0]].z < 0.8 && m.verts[t[1]].z < 0.8 && m.verts[t[2]].z < 0.8
        })
        .map(|(ti, &t)| (t, m.uvs[ti]))
        .collect();
    assert!(k_tris_snap.len() > 80, "expected large protected K region");

    let rep = local_remesh(
        &mut m,
        &LocalRemeshOptions {
            selection: LocalSelection::Sphere {
                center: Vec3::new(0.0, 0.0, 1.55),
                radius: 0.28,
            },
            rings: 1,
            iters: 3,
            density: 1.8,
            ..Default::default()
        },
    );

    assert!(
        (rep.interface_completeness_pct - 100.0).abs() < 1e-6,
        "IC% must be 100%, got {:.2}%",
        rep.interface_completeness_pct
    );
    assert!(
        rep.interface_edges > 0,
        "expected non-empty seam between K and U"
    );
    assert!(rep.protected_faces >= k_tris_snap.len());
    assert!(
        rep.edited_faces_after > rep.band_faces + rep.interior_faces_before,
        "density=1.8 should locally refine U"
    );
    assert!(m.has_uvs(), "local_remesh must preserve UVs");
    assert!(m.has_colors(), "local_remesh must preserve vertex colors");
    let st = m.stats();
    assert!(
        st.watertight,
        "local_remesh must preserve watertightness: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );

    // Verify EVERY protected K triangle & vertex is bit-for-bit untouched (positions, UVs, colors)!
    for &(kt, kuv) in &k_tris_snap {
        let pos = m
            .tris
            .iter()
            .position(|&t| t == kt)
            .expect("protected K triangle must remain intact");
        for c in 0..3 {
            assert_eq!(m.verts[kt[c]].x, orig_verts[kt[c]].x);
            assert_eq!(m.verts[kt[c]].y, orig_verts[kt[c]].y);
            assert_eq!(m.verts[kt[c]].z, orig_verts[kt[c]].z);
            assert_eq!(m.colors[kt[c]], orig_colors[kt[c]]);
            assert_eq!(m.uvs[pos][c].x, kuv[c].x);
            assert_eq!(m.uvs[pos][c].y, kuv[c].y);
        }
    }
}

#[test]
fn local_remesh_holes_and_self_intersection_repair_preserve_k() {
    // 1. Local hole cap + refinement without touching K
    let mut m = generate_scan_fixture("statue", 6, 0.004, 3, 2, 0.1, 1.0).unwrap();
    weld(&mut m, 1e-4);
    prune_components(&mut m, Some(1), 0.01);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.8), true, true);
    assert!(!m.stats().watertight, "fixture must start with open holes");

    let rep = local_remesh(
        &mut m,
        &LocalRemeshOptions {
            selection: LocalSelection::Holes,
            rings: 1,
            iters: 3,
            fill_open_holes: true,
            ..Default::default()
        },
    );
    assert!(
        rep.holes_filled >= 3,
        "expected >=3 holes filled, got {}",
        rep.holes_filled
    );
    assert!((rep.interface_completeness_pct - 100.0).abs() < 1e-6);
    assert!(
        rep.protected_faces > 150,
        "majority of statue must remain locked in K, got {}",
        rep.protected_faces
    );
    let st = m.stats();
    assert!(
        st.watertight,
        "hole-repaired mesh must be watertight: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );

    // 2. Localized self-intersection poke on a subdivided crate -> untangled locally while K stays locked!
    let mut box_m = generate_scan_fixture("crate", 6, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut box_m, 1e-4);
    fix_normals(&mut box_m);
    normalize(&mut box_m, Some(1.0), true, true);
    // Find vertex closest to center of top face (0, 0, 1.0) and poke it deep down through the bottom!
    let top_vi = box_m
        .verts
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (**a - Vec3::new(0.0, 0.0, 1.0)).len_sq();
            let db = (**b - Vec3::new(0.0, 0.0, 1.0)).len_sq();
            da.partial_cmp(&db).unwrap()
        })
        .unwrap()
        .0;
    box_m.verts[top_vi] = Vec3::new(0.08, 0.05, -0.35); // pierces strictly through bottom face triangles!
    let si_before = TriBvh::build(&box_m).count_self_intersections(&box_m, 100);
    assert!(si_before > 0, "poked spike must create self-intersections");

    let si_rep = local_remesh(
        &mut box_m,
        &LocalRemeshOptions {
            selection: LocalSelection::SelfIntersections,
            rings: 1,
            iters: 6,
            smooth: 0.6,
            project: true,
            ..Default::default()
        },
    );
    let si_after = TriBvh::build(&box_m).count_self_intersections(&box_m, 100);
    assert_eq!(si_after, 0, "localized self-intersection spike should untangle to 0, got {si_after} (was {si_before})");
    assert!((si_rep.interface_completeness_pct - 100.0).abs() < 1e-6);
    assert!(
        si_rep.protected_faces > 200,
        "untouched box faces must remain frozen in K"
    );
    let bst = box_m.stats();
    assert!(
        bst.watertight,
        "untangled box must be watertight: B={} NM={} WC={} degen={}",
        bst.boundary_edges, bst.non_manifold_edges, bst.winding_conflicts, bst.degenerate_tris
    );
}

#[test]
fn subdivide_loop_shrinkage_compensation_preserves_volume_vertices_creases_and_uvs() {
    // 1. Compare classic Loop vs Deng & Ma shrinkage-compensated Loop on curved organic statue
    let mut base = generate_scan_fixture("statue", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut base, 1e-4);
    fix_normals(&mut base);
    normalize(&mut base, Some(1.8), true, true);
    unwrap_and_pack_uvs(&mut base, 45.0, 0.01);
    base.colors = vec![[0.8, 0.5, 0.2, 1.0]; base.verts.len()];
    base.materials = vec![PbrMaterial {
        name: "clay".into(),
        ..Default::default()
    }];
    base.tri_mat = vec![0u16; base.tris.len()];
    let orig_tris = base.tris.len();

    let mut classic = base.clone();
    let rep_classic = subdivide_loop(
        &mut classic,
        SubdivOptions {
            levels: 2,
            compensate: false,
            crease_angle_deg: None,
            wpi_iters: 12,
        },
    );

    let mut comp = base.clone();
    let rep_comp = subdivide_loop(
        &mut comp,
        SubdivOptions {
            levels: 2,
            compensate: true,
            crease_angle_deg: None,
            wpi_iters: 12,
        },
    );

    assert_eq!(comp.tris.len(), orig_tris * 16);
    assert!(
        comp.stats().watertight,
        "subdivided mesh must remain watertight"
    );
    assert!(comp.has_uvs(), "subdivide_loop must preserve UVs");
    assert!(
        comp.has_colors(),
        "subdivide_loop must preserve vertex colors"
    );
    assert!(
        comp.has_materials(),
        "subdivide_loop must preserve materials"
    );
    assert!(
        rep_comp.limit_residual < 1e-4,
        "WPI limit residual too large: {:.6}",
        rep_comp.limit_residual
    );
    assert!(
        rep_comp.mean_orig_disp < rep_classic.mean_orig_disp * 0.25,
        "compensated Loop must dramatically reduce vertex shrinkage: comp={:.5} vs classic={:.5}",
        rep_comp.mean_orig_disp, rep_classic.mean_orig_disp
    );
    // Bounding-box / silhouette height preservation (classic Loop contracts; compensated Loop preserves height)
    let classic_h_err = (classic.aabb().size().z - 1.8).abs();
    let comp_h_err = (comp.aabb().size().z - 1.8).abs();
    assert!(
        comp_h_err < classic_h_err * 0.35,
        "compensated Loop must preserve height/silhouette: comp_h_err={:.4}m vs classic_h_err={:.4}m",
        comp_h_err, classic_h_err
    );
    assert!(
        rep_classic.volume_after < rep_classic.volume_before * 0.92,
        "classic Loop should exhibit noticeable volume contraction"
    );
    assert!(
        rep_comp.volume_after >= rep_comp.volume_before * 0.98,
        "compensated Loop must eliminate volume contraction: before={:.4} after={:.4}",
        rep_comp.volume_before,
        rep_comp.volume_after
    );

    // 2. Sharp CAD crease preservation (`crease_angle_deg = Some(45.0)`) on a sharp cube!
    let mut cube = generate_scan_fixture("crate", 1, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut cube, 1e-4);
    fix_normals(&mut cube);
    normalize(&mut cube, Some(1.0), true, true);
    let cube_orig_tris = cube.tris.len();
    let c_rep = subdivide_loop(
        &mut cube,
        SubdivOptions {
            levels: 2,
            compensate: true,
            crease_angle_deg: Some(45.0),
            wpi_iters: 12,
        },
    );
    assert!(cube.stats().watertight);
    assert_eq!(cube.tris.len(), cube_orig_tris * 16);
    assert!(
        (c_rep.volume_after - c_rep.volume_before).abs() < 1e-4,
        "creased cube subdivision must preserve exact volume: before={:.5} after={:.5}",
        c_rep.volume_before,
        c_rep.volume_after
    );
}

#[test]
fn quadrify_field_aligned_retopo_and_all_quads_produce_clean_manifold_quads() {
    let mut m = generate_scan_fixture("statue", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.6), true, true);
    unwrap_and_pack_uvs(&mut m, 45.0, 0.01);

    // 1) Field-aligned retopo without midpoint split
    let mut m_retopo = m.clone();
    let qr_retopo = crate::quad::quadrify_retopo(
        &mut m_retopo,
        crate::quad::QuadOptions {
            retopo: true,
            all_quads: false,
            ..Default::default()
        },
    );
    assert!(
        qr_retopo.quad_tri_ratio >= 0.70,
        "expected >=70% quad pairing after retopo, got {:.2}",
        qr_retopo.quad_tri_ratio
    );
    assert_eq!(qr_retopo.non_manifold_edges, 0);
    assert!(
        m_retopo.stats().watertight,
        "field-aligned retopo must stay watertight"
    );

    // 2) Full 100% all-quad midpoint retopology
    let mut m_all = m.clone();
    let qr_all = crate::quad::quadrify_retopo(
        &mut m_all,
        crate::quad::QuadOptions {
            retopo: true,
            all_quads: true,
            ..Default::default()
        },
    );
    assert_eq!(
        qr_all.residual_tris.len(),
        0,
        "all_quads must eliminate every residual triangle"
    );
    assert!((qr_all.quad_face_ratio - 1.0).abs() < 1e-9);
    assert_eq!(qr_all.non_manifold_edges, 0);
    assert!(
        m_all.stats().watertight,
        "all_quads mesh must stay watertight"
    );
    assert!(m_all.has_uvs(), "all_quads must preserve UVs");
}

fn grid_plane_mesh(n: usize) -> Mesh {
    // n x n points in z=0, spacing 1, CCW triangles.
    let mut m = Mesh::new("grid");
    for y in 0..n {
        for x in 0..n {
            m.verts.push(Vec3::new(x as f64, y as f64, 0.0));
        }
    }
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let a = y * n + x;
            let (b, c, d) = (a + 1, a + n + 1, a + n);
            m.tris.push([a, b, c]);
            m.tris.push([a, c, d]);
        }
    }
    m
}

fn quad_crosses(q: &crate::quad::QuadFace, a: usize, b: usize) -> bool {
    (q.verts[0] == a && q.verts[2] == b)
        || (q.verts[0] == b && q.verts[2] == a)
        || (q.verts[1] == a && q.verts[3] == b)
        || (q.verts[1] == b && q.verts[3] == a)
}

#[test]
fn landmark_constraints_are_respected_as_quad_boundaries() {
    use crate::quad::{landmark_constraint_edges, quadrify_mesh_with_landmarks};
    use std::collections::BTreeSet;

    let mesh = grid_plane_mesh(5);
    // Landmark loop along the middle row (y = 2), exact surface points.
    let curve: Vec<Vec3> = (0..5).map(|x| Vec3::new(x as f64, 2.0, 0.0)).collect();
    let constraints = landmark_constraint_edges(&mesh, &[curve.clone()]).unwrap();
    let expected: BTreeSet<(usize, usize)> = [(10, 11), (11, 12), (12, 13), (13, 14)].into();
    assert_eq!(constraints, expected);

    let qr = quadrify_mesh_with_landmarks(&mesh, QuadOptions::default(), &[curve]).unwrap();
    assert!(!qr.quads.is_empty(), "pairing should still form quads elsewhere");
    for q in &qr.quads {
        for &(a, b) in &expected {
            assert!(
                !quad_crosses(q, a, b),
                "quad {:?} merged across landmark edge ({a},{b})",
                q.verts
            );
        }
    }

    // Diagonal shortcut curve: snapped endpoints are not mesh-adjacent, so
    // the constraint must route along a mesh-edge path between them.
    let diag = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0)];
    let path_edges = landmark_constraint_edges(&mesh, &[diag]).unwrap();
    assert!(path_edges.len() > 1);
    // Constraint graph connects corner vert 0 to corner vert 24.
    let mut adj: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for &(a, b) in &path_edges {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = vec![0usize];
    seen.insert(0);
    while let Some(u) = stack.pop() {
        if u == 24 {
            break;
        }
        if let Some(ns) = adj.get(&u) {
            for &w in ns {
                if seen.insert(w) {
                    stack.push(w);
                }
            }
        }
    }
    assert!(seen.contains(&24), "constraint path must connect the corners");

    // Validation errors.
    assert!(landmark_constraint_edges(&mesh, &[]).unwrap_err().contains("[CHECK]"));
    assert!(landmark_constraint_edges(&mesh, &[vec![Vec3::ZERO]])
        .unwrap_err()
        .contains("[CHECK]"));
    assert!(landmark_constraint_edges(
        &mesh,
        &[vec![Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0)]]
    )
    .unwrap_err()
    .contains("[CHECK]"));
}

#[test]
fn landmark_constraints_survive_retopo_flips() {
    use crate::quad::quadrify_retopo_with_landmarks;

    let mut mesh = grid_plane_mesh(5);
    let curve: Vec<Vec3> = (0..5).map(|x| Vec3::new(x as f64, 2.0, 0.0)).collect();
    let expected: [(usize, usize); 4] = [(10, 11), (11, 12), (12, 13), (13, 14)];
    let qr = quadrify_retopo_with_landmarks(
        &mut mesh,
        QuadOptions { retopo: true, ..Default::default() },
        &[curve],
    )
    .unwrap();
    for q in &qr.quads {
        for &(a, b) in &expected {
            assert!(
                !quad_crosses(q, a, b),
                "retopo quad {:?} merged across landmark edge ({a},{b})",
                q.verts
            );
        }
    }
    // The constraint edges themselves still exist in the retopo'd mesh.
    for &(a, b) in &expected {
        assert!(
            mesh.tris
                .iter()
                .any(|t| t.contains(&a) && t.contains(&b)),
            "landmark edge ({a},{b}) was flipped away"
        );
    }
}

#[test]
fn voxel_remesh_with_options_and_isotropic_preserve_uvs_and_cavities() {
    use crate::math::{Vec2, Vec3};
    use crate::mesh::Mesh;
    use crate::remesh::remesh_isotropic;
    use crate::voxel::voxel_remesh_with_options;

    // E7: isotropic remesh preserves UVs, vertex colors, and splits open boundary edges.
    let mut quad_patch = Mesh::new("open_patch");
    for &(x, y) in &[
        (0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0),
        (1.0, 0.0), (2.0, 1.0), (1.0, 2.0), (0.0, 1.0),
    ] {
        quad_patch.verts.push(Vec3::new(x, y, 0.0));
        quad_patch.colors.push([(x / 2.0) as f32, (y / 2.0) as f32, 0.5, 1.0]);
    }
    quad_patch.tris = vec![
        [0, 4, 7], [4, 1, 5], [5, 2, 6], [6, 3, 7],
        [4, 5, 7], [5, 6, 7],
    ];
    quad_patch.uvs = quad_patch
        .tris
        .iter()
        .map(|&t| {
            [
                Vec2::new(quad_patch.verts[t[0]].x * 0.5, quad_patch.verts[t[0]].y * 0.5),
                Vec2::new(quad_patch.verts[t[1]].x * 0.5, quad_patch.verts[t[1]].y * 0.5),
                Vec2::new(quad_patch.verts[t[2]].x * 0.5, quad_patch.verts[t[2]].y * 0.5),
            ]
        })
        .collect();
    let v_before = quad_patch.verts.len();
    remesh_isotropic(&mut quad_patch, 32, 2);
    assert_eq!(quad_patch.uvs.len(), quad_patch.tris.len(), "E7: UVs reprojected after remesh_isotropic");
    assert_eq!(quad_patch.colors.len(), quad_patch.verts.len(), "E7: colors reprojected after remesh_isotropic");
    assert!(quad_patch.verts.len() > v_before, "E7: boundary edges split toward target_tris");

    // E3: voxel_remesh_with_options preserves internal cavity when preserve_cavities=true.
    let mut shell = Mesh::new("cavity_box");
    let add_box = |m: &mut Mesh, half: f64, flip: bool| {
        let base = m.verts.len();
        for &(x, y, z) in &[
            (-half, -half, -half), (half, -half, -half), (half, half, -half), (-half, half, -half),
            (-half, -half, half), (half, -half, half), (half, half, half), (-half, half, half),
        ] {
            m.verts.push(Vec3::new(x, y, z));
        }
        let faces = [
            [0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4],
            [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7],
        ];
        for f in faces {
            if flip {
                m.tris.push([base + f[0], base + f[2], base + f[1]]);
                m.tris.push([base + f[0], base + f[3], base + f[2]]);
            } else {
                m.tris.push([base + f[0], base + f[1], base + f[2]]);
                m.tris.push([base + f[0], base + f[2], base + f[3]]);
            }
        }
    };
    add_box(&mut shell, 2.0, false);
    add_box(&mut shell, 0.8, true);
    let mut preserved = shell.clone();
    voxel_remesh_with_options(&mut preserved, 24, 1, true, true);
    let mut pruned = shell;
    voxel_remesh_with_options(&mut pruned, 24, 1, true, false);
    assert_eq!(pruned.stats().components, 1, "E3: preserve_cavities=false prunes cavity");
    assert_eq!(preserved.stats().components, 2, "E3: preserve_cavities=true retains both shell boundaries");
}
