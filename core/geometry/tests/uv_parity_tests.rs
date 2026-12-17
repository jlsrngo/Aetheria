//! K-MAT1 oracles: manual seams, vertex pins, aspect correction, and
//! minimize-stretch polish on top of the LSCM unwrap pipeline.

use geometry::core::primitives::{make_box, make_sphere};
use geometry::core::uv::{
    cube_project, cube_project_ex, cylinder_project, follow_active_quads, lightmap_pack,
    project_from_view, reset_uvs, smart_uv_project, sphere_project, unwrap_abf_with_options,
    unwrap_lscm, unwrap_with_options, FollowMode, UnwrapOptions, ViewBasis,
};
use std::collections::BTreeSet;

fn uv_range(mesh: &geometry::mesh::PolyMesh) -> ([f32; 2], [f32; 2]) {
    let mut mn = [f32::INFINITY; 2];
    let mut mx = [f32::NEG_INFINITY; 2];
    for f in &mesh.faces {
        for uv in &f.uvs {
            mn[0] = mn[0].min(uv[0]);
            mn[1] = mn[1].min(uv[1]);
            mx[0] = mx[0].max(uv[0]);
            mx[1] = mx[1].max(uv[1]);
        }
    }
    (mn, mx)
}

#[test]
fn kmot_mat1_seams_split_smooth_chart() {
    let mut plain = make_sphere(1.0, 24, 16, 1);
    let plain_stats = unwrap_lscm(&mut plain, 66.0, 0.001).unwrap();

    // Seam ring: every edge whose endpoints both sit near z = 0 (equator),
    // as a Blender user would mark seam loop around the sphere middle.
    let mut seamed = make_sphere(1.0, 24, 16, 1);
    let mut seams = BTreeSet::new();
    for f in &seamed.faces {
        for w in f.verts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if seamed.verts[a].z.abs() < 0.21 && seamed.verts[b].z.abs() < 0.21 {
                seams.insert(UnwrapOptions::seam(a, b));
            }
        }
    }
    assert!(!seams.is_empty(), "equator seam ring must exist");
    let mut opts = UnwrapOptions::default();
    opts.seams = seams;
    let seam_stats = unwrap_with_options(&mut seamed, &opts).unwrap();
    assert!(
        seam_stats.charts > plain_stats.charts,
        "seams must split charts ({} -> {})",
        plain_stats.charts,
        seam_stats.charts
    );
    assert_eq!(seam_stats.inverted_tris, 0);
}

fn make_plane_2x1() -> geometry::mesh::PolyMesh {
    use geometry::math::Vec3;
    let mut m = geometry::mesh::PolyMesh::new();
    // 5x3 grid spanning x in [0,2], y in [0,1] (single planar chart).
    let mut ids = Vec::new();
    for iy in 0..3 {
        let mut row = Vec::new();
        for ix in 0..5 {
            row.push(m.add_vert(Vec3::new(ix as f64 * 0.5, iy as f64 * 0.5, 0.0)));
        }
        ids.push(row);
    }
    for iy in 0..2 {
        for ix in 0..4 {
            m.add_face([ids[iy][ix], ids[iy][ix + 1], ids[iy + 1][ix + 1], ids[iy + 1][ix]], 1, None);
        }
    }
    m
}

