use geometry::core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use geometry::core::math::Vec3;
use geometry::core::mesh::{Face, PolyMesh};
use geometry::core::ops::bevel_edges_with_warning;
use geometry::core::primitives::{make_box, make_loft, make_sphere};
use geometry::core::selector::EdgeSelector;

/// Build a subdivided open L-shaped corner wall (floor + 2 walls meeting at origin) for G1a.
fn make_hollow_l_box(side: f64, segs: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let step = side / segs as f64;
    // Helper to add a subdivided grid patch with explicit vertex coords
    let mut add_grid = |pt_fn: &dyn Fn(usize, usize) -> Vec3, flip: bool| {
        let mut grid = vec![vec![0usize; segs + 1]; segs + 1];
        for i in 0..=segs {
            for j in 0..=segs {
                let p = pt_fn(i, j);
                grid[i][j] = m.add_vert(p);
            }
        }
        for i in 0..segs {
            for j in 0..segs {
                let v00 = grid[i][j];
                let v10 = grid[i + 1][j];
                let v11 = grid[i + 1][j + 1];
                let v01 = grid[i][j + 1];
                if flip {
                    m.faces.push(Face::new([v00, v01, v11, v10], 1, 1));
                } else {
                    m.faces.push(Face::new([v00, v10, v11, v01], 1, 1));
                }
            }
        }
    };

    // Wall A: z = 0 plane, x in [0, side], y in [0, side], normal +Z
    add_grid(&|i, j| Vec3::new(i as f64 * step, j as f64 * step, 0.0), false);
    // Wall B: x = 0 plane, y in [0, side], z in [0, side], normal +X
    add_grid(&|j, k| Vec3::new(0.0, j as f64 * step, k as f64 * step), false);
    // Wall C: y = 0 plane, x in [0, side], z in [0, side], normal +Y
    add_grid(&|i, k| Vec3::new(i as f64 * step, 0.0, k as f64 * step), true);

    m.weld_and_clean(1e-7);
    m
}

/// Subdivide each planar quad of a beveled box into an n x n grid so flat face interiors have vertices.
fn subdivide_planar_faces(mesh: &PolyMesh, n: usize) -> PolyMesh {
    let mut out = PolyMesh::new();
    for f in &mesh.faces {
        if f.verts.len() != 4 || (mesh.verts[f.verts[0]] - mesh.verts[f.verts[1]]).len() < 0.2 {
            let new_vs: Vec<usize> = f.verts.iter().map(|&vi| out.add_vert(mesh.verts[vi])).collect();
            out.faces.push(Face::new(new_vs, f.lineage, f.op_id));
            continue;
        }
        let p00 = mesh.verts[f.verts[0]];
        let p10 = mesh.verts[f.verts[1]];
        let p11 = mesh.verts[f.verts[2]];
        let p01 = mesh.verts[f.verts[3]];
        let mut grid = vec![vec![0usize; n + 1]; n + 1];
        for i in 0..=n {
            let u = i as f64 / n as f64;
            for j in 0..=n {
                let v = j as f64 / n as f64;
                let p = p00 * ((1.0 - u) * (1.0 - v))
                    + p10 * (u * (1.0 - v))
                    + p11 * (u * v)
                    + p01 * ((1.0 - u) * v);
                grid[i][j] = out.add_vert(p);
            }
        }
        for i in 0..n {
            for j in 0..n {
                out.faces.push(Face::new(
                    [grid[i][j], grid[i + 1][j], grid[i + 1][j + 1], grid[i][j + 1]],
                    f.lineage,
                    f.op_id,
                ));
            }
        }
    }
    out.weld_and_clean(1e-6);
    out.ensure_outward_winding();
    out
}

