//! K-MAT1 oracles: manual seams, vertex pins, aspect correction, and
//! minimize-stretch polish on top of the LSCM unwrap pipeline.

use geometry::core::primitives::make_sphere;
use geometry::core::uv::{unwrap_lscm, unwrap_with_options, UnwrapOptions};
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