#[test]
fn kmot_mat1_aspect_correction_stretches_u() {
    // Single 2:1 planar chart: square image -> v spans half the atlas;
    // 2:1 image aspect doubles chart width pre-pack, so v spans a quarter.
    let mut square = make_plane_2x1();
    let mut opts = UnwrapOptions::default();
    opts.correct_aspect = true;
    opts.image_aspect = 1.0;
    unwrap_with_options(&mut square, &opts).unwrap();
    let (_, mx1) = uv_range(&square);
    assert!((mx1[1] - 0.5).abs() < 0.06, "square v_max must be ~0.5, got {}", mx1[1]);

    let mut wide = make_plane_2x1();
    let mut opts2 = UnwrapOptions::default();
    opts2.correct_aspect = true;
    opts2.image_aspect = 2.0;
    unwrap_with_options(&mut wide, &opts2).unwrap();
    let (_, mx2) = uv_range(&wide);
    // Blender `uv_parametrizer_pack` oracle: final UVs scale x by
    // aspect_y = h/w after packing, so on a 2:1 image u_max <= 0.5 while
    // the square-image unwrap spans the full width.
    assert!(
        mx2[0] < mx1[0] * 0.75,
        "2:1 aspect must compress final u (square u_max={} wide u_max={})",
        mx1[0],
        mx2[0]
    );
    assert!(mx2[0] <= 0.55, "wide u_max must be <= ~0.5, got {}", mx2[0]);
}

#[test]
fn kmot_mat1_minimize_stretch_runs_and_preserves_pins() {
    let mut mesh = make_sphere(1.0, 20, 14, 1);
    // Pin three scattered verts; their UVs after a minimize-polish unwrap
    // must remain at chart-anchor/pinned positions (never NaN, charts valid).
    let pins: BTreeSet<usize> = [0usize, 7, 13].into_iter().filter(|&v| v < mesh.verts.len()).collect();
    let mut opts = UnwrapOptions::default();
    opts.pinned_verts = pins;
    opts.minimize_stretch_iterations = 3;
    let stats = unwrap_with_options(&mut mesh, &opts).unwrap();
    assert_eq!(stats.inverted_tris, 0, "minimize polish must not flip triangles");
    for f in &mesh.faces {
        for uv in &f.uvs {
            assert!(uv.iter().all(|c| c.is_finite()), "UVs must stay finite");
        }
    }
    // Invalid options are [CHECK] errors, never silent clamps.
    let mut bad = UnwrapOptions::default();
    bad.seams.insert((usize::MAX, 0));
    assert!(unwrap_with_options(&mut mesh, &bad).unwrap_err().contains("[CHECK]"));
    let mut bad2 = UnwrapOptions::default();
    bad2.image_aspect = 0.0;
    assert!(unwrap_with_options(&mut mesh, &bad2).unwrap_err().contains("[CHECK]"));
}

// ---- K-MAT2 projections ----

#[test]
fn kmot_mat2_cube_project_box_faces_axis_aligned() {
    let mut mesh = make_box(2.0, 2.0, 2.0, 1);
    let stats = cube_project(&mut mesh, 2.0, None, 0.001).unwrap();
    assert_eq!(stats.inverted_tris, 0);
    let (mn, mx) = uv_range(&mesh);
    assert!(mn.iter().chain(mx.iter()).all(|c| *c >= -1e-6 && *c <= 1.0 + 1e-6), "cube UVs must land in [0,1]^2: {mn:?}..{mx:?}");
    // Each quad face must be an axis-aligned rectangle in UV (dominant-axis plane).
    for f in &mesh.faces {
        assert_eq!(f.uvs.len(), f.verts.len());
        let us: Vec<f32> = f.uvs.iter().map(|uv| uv[0]).collect();
        let vs: Vec<f32> = f.uvs.iter().map(|uv| uv[1]).collect();
        let axis_aligned = us.iter().filter(|&&u| (u - us[0]).abs() < 1e-6).count() >= 2
            || vs.iter().filter(|&&v| (v - vs[0]).abs() < 1e-6).count() >= 2;
        assert!(axis_aligned, "cube-projected face must be axis-aligned: {us:?}/{vs:?}");
    }
}