#[test]
fn g1a_hollow_l_box_inner_corner_ao_is_at_most_0_6x_open_face() {
    let side = 1.0f64;
    let lbox = make_hollow_l_box(side, 20);
    let sig = compute_surface_signals(&lbox, Vec3::Z, &SurfaceSignalBudget::default());
    assert_eq!(sig.ao.len(), lbox.verts.len());

    let mut inner_sum = 0.0f64;
    let mut inner_cnt = 0usize;
    let mut outer_sum = 0.0f64;
    let mut outer_cnt = 0usize;
    for (vi, &p) in lbox.verts.iter().enumerate() {
        let d_corner = p.len();
        if d_corner <= 0.05 * side + 1e-6 {
            inner_sum += sig.ao[vi] as f64;
            inner_cnt += 1;
        }
        if p.x > 0.65 * side && p.y > 0.65 * side && p.z < 0.01 {
            outer_sum += sig.ao[vi] as f64;
            outer_cnt += 1;
        }
    }
    assert!(inner_cnt > 0 && outer_cnt > 0);
    let inner_ao = inner_sum / inner_cnt as f64;
    let outer_ao = outer_sum / outer_cnt as f64;
    assert!(
        inner_ao <= 0.6 * outer_ao,
        "G1a failed: inner_ao={inner_ao:.4} must be <= 0.6 * outer_ao={outer_ao:.4}"
    );
}

#[test]
fn g1b_beveled_box_edge_wear_concentrates_along_bevel_edges() {
    let b = make_box(1.0, 1.0, 1.0, 1);
    let bevel_w = 0.06f64;
    let (beveled, _) = bevel_edges_with_warning(&b, &EdgeSelector::All, bevel_w, 1, 2).expect("bevel");
    let mesh = subdivide_planar_faces(&beveled, 4);
    let sig = compute_surface_signals(&mesh, Vec3::Z, &SurfaceSignalBudget::default());

    let mut edge_sum = 0.0f64;
    let mut edge_cnt = 0usize;
    let mut center_sum = 0.0f64;
    let mut center_cnt = 0usize;

    for (vi, &p) in mesh.verts.iter().enumerate() {
        let ax = p.x.abs();
        let ay = p.y.abs();
        let az = p.z.abs();
        let dist_to_bevel_band = ((0.5 - ax).max(0.5 - ay).min((0.5 - ax).max(0.5 - az)).min((0.5 - ay).max(0.5 - az))).abs();
        // Vertices near any edge within 1.5x bevel_w vs centers of the 6 flat faces
        let max_c = ax.max(ay).max(az);
        let second_c = (ax + ay + az) - max_c - ax.min(ay).min(az);
        let in_face_center = max_c > 0.49 && second_c < 0.25;
        let near_edge = (0.5 - second_c) <= 1.5 * bevel_w * 1.5 || dist_to_bevel_band <= 1.5 * bevel_w;
        if near_edge && !in_face_center {
            edge_sum += sig.edge_wear[vi] as f64;
            edge_cnt += 1;
        } else if in_face_center {
            center_sum += sig.edge_wear[vi] as f64;
            center_cnt += 1;
        }
    }
    assert!(edge_cnt > 0 && center_cnt > 0);
    let edge_mean = edge_sum / edge_cnt as f64;
    let center_mean = (center_sum / center_cnt as f64).max(1e-6);
    assert!(
        edge_mean >= 3.0 * center_mean,
        "G1b failed: edge_mean={edge_mean:.4} must be >= 3x center_mean={center_mean:.4}"
    );
}

#[test]
fn g1d_mean_curvature_matches_sphere_and_cylinder_analytics() {
    let r_sph = 0.35f64;
    let sphere = make_sphere(r_sph, 32, 24, 1);
    let sig_s = compute_surface_signals(&sphere, Vec3::Z, &SurfaceSignalBudget::default());
    // Mean curvature on all non-pole vertices of sphere
    let vals_s: Vec<f64> = sphere
        .verts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.z.abs() < r_sph * 0.96)
        .map(|(i, _)| sig_s.curvature[i] as f64)
        .collect();
    let mean_s = vals_s.iter().sum::<f64>() / vals_s.len() as f64;
    let expected_s = 1.0 / r_sph;
    assert!(
        (mean_s - expected_s).abs() / expected_s <= 0.05,
        "G1d sphere failed: mean_H={mean_s:.4}, expected={expected_s:.4}"
    );

    // Multi-ring smooth cylinder of radius R along Z
    let r_cyl = 0.25f64;
    let ring: Vec<(f64, f64)> = (0..36)
        .map(|i| {
            let a = (i as f64) * std::f64::consts::TAU / 36.0;
            (r_cyl * a.cos(), r_cyl * a.sin())
        })
        .collect();
    let sections: Vec<(f64, Vec<(f64, f64)>)> = (0..=8)
        .map(|k| (k as f64 * 0.125, ring.clone()))
        .collect();
    let cyl = make_loft(&sections, 36, 2).expect("loft cylinder");
    let sig_c = compute_surface_signals(&cyl, Vec3::Z, &SurfaceSignalBudget::default());
    let vals_c: Vec<f64> = cyl
        .verts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.z > 0.15 && p.z < 0.85)
        .map(|(i, _)| sig_c.curvature[i] as f64)
        .collect();
    let mean_c = vals_c.iter().sum::<f64>() / vals_c.len() as f64;
    let expected_c = 1.0 / (2.0 * r_cyl);
    assert!(
        (mean_c - expected_c).abs() / expected_c <= 0.05,
        "G1d cylinder failed: mean_H={mean_c:.4}, expected={expected_c:.4}"
    );
}

#[test]
fn surface_signals_emits_warning_when_ao_ray_budget_exceeded() {
    let sphere = make_sphere(0.3, 16, 12, 1);
    let budget = SurfaceSignalBudget {
        max_faces_per_part: 100,
        ao_samples: 32,
        max_ao_ray_budget: 256,
    };
    let sig = compute_surface_signals(&sphere, Vec3::Z, &budget);
    assert!(!sig.warnings.is_empty(), "budget warnings must be emitted");
    let sig2 = compute_surface_signals(&sphere, Vec3::Z, &budget);
    assert_eq!(sig.ao, sig2.ao, "AO must be bit-deterministic");
    assert_eq!(sig.curvature, sig2.curvature, "curvature must be bit-deterministic");
}

#[test]
fn enhanced_bvh_uv_gbuffer_transfer_and_signals_work_end_to_end() {
    use geometry::core::enhanced::bvh::MeshBvh;
    use geometry::core::enhanced::transfer::{
        cage_reach, hemisphere_occlusion_and_bent_normal, nearest_surface, thickness_at,
        transfer_surface,
    };
    use geometry::core::enhanced::uv_gbuffer::{
        compute_corner_tangents, extract_uv_seams, material_id_color, partition_uv_islands,
        UvGBuffer, NO_TRI,
    };
    use geometry::core::uv::unwrap_lscm;

    let mut low = make_box(0.4, 0.4, 0.4, 1);
    unwrap_lscm(&mut low, 45.0, 0.02).expect("unwrap low box");
    let high = make_sphere(0.28, 24, 16, 1);

    let bvh_low = MeshBvh::build(&low);
    assert!(bvh_low.tri_count() >= 12);
    let hit = bvh_low
        .intersect_closest(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -1.0), 0.0, 10.0)
        .expect("ray must hit top of box");
    assert!((hit.pos.z - 0.2).abs() < 1e-6);
    assert!(bvh_low.intersect_occluded(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -1.0), 10.0));
    let near = bvh_low
        .nearest_point(Vec3::new(0.0, 0.0, 0.5), 4.0)
        .expect("nearest point");
    assert!((near.pos.z - 0.2).abs() < 1e-6);
    assert!(!bvh_low
        .query_aabb(Vec3::new(-0.3, -0.3, -0.3), Vec3::new(0.3, 0.3, 0.3))
        .is_empty());

    let corner_normals = low.compute_corner_normals();
    let corner_tangents = compute_corner_tangents(&low).expect("tangents");
    let gbuf = UvGBuffer::build(&low, None, 64, 64).expect("uv gbuffer");
    let covered_count = gbuf.covered.iter().filter(|&&c| c).count();
    assert!(covered_count > 500, "expected UV coverage > 500, got {covered_count}");
    let first_idx = gbuf.tri.iter().position(|&t| t != NO_TRI).expect("some covered texel");
    let sp = gbuf
        .surface(&low, &corner_normals, &corner_tangents, first_idx)
        .expect("surface point");
    assert!(sp.shading_normal.len() > 0.99);

    let seams = extract_uv_seams(&low);
    assert!(!seams.is_empty(), "cube UV unwrap must have seams");
    let islands = partition_uv_islands(&low);
    assert!(islands.island_count >= 1);
    assert_eq!(islands.tri_island.len(), gbuf.tri_count());
    let id_col = material_id_color(3, None);
    assert!(id_col[0].is_finite() && id_col[1].is_finite() && id_col[2].is_finite());

    let bvh_high = MeshBvh::build(&high);
    let reach = cage_reach(&low, &high, &bvh_high);
    assert_eq!(reach.len(), low.verts.len());
    assert!(reach.iter().all(|&r| r.is_finite() && r > 0.0));
    let _ = nearest_surface(&high, &bvh_high, Vec3::new(0.0, 0.0, 0.5), 2.0)
        .expect("nearest high surface");
    let th = transfer_surface(&high, &bvh_high, &sp, 0.25, 0.25);
    assert!(th.is_some(), "box texel should transfer onto nested sphere");

    let hemi = hemisphere_occlusion_and_bent_normal(
        &bvh_low,
        hit.pos,
        hit.shading_normal,
        hit.geo_normal,
        16,
        0.5,
        42,
    );
    assert!(hemi.ao > 0.8 && hemi.bent_normal.len() > 0.99);
    let thick = thickness_at(&bvh_low, hit.pos, hit.shading_normal, hit.geo_normal, 8, 1.0, 42);
    assert!(thick > 0.1 && thick <= 1.0, "expected box thickness > 0.1, got {thick}");

    let sig = compute_surface_signals(&low, Vec3::Z, &SurfaceSignalBudget::default());
    assert_eq!(sig.bent_normals.len(), low.verts.len());
    assert_eq!(sig.thickness.len(), low.verts.len());
    assert!(sig.thickness.iter().all(|&t| t.is_finite() && (0.0..=1.0).contains(&t)));
}