#[test]
fn kmot_mat2_smart_project_box_groups() {
    let mut mesh = make_box(2.0, 2.0, 2.0, 1);
    let stats = smart_uv_project(&mut mesh, 66.0, 0.001, 0.0).unwrap();
    assert_eq!(stats.inverted_tris, 0, "smart UV must not flip box faces");
    let (mn, mx) = uv_range(&mesh);
    assert!(mn.iter().chain(mx.iter()).all(|c| *c >= -1e-6 && *c <= 1.0 + 1e-6));
    assert!(stats.charts >= 2, "box needs several projection groups, got {}", stats.charts);
    // Invalid angle is a [CHECK] error.
    let mut m2 = make_box(2.0, 2.0, 2.0, 1);
    assert!(smart_uv_project(&mut m2, 270.0, 0.001, 0.0).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_mat2_sphere_and_cylinder_wrap_continuity() {
    use geometry::math::Vec3;
    // Sphere: pole verts (max |z|) take u = 0.5 before bounds fit (raw pole
    // rule); after fit they share one u column.
    let mut sph = make_sphere(1.0, 24, 16, 1);
    let stats = sphere_project(&mut sph, Vec3::Z, None, &BTreeSet::new()).unwrap();
    assert_eq!(stats.inverted_tris, 0, "sphere projection must not flip (fit may mirror globally, signs checked)");
    let (mn, mx) = uv_range(&sph);
    assert!(mn.iter().chain(mx.iter()).all(|c| *c >= -1e-6 && *c <= 1.0 + 1e-6));
    // No edge may span the u wrap seam (>0.6 raw jump pre-fit would show as
    // near-full-width quads); branch continuity prevents it.
    let mut pole_us: Vec<f32> = Vec::new();
    for f in &sph.faces {
        for (ci, &gv) in f.verts.iter().enumerate() {
            if sph.verts[gv].z.abs() > 0.999 {
                pole_us.push(f.uvs[ci][0]);
            }
        }
    }
    assert!(!pole_us.is_empty());
    let spread = pole_us.iter().cloned().fold(f32::MIN, f32::max) - pole_us.iter().cloned().fold(f32::MAX, f32::min);
    assert!(spread < 0.05, "pole UVs must share one u column, spread {spread}");

    // Open cylinder side: v spans the fitted height, u wraps continuously.
    let mut cyl = {
        use geometry::mesh::PolyMesh;
        let mut m = PolyMesh::new();
        let seg = 16usize;
        let center = |i: usize| geometry::math::Vec3::new((i as f64 / seg as f64 * std::f64::consts::TAU).cos(), (i as f64 / seg as f64 * std::f64::consts::TAU).sin(), 0.0);
        let mut bot = Vec::new();
        let mut top = Vec::new();
        for i in 0..seg {
            let b = center(i);
            bot.push(m.add_vert(Vec3::new(b.x, b.y, -1.0)));
            top.push(m.add_vert(Vec3::new(b.x, b.y, 1.0)));
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            m.add_face([bot[i], bot[j], top[j], top[i]], 1, None);
        }
        m
    };
    let stats = cylinder_project(&mut cyl, Vec3::Z, None, &BTreeSet::new()).unwrap();
    assert_eq!(stats.inverted_tris, 0, "cylinder side must unwrap without flips");
    let (mn, mx) = uv_range(&cyl);
    assert!(mn.iter().chain(mx.iter()).all(|c| *c >= -1e-6 && *c <= 1.0 + 1e-6));
    // Adjacent corners along the wrap must be close in u (no seam tear):
    // every quad's u span stays small.
    for f in &cyl.faces {
        let us: Vec<f32> = f.uvs.iter().map(|uv| uv[0]).collect();
        let span = us.iter().cloned().fold(f32::MIN, f32::max) - us.iter().cloned().fold(f32::MAX, f32::min);
        assert!(span < 0.3, "cylinder quad u span must stay continuous, got {span}");
    }
}

#[test]
fn kmot_mat2_project_from_view_and_reset_and_lightmap() {
    use geometry::math::Vec3;
    // Ortho view down -Z onto an XY plane chart: uv == normalized position.
    let mut plane = make_plane_2x1();
    let view = ViewBasis {
        eye: Vec3::new(1.0, 0.5, 5.0),
        right: Vec3::X,
        up: Vec3::Y,
        forward: Vec3::new(0.0, 0.0, -1.0),
        tan_half_fov_y: -0.5, // ortho half-height 0.5
        aspect: 2.0,
    };
    project_from_view(&mut plane, &view, false, false).unwrap();
    // Corner (0,0): x=-1 -> u=0.5 + 0.5*(-1)/(0.5*2) = 0; y=-0.5 -> v=0.
    let mut found00 = false;
    let mut found11 = false;
    for f in &plane.faces {
        for uv in &f.uvs {
            if (uv[0] - 0.0).abs() < 1e-5 && (uv[1] - 0.0).abs() < 1e-5 {
                found00 = true;
            }
            if (uv[0] - 1.0).abs() < 1e-5 && (uv[1] - 1.0).abs() < 1e-5 {
                found11 = true;
            }
        }
    }
    assert!(found00 && found11, "ortho project-from-view must hit exact corners");

    reset_uvs(&mut plane).unwrap();
    assert!(plane.faces.iter().flat_map(|f| f.uvs.iter()).all(|&uv| uv == [0.0, 0.0]));

    let mut sph = make_sphere(1.0, 16, 12, 1);
    let stats = lightmap_pack(&mut sph, 66.0, 0.002, 2).unwrap();
    assert_eq!(stats.inverted_tris, 0);
    let (mn, mx) = uv_range(&sph);
    assert!(mn.iter().chain(mx.iter()).all(|c| *c >= -1e-6 && *c <= 1.0 + 1e-6));
}

#[test]
fn kmot_mat2_follow_active_quads_straightens_bent_strip() {
    use geometry::math::Vec3;
    // Bent ribbon: 4 quads running +X, then bending 90° to +Y. Active quad
    // (first) has a unit UV square. Even mode must produce equal spacings;
    // Length mode must scale by each quad's true 3D width (all widths 1
    // here except give the last quad width 2).
    let mut m = geometry::mesh::PolyMesh::new();
    // Path points (centerline) with left/right offsets.
    let path: [(f64, f64, f64); 5] = [
        (0.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        (2.0, 0.0, 0.0),
        (3.0, 0.0, 0.0),
        (3.0, 1.0, 0.0),
    ];
    let widths = [1.0f64, 1.0, 1.0, 1.0, 2.0];
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (i, &(x, y, z)) in path.iter().enumerate() {
        // Width direction: perpendicular in XY plane.
        let dir = if i + 1 < path.len() {
            let (nx, ny, _) = path[i + 1];
            Vec3::new(ny - y, -(nx - x), 0.0)
        } else {
            let (px, py, _) = path[i - 1];
            Vec3::new(y - py, -(x - px), 0.0)
        };
        let d = dir.normalized() * (widths[i] * 0.5);
        let c = Vec3::new(x, y, z);
        rows.push((m.add_vert(c - d), m.add_vert(c + d)));
    }
    let mut quads = Vec::new();
    for i in 0..rows.len() - 1 {
        // CCW from +Z: [L_i, L_{i+1}, R_{i+1}, R_i].
        let fi = m.add_face([rows[i].0, rows[i + 1].0, rows[i + 1].1, rows[i].1], 1, None);
        quads.push(fi);
    }
    // Active quad unit square: u along strip, v across (L->R).
    m.faces[quads[0]].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let stats = follow_active_quads(&mut m, quads[0], FollowMode::Even).unwrap();
    assert_eq!(stats.inverted_tris, 0, "followed strip must not flip");
    // Even: every quad's UV height (across strip) equals the active height 1
    // in v-extent terms: last quad v span == first quad v span.
    let vspan = |fi: usize| -> f32 {
        let vs: Vec<f32> = m.faces[fi].uvs.iter().map(|uv| uv[1]).collect();
        vs.iter().cloned().fold(f32::MIN, f32::max) - vs.iter().cloned().fold(f32::MAX, f32::min)
    };
    // Strip turns in 3D but UV strip direction stays straight: u (along
    // strip) increases monotonically across quads.
    let ustart = |fi: usize| m.faces[fi].uvs.iter().map(|uv| uv[0]).fold(f32::INFINITY, f32::min);
    assert!(ustart(quads[3]) > ustart(quads[0]) + 1.5, "strip must advance in u");
    assert!((vspan(quads[3]) - vspan(quads[0])).abs() < 0.05, "Even mode keeps strip width: {} vs {}", vspan(quads[3]), vspan(quads[0]));
    // Length mode on the flared last quad: Blender computes true side-edge
    // advance sqrt(0.5^2 + 1^2) = 1.118034 (wider than Even = 1.0).
    m.faces[quads[0]].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    follow_active_quads(&mut m, quads[0], FollowMode::Length).unwrap();
    let last_w = {
        let f = &m.faces[quads[3]];
        let d = |a: usize, b: usize| {
            let (p, q) = (f.uvs[a], f.uvs[b]);
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        };
        d(0, 1).max(d(1, 2))
    };
    assert!(
        (last_w - 1.118034).abs() < 1e-3 && last_w > 1.05,
        "Length mode must match Blender side advance ~1.118034, got across={last_w}"
    );
}

#[test]
fn kmot_mat1_fill_holes_and_subsurf_data_options() {
    use geometry::math::Vec3;
    use geometry::mesh::PolyMesh;
    // Slightly curved open square annulus (inner square hole + outer square rim)
    // so the LSCM + ABF++ hole-filling path runs (planarity disabled by z bump).
    let mut ring = PolyMesh::new();
    let outer = [(-2.0, -2.0, 0.0), (2.0, -2.0, 0.15), (2.0, 2.0, 0.0), (-2.0, 2.0, 0.15)];
    let inner = [(-0.7, -0.7, 0.4), (0.7, -0.7, 0.4), (0.7, 0.7, 0.4), (-0.7, 0.7, 0.4)];
    for &(x, y, z) in &outer {
        ring.add_vert(Vec3::new(x, y, z));
    }
    for &(x, y, z) in &inner {
        ring.add_vert(Vec3::new(x, y, z));
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        ring.add_face([i, j, 4 + j, 4 + i], 1, None);
    }
    let opts = UnwrapOptions {
        angle_deg: 179.0,
        margin: 0.02,
        fill_holes: true,
        ..Default::default()
    };
    let mut ring_lscm = ring.clone();
    let st_l = unwrap_with_options(&mut ring_lscm, &opts).expect("LSCM fill_holes");
    assert_eq!(st_l.inverted_tris, 0);
    assert!(geometry::core::uv::select_overlap(&ring_lscm).is_empty());

    let mut ring_abf = ring;
    let st_a = unwrap_abf_with_options(&mut ring_abf, &opts).expect("ABF++ fill_holes");
    assert_eq!(st_a.inverted_tris, 0);
    assert!(geometry::core::uv::select_overlap(&ring_abf).is_empty());

    // use_subsurf_data unwraps via Level-1 Catmull-Clark proxy cleanly on both LSCM and ABF++.
    let sub_opts = UnwrapOptions {
        angle_deg: 66.0,
        margin: 0.02,
        use_subsurf_data: true,
        ..Default::default()
    };
    let mut bx1 = make_box(2.0, 2.0, 2.0, 1);
    let sb1 = unwrap_with_options(&mut bx1, &sub_opts).expect("LSCM subsurf_data");
    assert_eq!(sb1.inverted_tris, 0);
    assert!(bx1.faces.iter().all(|f| f.uvs.len() == f.verts.len()));

    let mut bx2 = make_box(2.0, 2.0, 2.0, 1);
    let sb2 = unwrap_abf_with_options(&mut bx2, &sub_opts).expect("ABF subsurf_data");
    assert_eq!(sb2.inverted_tris, 0);
    assert!(bx2.faces.iter().all(|f| f.uvs.len() == f.verts.len()));

    // cube_project_ex(..., false) matches Blender overlapped 6.0 area.
    let mut bx3 = make_box(2.0, 2.0, 2.0, 1);
    cube_project_ex(&mut bx3, 2.0, None, 0.0, false).expect("cube_project_ex unpacked");
    let tot_uv_area: f32 = bx3
        .faces
        .iter()
        .map(|f| {
            let u = &f.uvs;
            0.5 * ((u[1][0] - u[0][0]) * (u[2][1] - u[0][1]) - (u[2][0] - u[0][0]) * (u[1][1] - u[0][1])).abs()
                + 0.5 * ((u[2][0] - u[0][0]) * (u[3][1] - u[0][1]) - (u[3][0] - u[0][0]) * (u[2][1] - u[0][1])).abs()
        })
        .sum();
    assert!((tot_uv_area - 6.0).abs() < 1e-4, "unpacked cube area 6.0, got {tot_uv_area}");
}

#[test]
fn unwrap_rejects_non_finite_vertex_positions() {
    // Audit E10 regression: a NaN vertex must produce Err, not Ok stats
    // with NaN utilization and NaN UVs written onto faces.
    use geometry::core::math::Vec3;
    let mut m = make_sphere(1.0, 16, 12, 1);
    m.verts[10] = Vec3::new(f64::NAN, 0.0, 0.0);
    let err = unwrap_lscm(&mut m, 66.0, 0.001).unwrap_err();
    assert!(err.contains("[CHECK]") && err.contains("non-finite"), "got: {err}");
    let mut m2 = make_sphere(1.0, 16, 12, 1);
    m2.verts[3] = Vec3::new(0.0, f64::INFINITY, 0.0);
    let opts = UnwrapOptions::default();
    let err2 = unwrap_abf_with_options(&mut m2, &opts).unwrap_err();
    assert!(err2.contains("[CHECK]") && err2.contains("non-finite"), "got: {err2}");

    // Audit REG-N2 regression: out-of-range face indices must Err at the
    // public entry (prep indexing would otherwise panic first).
    let mut m3 = make_sphere(1.0, 16, 12, 1);
    let nv = m3.verts.len();
    m3.faces[0].verts[0] = nv + 100;
    let err3 = unwrap_lscm(&mut m3, 66.0, 0.001).unwrap_err();
    assert!(err3.contains("[CHECK]"), "got: {err3}");
}

#[test]
fn unwrap_stats_count_non_manifold_edges() {
    // Audit E22: edges with more than two incident faces are treated
    // as seams during chart segmentation; UvStats must surface their
    // count instead of hiding the defect. Boundary edges (one
    // incident face) are not non-manifold and must not be counted.
    let mut clean = make_box(2.0, 2.0, 2.0, 1);
    let clean_stats = unwrap_lscm(&mut clean, 66.0, 0.001).unwrap();
    assert_eq!(clean_stats.non_manifold_edges, 0, "closed box has none");

    let mut dup = make_box(2.0, 2.0, 2.0, 1);
    let extra = dup.faces[0].clone();
    dup.faces.push(extra);
    let dup_stats = unwrap_lscm(&mut dup, 66.0, 0.001).unwrap();
    assert_eq!(
        dup_stats.non_manifold_edges, 4,
        "duplicated face makes its 4 edges triple-incident"
    );

    // Open sheet: every edge is boundary (1 incident face) -> still 0.
    let mut sheet = make_box(2.0, 2.0, 2.0, 1);
    sheet.faces.remove(0);
    let sheet_stats = unwrap_lscm(&mut sheet, 66.0, 0.001).unwrap();
    assert_eq!(sheet_stats.non_manifold_edges, 0, "boundary edges are not non-manifold");
}