#[test]
fn bvh_boundary_slab_transfer_uv_and_thin_cage_reach_hold() {
    use geometry::core::enhanced::bvh::MeshBvh;
    use geometry::core::enhanced::transfer::{cage_reach, nearest_surface, transfer_surface};
    use geometry::core::enhanced::uv_gbuffer::{
        compute_corner_tangents, partition_uv_islands, UvGBuffer,
    };
    use geometry::core::uv::unwrap_lscm;

    // 1. Axis-aligned ray lying exactly on bmax.z plane (dir.z == 0) must NOT false-miss.
    let mut b = make_box(0.4, 0.4, 0.4, 1);
    let bvh = MeshBvh::build(&b);
    let hit = bvh
        .intersect_closest(Vec3::new(-1.0, 0.0, 0.2), Vec3::new(1.0, 0.0, 0.0), 1e-6, 5.0)
        .expect("boundary plane ray at z=0.2 must hit vertical face of box");
    assert!((hit.pos.x + 0.2).abs() < 1e-6);

    // 2. High-poly (>100 tris) UV transfer must look up high_bvh.tri_by_id, not BVH-reordered index.
    let mut low = make_box(0.4, 0.4, 0.4, 1);
    unwrap_lscm(&mut low, 45.0, 0.02).unwrap();
    let mut high = make_sphere(0.28, 16, 12, 1);
    unwrap_lscm(&mut high, 45.0, 0.02).unwrap();
    let high_bvh = MeshBvh::build(&high);
    assert!(high_bvh.tri_count() > 100);

    let cn = low.compute_corner_normals();
    let ct = compute_corner_tangents(&low).unwrap();
    let gbuf = UvGBuffer::build(&low, None, 32, 32).unwrap();
    let mut transferred = 0usize;
    for idx in 0..gbuf.covered.len() {
        if !gbuf.covered[idx] {
            continue;
        }
        let sp = gbuf.surface(&low, &cn, &ct, idx).unwrap();
        if let Some(th) = transfer_surface(&high, &high_bvh, &sp, 0.3, 0.3) {
            let tri_ref = high_bvh.tri_by_id(th.surface.tri).expect("valid tri_by_id");
            let u_min = tri_ref.uvs.iter().map(|u| u[0]).fold(f32::INFINITY, f32::min);
            let u_max = tri_ref.uvs.iter().map(|u| u[0]).fold(f32::NEG_INFINITY, f32::max);
            assert!(
                th.surface.uv[0] >= u_min - 1e-4 && th.surface.uv[0] <= u_max + 1e-4,
                "transferred UV {:?} outside source tri UV range [{u_min}, {u_max}]",
                th.surface.uv
            );
            transferred += 1;
        }
    }
    assert!(transferred > 20, "expected >=20 valid high-poly transfers, got {transferred}");
    let ns = nearest_surface(&high, &high_bvh, Vec3::new(0.0, 0.0, 0.5), 2.0).unwrap();
    let ns_tri = high_bvh.tri_by_id(ns.tri).unwrap();
    let ns_umin = ns_tri.uvs.iter().map(|u| u[0]).fold(f32::INFINITY, f32::min);
    let ns_umax = ns_tri.uvs.iter().map(|u| u[0]).fold(f32::NEG_INFINITY, f32::max);
    assert!(ns.uv[0] >= ns_umin - 1e-4 && ns.uv[0] <= ns_umax + 1e-4);

    // 3. Thin slab: cage_reach must NOT expand across the far wall (~0.02m) when offset is 0.002m.
    let thin_low = make_box(1.0, 1.0, 0.02, 1);
    let thin_high = make_box(1.004, 1.004, 0.024, 1);
    let thin_bvh = MeshBvh::build(&thin_high);
    let thin_reach = cage_reach(&thin_low, &thin_high, &thin_bvh);
    assert!(
        thin_reach.iter().all(|&r| r < 0.015),
        "thin slab cage_reach should stay near surface (<0.015m), got {thin_reach:?}"
    );

    // 4. Split vertices sharing 3D position + UV must merge into a single UV island.
    let mut split_mesh = PolyMesh::new();
    let v0 = split_mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v1 = split_mesh.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v2 = split_mesh.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v3 = split_mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v4 = split_mesh.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v5 = split_mesh.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let f0 = split_mesh.add_face(vec![v0, v1, v2], 1, None);
    split_mesh.faces[f0].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]].into();
    let f1 = split_mesh.add_face(vec![v3, v4, v5], 1, None);
    split_mesh.faces[f1].uvs = vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]].into();
    let part = partition_uv_islands(&split_mesh);
    assert_eq!(part.island_count, 1, "split vertices with matching 3D pos + UV must merge");
    let _ = &mut b;
}

#[test]
fn batch2a_bvh_unification_surface_view_quad_tangents_scene_cache_and_selectors() {
    use geometry::core::enhanced::bvh::MeshBvh;
    use geometry::core::enhanced::surface_view::SurfaceTriMeshView;
    use geometry::core::enhanced::tangents::{
        compute_quad_aware_tangents, compute_welded_smooth_normals,
    };
    use geometry::core::enhanced::uv_gbuffer::UvGBuffer;
    use geometry::core::features::{extract_features, extract_features_with_bvh};
    use geometry::core::mesh::{LineageId, Material};
    use geometry::core::primitives::make_cylinder;
    use geometry::core::scene::Scene;
    use geometry::core::selector::{EdgeSelector, FaceSelector};
    use geometry::core::spatial::{classify_contact, classify_contact_with_bvh, clearance, clearance_with_bvh};
    use geometry::core::uv::unwrap_lscm;
    use std::sync::Arc;

    // 1. MeshBvh NaN vertex guard + point_within_dist_sq + visit_closest_aabb
    let mut nan_box = make_box(1.0, 1.0, 1.0, 1);
    nan_box.add_vert(Vec3::new(f64::NAN, 0.0, 0.0));
    let n_nv = nan_box.verts.len() - 1;
    nan_box.add_face(vec![0, 1, n_nv], 1, None);
    let bvh_clean = MeshBvh::build(&nan_box);
    assert_eq!(bvh_clean.tri_count(), 12, "non-finite face must be skipped cleanly");
    assert!(bvh_clean.point_within_dist_sq(Vec3::new(0.5, 0.0, 0.0), 1e-8));
    assert!(!bvh_clean.point_within_dist_sq(Vec3::new(2.0, 0.0, 0.0), 0.1));

    // 2. spatial.rs & features.rs parity using unified MeshBvh
    let box_a = make_box(1.0, 1.0, 1.0, 1);
    let mut box_b = make_box(1.0, 1.0, 1.0, 1);
    box_b.translate(Vec3::new(2.0, 0.0, 0.0));
    let bvh_a = MeshBvh::build(&box_a);
    let bvh_b = MeshBvh::build(&box_b);
    let cl_direct = clearance(&box_a, &box_b);
    let cl_cached = clearance_with_bvh(&box_a, &box_b, &bvh_a, &bvh_b);
    assert!((cl_direct.min_distance - 1.0).abs() < 1e-6);
    assert!((cl_cached.min_distance - cl_direct.min_distance).abs() < 1e-9);
    assert_eq!(
        classify_contact(&box_a, &box_b, 0.01, None).0,
        classify_contact_with_bvh(&box_a, &box_b, &bvh_a, &bvh_b, 0.01, None).0
    );
    let cyl = make_cylinder(0.4, 1.2, 16, 1);
    let bvh_cyl = MeshBvh::build(&cyl);
    let f1 = extract_features(&cyl);
    let f2 = extract_features_with_bvh(&cyl, Some(&bvh_cyl));
    assert_eq!(f1.symmetry, f2.symmetry);
    assert_eq!(f1.wall_thickness.is_some(), f2.wall_thickness.is_some());

    // 3. SurfaceTriMeshView + UvGBuffer::build_from_view parity
    let mut uv_box = make_box(1.0, 1.0, 1.0, 1);
    unwrap_lscm(&mut uv_box, 45.0, 0.02).unwrap();
    let view = SurfaceTriMeshView::from_mesh(&uv_box);
    assert_eq!(view.tri_count(), 12);
    let g_mesh = UvGBuffer::build(&uv_box, None, 32, 32).unwrap();
    let g_view = UvGBuffer::build_from_view(&view, None, 32, 32).unwrap();
    assert_eq!(g_mesh.covered, g_view.covered);
    assert_eq!(g_mesh.tri, g_view.tri);

    // 4. Opposing thin-shell welded normals must not cancel to zero + quad-aware tangents
    let mut shell = PolyMesh::new();
    let p0 = shell.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let p1 = shell.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let p2 = shell.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let p3 = shell.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let fa = shell.add_face(vec![p0, p1, p2, p3], 1, None);
    let fb = shell.add_face(vec![p3, p2, p1, p0], 1, None);
    shell.faces[fa].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].into();
    shell.faces[fb].uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]].into();
    let smooth = compute_welded_smooth_normals(&shell);
    assert!(smooth[fa][0].z > 0.99 && smooth[fb][0].z < -0.99);
    let tans = compute_quad_aware_tangents(&shell).unwrap();
    assert_eq!(tans.len(), 2);
    assert!((tans[fa][0][0] - tans[fa][2][0]).abs() < 1e-4);

    // 5. Scene OnceLock BVH & surface_signals caching + invalidation
    let mut scene = Scene::new();
    scene.add_box("cube", 1.0, 1.0, 1.0, Vec3::ZERO).unwrap();
    let bvh_ptr1 = scene.part_bvh("cube").unwrap();
    let bvh_ptr2 = scene.part_bvh("cube").unwrap();
    assert!(Arc::ptr_eq(&bvh_ptr1, &bvh_ptr2), "part_bvh should cache via OnceLock");
    let sig_ptr1 = scene.part_surface_signals("cube").unwrap();
    let sig_ptr2 = scene.part_surface_signals("cube").unwrap();
    assert!(Arc::ptr_eq(&sig_ptr1, &sig_ptr2), "part_surface_signals should cache via OnceLock");
    scene.add_box("cube", 2.0, 2.0, 2.0, Vec3::ZERO).unwrap();
    let bvh_ptr3 = scene.part_bvh("cube").unwrap();
    assert!(!Arc::ptr_eq(&bvh_ptr1, &bvh_ptr3), "replacing part must invalidate cached BVH");

    // 6. Extended FaceSelector & EdgeSelector variants
    uv_box.materials = vec![
        Material { name: "body".into(), ..Default::default() },
        Material { name: "trim".into(), ..Default::default() },
    ];
    for (fi, f) in uv_box.faces.iter_mut().enumerate() {
        f.mat_id = if fi < 2 { 1 } else { 0 };
        f.lineage = LineageId::from(if fi < 2 { 77u64 } else { 88u64 });
    }
    assert_eq!(FaceSelector::MatId(1).select(&uv_box).len(), 2);
    assert_eq!(FaceSelector::MaterialName("trim".into()).select(&uv_box).len(), 2);
    assert_eq!(FaceSelector::Lineage(77).select(&uv_box).len(), 2);
    assert!(!FaceSelector::UvIsland(0).select(&uv_box).is_empty());
    assert!(!FaceSelector::SpatialSphere { center: Vec3::new(0.0, 0.0, 0.5), radius: 0.3 }.select(&uv_box).is_empty());
    assert!(!FaceSelector::SpatialBox { min: Vec3::new(-0.6, -0.6, 0.4), max: Vec3::new(0.6, 0.6, 0.6) }.select(&uv_box).is_empty());
    assert!(!EdgeSelector::UvSeam.select(&uv_box).is_empty());
}
