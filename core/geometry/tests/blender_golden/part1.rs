use super::*;

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_bevel_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let (out, _) = bevel_edges_ex(
        &mesh,
        &EdgeSelector::All,
        BevelOptions { width: 0.1, segments: 1, ..Default::default() },
        1,
    )
    .expect("bevel must succeed");
    assert_verts_close("bevel_all", &out, &golden_v, "bevel");

    let (seg4, _) = bevel_edges_ex(
        &mesh,
        &EdgeSelector::All,
        BevelOptions { width: 0.1, segments: 4, super_r: 2.0, ..Default::default() },
        1,
    )
    .expect("bevel seg4 must succeed");
    let inv4 = geometry::invariants::MeshInvariants::compute(&seg4);
    assert!(inv4.watertight && inv4.non_manifold_edges == 0, "bevel seg4 watertight: {inv4:?}");
    let want_v4 = golden_v["bevel_seg4"]["verts"].as_array().unwrap().len();
    let want_vol4 = golden_volume(&golden_v, "bevel_seg4");
    eprintln!("bevel_seg4: verts ours={} blender={want_v4} vol ours={} blender={want_vol4}", seg4.verts.len(), inv4.volume);
    assert_eq!(seg4.verts.len(), want_v4, "bevel seg4 vertex count (cubic_subdiv corner grid)");
    assert!((inv4.volume.abs() - want_vol4).abs() < 5e-5, "bevel seg4 volume: ours={} vs blender={want_vol4}", inv4.volume);

    for (amt, section) in [
        (geometry::core::ops::BevelAmountType::Width, "bevel_width"),
        (geometry::core::ops::BevelAmountType::Depth, "bevel_depth"),
    ] {
        let (b_out, _) = bevel_edges_ex(
            &mesh,
            &EdgeSelector::All,
            BevelOptions { width: 0.1, segments: 1, amount_type: amt, ..Default::default() },
            1,
        )
        .expect("bevel Width/Depth");
        assert_verts_close(section, &b_out, &golden_v, section);
    }
}

pub(super) fn golden_volume(v: &serde_json::Value, section: &str) -> f64 {
    record_golden_comparison();
    let verts = sorted_verts(v, section);
    let raw: Vec<[f64; 3]> = v[section]["verts"]
        .as_array()
        .expect("golden verts")
        .iter()
        .map(|p| {
            let a = p.as_array().expect("golden vert triple");
            [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()]
        })
        .collect();
    let _ = verts;
    let mut vol = 0.0;
    for f in v[section]["faces"].as_array().expect("golden faces") {
        let idx: Vec<usize> = f.as_array().expect("golden face").iter().map(|i| i.as_u64().expect("golden face idx") as usize).collect();
        for w in 1..idx.len().saturating_sub(1) {
            let (a, b, c) = (raw[idx[0]], raw[idx[w]], raw[idx[w + 1]]);
            vol += (a[0] * (b[1] * c[2] - b[2] * c[1])
                - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
    }
    vol.abs()
}

pub(super) fn mesh_fan_volume(mesh: &PolyMesh) -> f64 {
    let mut vol = 0.0;
    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        for w in 1..f.verts.len().saturating_sub(1) {
            let b = mesh.verts[f.verts[w]];
            let c = mesh.verts[f.verts[w + 1]];
            vol += a.dot(b.cross(c)) / 6.0;
        }
    }
    vol.abs()
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_bevel_vertical_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let (out, _) = bevel_edges_ex(
        &mesh,
        &EdgeSelector::Vertical,
        BevelOptions { width: 0.1, segments: 1, ..Default::default() },
        1,
    )
    .expect("vertical bevel must succeed");
    let inv = geometry::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "vertical bevel watertight: {inv:?}");
    let want_vol = golden_volume(&golden_v, "bevel_vertical");
    assert!((inv.volume.abs() - want_vol).abs() < 0.08, "volume ours {} vs Blender {want_vol} (within 1%: corner-semantics gap)", inv.volume);
    let want = sorted_verts(&golden_v, "bevel_vertical");
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &want {
        for i in 0..3 { mn[i] = mn[i].min(v[i]); mx[i] = mx[i].max(v[i]); }
    }
    let ours = inv.bbox_min;
    let ours_max = inv.bbox_max;
    for i in 0..3 {
        assert!((ours[i] - mn[i]).abs() < 1e-6 && (ours_max[i] - mx[i]).abs() < 1e-6, "bbox axis {i}: ours {}..{} vs Blender {}..{}", ours[i], ours_max[i], mn[i], mx[i]);
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_solidify_matches() {
    let golden_v = golden();
    let mut quad = PolyMesh::new();
    for &(x, y) in &[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)] {
        quad.add_vert(geometry::core::math::Vec3::new(x, y, 0.0));
    }
    quad.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let out = solidify_mesh(&quad, 0.2, 0.0, false, 1).expect("solidify must succeed");
    assert_verts_close("solidify", &out, &golden_v, "solidify");
}
#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_vertex_bevel_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let corner = mesh
        .verts
        .iter()
        .position(|p| (p.x - 1.0).abs() < 1e-12 && (p.y - 1.0).abs() < 1e-12 && (p.z - 1.0).abs() < 1e-12)
        .expect("corner exists");
    let seg1 = geometry::core::ops::bevel_vertices(&mesh, &[corner], 0.6, 1, 2.0, 1).expect("seg1 vertex bevel");
    assert_verts_close("vertex_bevel_seg1", &seg1, &golden_v, "vertex_bevel_seg1");
    let seg4 = geometry::core::ops::bevel_vertices(&mesh, &[corner], 0.6, 4, 2.0, 1).expect("seg4 vertex bevel");
    let inv = geometry::invariants::MeshInvariants::compute(&seg4);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "seg4 watertight: {inv:?}");
    let want_vol = golden_volume(&golden_v, "vertex_bevel_seg4");
    eprintln!("vertex seg4: ours verts={} faces={} vol={} blender vol={want_vol}", seg4.verts.len(), seg4.faces.len(), inv.volume);
    assert!((inv.volume.abs() - want_vol).abs() < 4e-4, "seg4 volume ours {} vs Blender {want_vol}", inv.volume);
    for (seg, section) in [(3usize, "vertex_bevel_seg3"), (6, "vertex_bevel_seg6")] {
        let ours = geometry::core::ops::bevel_vertices(&mesh, &[corner], 0.6, seg, 2.0, 1)
            .unwrap_or_else(|e| panic!("seg{seg} vertex bevel: {e}"));
        let oinv = geometry::invariants::MeshInvariants::compute(&ours);
        assert!(oinv.watertight && oinv.non_manifold_edges == 0, "seg{seg} watertight: {oinv:?}");
        let want_verts = golden_v[section]["verts"].as_array().expect("golden verts").len();
        let want_faces = golden_v[section]["faces"].as_array().expect("golden faces").len();
        let bvol = golden_volume(&golden_v, section);
        eprintln!("{section}: ours verts={} faces={} vol={} blender verts={want_verts} faces={want_faces} vol={bvol}", ours.verts.len(), ours.faces.len(), oinv.volume);
        assert_eq!(ours.verts.len(), want_verts, "seg{seg} vertex count vs Blender");
        assert!((oinv.volume.abs() - bvol).abs() < 1.6e-3, "seg{seg} volume ours {} vs Blender {bvol}", oinv.volume);
    }
}
#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_extrude_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::ops::extrude_faces(&mesh, &geometry::FaceSelector::Top, 0.5, None, 1).expect("extrude must succeed");
    assert_verts_close("extrude", &out, &golden_v, "extrude");
    assert_eq!(out.faces.len(), 10, "extrude_faces must produce 10-face manifold solid");
}
#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_inset_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::ops::inset_faces_with_options(
        &mesh,
        &geometry::FaceSelector::Top,
        geometry::core::ops::InsetOptions {
            amount: 0.25,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: false,
            boundary: true,
            edge_rail: false,
            interpolate: true,
        },
        1,
    )
    .expect("inset must succeed");
    assert_verts_close("inset", &out, &golden_v, "inset");
}
#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_poke_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::ops::poke_faces(&mesh, &geometry::FaceSelector::All, 1).expect("poke must succeed");
    assert_verts_close("poke", &out, &golden_v, "poke");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_triangulate_matches() {
    let golden_v = golden();
    let mut mesh = PolyMesh::new();
    for &(x, y, z) in &[(0.0,0.0,0.0),(3.0,0.0,0.0),(2.0,2.0,0.0),(0.0,2.0,0.0),(0.0,0.0,1.0),(3.0,0.0,1.0),(2.0,2.0,1.0),(0.0,2.0,1.0)] {
        mesh.add_vert(geometry::core::math::Vec3::new(x, y, z));
    }
    for f in [[0,3,2,1],[4,5,6,7],[0,1,5,4],[1,2,6,5],[2,3,7,6],[3,0,4,7]] {
        mesh.add_face(smallvec::smallvec![f[0], f[1], f[2], f[3]], 1, None);
    }
    let out = geometry::core::ops::triangulate_faces(&mesh, &geometry::FaceSelector::All, 1).expect("triangulate must succeed");
    let round3 = |p: [f64; 3]| [(p[0] * 1e6).round() / 1e6, (p[1] * 1e6).round() / 1e6, (p[2] * 1e6).round() / 1e6];
    let raw: Vec<[f64; 3]> = golden_v["triangulate"]["verts"]
        .as_array()
        .expect("golden verts")
        .iter()
        .map(|p| { let a = p.as_array().unwrap(); [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()] })
        .collect();
    let sort_tri = |mut tri: Vec<[f64; 3]>| -> [[f64; 3]; 3] {
        tri.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        [tri[0], tri[1], tri[2]]
    };
    let key = |t: &[[f64; 3]; 3]| -> Vec<f64> { t.iter().flatten().copied().collect() };
    let by_key = |a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]| {
        key(a).iter().zip(key(b)).fold(std::cmp::Ordering::Equal, |acc, (x, y)| acc.then_with(|| x.total_cmp(&y)))
    };
    let mut want: Vec<[[f64; 3]; 3]> = golden_v["triangulate"]["faces"]
        .as_array()
        .expect("golden faces")
        .iter()
        .map(|f| sort_tri(f.as_array().unwrap().iter().map(|i| round3(raw[i.as_u64().unwrap() as usize])).collect()))
        .collect();
    want.sort_by(&by_key);
    let mut got: Vec<[[f64; 3]; 3]> = out
        .faces
        .iter()
        .map(|f| sort_tri(f.verts.iter().map(|&vi| { let p = out.verts[vi]; round3([p.x, p.y, p.z]) }).collect()))
        .collect();
    got.sort_by(&by_key);
    assert_eq!(got.len(), want.len(), "triangulate: triangle count");
    for (g, w) in got.iter().zip(&want) {
        for (gp, wp) in g.iter().zip(w.iter()) {
            for i in 0..3 {
                assert!((gp[i] - wp[i]).abs() < 1e-9, "triangulate: triangle {g:?} vs Blender {w:?}");
            }
        }
    }
}

fn sorted_triangles_from_golden(v: &serde_json::Value, section: &str) -> Vec<[[f64; 3]; 3]> {
    let round6 = |p: [f64; 3]| [(p[0] * 1e6).round() / 1e6, (p[1] * 1e6).round() / 1e6, (p[2] * 1e6).round() / 1e6];
    let raw: Vec<[f64; 3]> = v[section]["verts"]
        .as_array()
        .expect("golden verts")
        .iter()
        .map(|p| {
            let a = p.as_array().unwrap();
            [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()]
        })
        .collect();
    let sort_tri = |mut tri: Vec<[f64; 3]>| -> [[f64; 3]; 3] {
        tri.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        [tri[0], tri[1], tri[2]]
    };
    let key = |t: &[[f64; 3]; 3]| -> Vec<f64> { t.iter().flatten().copied().collect() };
    let mut tris: Vec<[[f64; 3]; 3]> = v[section]["faces"]
        .as_array()
        .expect("golden faces")
        .iter()
        .map(|f| sort_tri(f.as_array().unwrap().iter().map(|i| round6(raw[i.as_u64().unwrap() as usize])).collect()))
        .collect();
    tris.sort_by(|a, b| key(a).iter().zip(key(b)).fold(std::cmp::Ordering::Equal, |acc, (x, y)| acc.then_with(|| x.total_cmp(&y))));
    tris
}

fn sorted_triangles_from_mesh(mesh: &PolyMesh) -> Vec<[[f64; 3]; 3]> {
    let round6 = |p: [f64; 3]| [(p[0] * 1e6).round() / 1e6, (p[1] * 1e6).round() / 1e6, (p[2] * 1e6).round() / 1e6];
    let sort_tri = |mut tri: Vec<[f64; 3]>| -> [[f64; 3]; 3] {
        tri.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        [tri[0], tri[1], tri[2]]
    };
    let key = |t: &[[f64; 3]; 3]| -> Vec<f64> { t.iter().flatten().copied().collect() };
    let mut tris: Vec<[[f64; 3]; 3]> = mesh
        .faces
        .iter()
        .map(|f| sort_tri(f.verts.iter().map(|&vi| { let p = mesh.verts[vi]; round6([p.x, p.y, p.z]) }).collect()))
        .collect();
    tris.sort_by(|a, b| key(a).iter().zip(key(b)).fold(std::cmp::Ordering::Equal, |acc, (x, y)| acc.then_with(|| x.total_cmp(&y))));
    tris
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k1_beautify_area_matches() {
    let golden_v = golden();
    let mut mesh = PolyMesh::new();
    for &(x, y, z) in &[(0.0, 0.0, 0.0), (2.0, -0.5, 0.0), (3.0, 0.0, 0.0), (2.0, 0.5, 0.0)] {
        mesh.add_vert(geometry::core::math::Vec3::new(x, y, z));
    }
    mesh.add_face(smallvec::smallvec![0, 1, 2], 1, None);
    mesh.add_face(smallvec::smallvec![0, 2, 3], 1, None);
    let out = geometry::core::ops::beautify_faces_with_method(
        &mesh,
        &geometry::FaceSelector::All,
        geometry::core::ops::BeautifyMethod::Area,
        1,
    )
    .expect("beautify AREA must succeed");
    let got = sorted_triangles_from_mesh(&out);
    let want = sorted_triangles_from_golden(&golden_v, "beautify_area");
    assert_eq!(got, want, "K1 beautify AREA triangles must match Blender exactly");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k4_subsurf_catmull_clark_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    for (lvl, cage_key, limit_key) in [
        (1usize, "subsurf_l1_cage", "subsurf_l1"),
        (2, "subsurf_l2_cage", "subsurf_l2"),
    ] {
        let out = geometry::core::ops::subsurf_catmull_clark(&mesh, lvl, 1);
        assert_verts_close(cage_key, &out, &golden_v, cage_key);
        let want_faces = golden_v[cage_key]["faces"].as_array().unwrap().len();
        assert_eq!(out.faces.len(), want_faces, "{cage_key}: face count must match Blender");
        let mut stack = geometry::modifiers::ModifierStack::new();
        stack.push(
            limit_key,
            geometry::modifiers::ModifierKind::SubsurfLimit {
                levels: lvl as u8,
                crease_sharp: false,
                use_limit_surface: true,
                creases: Vec::new(),
                render_levels: None,
                adaptive: false,
            },
        );
        let lim_out = stack.evaluate(&mesh, 1).expect("SubsurfLimit");
        assert_verts_close(limit_key, &lim_out, &golden_v, limit_key);
        let lim_faces = golden_v[limit_key]["faces"].as_array().unwrap().len();
        assert_eq!(lim_out.faces.len(), lim_faces, "{limit_key}: face count");
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k7_boolean_exact_matches() {
    let golden_v = golden();
    let a = make_box(2.0, 2.0, 2.0, 1);
    let mut b = make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 1.0;
    }
    for (op, section) in [
        (geometry::core::boolean::BoolOp::Union, "boolean_union"),
        (geometry::core::boolean::BoolOp::Difference, "boolean_diff"),
        (geometry::core::boolean::BoolOp::Intersect, "boolean_intersect"),
    ] {
        let out = geometry::core::boolean::imesh_boolean_op(&a, &b, op, 1, false, false)
            .unwrap_or_else(|e| panic!("{section}: {e}"));
        let inv = geometry::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{section} watertight: {inv:?}");
        let want_vol = golden_volume(&golden_v, section);
        assert!(
            (inv.volume.abs() - want_vol).abs() < 1e-5,
            "{section}: volume ours {} vs Blender {want_vol}",
            inv.volume
        );
        let want = sorted_verts(&golden_v, section);
        let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &want {
            for i in 0..3 { mn[i] = mn[i].min(v[i]); mx[i] = mx[i].max(v[i]); }
        }
        for i in 0..3 {
            assert!(
                (inv.bbox_min[i] - mn[i]).abs() < 1e-6 && (inv.bbox_max[i] - mx[i]).abs() < 1e-6,
                "{section} bbox axis {i}: ours {}..{} vs Blender {}..{}",
                inv.bbox_min[i], inv.bbox_max[i], mn[i], mx[i]
            );
        }
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k8_smooth_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let mut stack = geometry::modifiers::ModifierStack::new();
    stack.push("smooth", geometry::modifiers::ModifierKind::SmoothBlender { factor: 0.5, iterations: 1 });
    let out = stack.evaluate(&mesh, 1).expect("smooth modifier");
    assert_verts_close("smooth_1", &out, &golden_v, "smooth_1");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k10_simple_deform_twist_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::deform::deform_simple(&mesh, "twist", 'z', 90.0, 0.0, 2, 1)
        .expect("twist deform");
    let inv = geometry::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "twist watertight: {inv:?}");
    let want = sorted_verts(&golden_v, "simple_deform_twist");
    for w in &want {
        let min_d = out
            .verts
            .iter()
            .map(|p| ((p.x - w[0]).powi(2) + (p.y - w[1]).powi(2) + (p.z - w[2]).powi(2)).sqrt())
            .fold(f64::INFINITY, f64::min);
        assert!(min_d < 1e-6, "twist corner {w:?} missing from our mesh (nearest dist {min_d})");
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k13_convex_hull_matches() {
    let golden_v = golden();
    let mut cloud = PolyMesh::new();
    let pts = [
        (1.0, 0.0, 0.0), (-1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, -1.0, 0.0),
        (0.0, 0.0, 1.0), (0.0, 0.0, -1.0), (0.1, 0.2, 0.1), (-0.2, -0.1, 0.15),
    ];
    for &(x, y, z) in &pts {
        cloud.add_vert(geometry::core::math::Vec3::new(x, y, z));
    }
    let idxs: Vec<usize> = (0..pts.len()).collect();
    let out = geometry::core::ops::hull_verts(&cloud, &idxs, 1).expect("convex hull");
    let inv = geometry::invariants::MeshInvariants::compute(&out);
    let want_vol = golden_volume(&golden_v, "convex_hull");
    assert!((inv.volume.abs() - want_vol).abs() < 1e-6, "hull volume ours {} vs Blender {want_vol}", inv.volume);
    let mut used: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    for f in &out.faces {
        for &vi in &f.verts {
            used.insert(vi);
        }
    }
    let mut got: Vec<[f64; 3]> = used.iter().map(|&vi| { let p = out.verts[vi]; [p.x, p.y, p.z] }).collect();
    got.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
    let want = sorted_verts(&golden_v, "convex_hull");
    assert_eq!(got.len(), want.len(), "hull vertex count");
    for (g, w) in got.iter().zip(&want) {
        for i in 0..3 {
            assert!((g[i] - w[i]).abs() < 1e-6, "hull vert {g:?} vs Blender {w:?}");
        }
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k13_dual_mesh_and_geonode_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::ops::dual_mesh(&mesh, 1).expect("dual_mesh op");
    assert_verts_close("dual_mesh", &out, &golden_v, "dual_mesh");
    assert_eq!(out.faces.len(), golden_v["dual_mesh"]["faces"].as_array().unwrap().len());

    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("c".into(), geometry::nodes::GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
    nodes.insert("d".into(), geometry::nodes::GeoNodeKind::DualMesh { input: "c".into() });
    let g = geometry::nodes::GeometryNodeGraph { nodes, output_node: "d".into() };
    let gn_out = g.evaluate_mesh(&std::collections::BTreeMap::new()).expect("GeoNode DualMesh");
    assert_verts_close("geonode_dual_mesh", &gn_out, &golden_v, "dual_mesh");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k14_shrinkwrap_nearest_matches() {
    let golden_v = golden();
    let target = make_box(2.0, 2.0, 2.0, 1);
    let src = make_box(1.0, 1.0, 1.0, 1);
    let mut stack = geometry::modifiers::ModifierStack::new();
    stack.push(
        "sw",
        geometry::modifiers::ModifierKind::Shrinkwrap {
            target: Box::new(target),
            offset: 0.0,
            method: geometry::modifiers::ShrinkwrapMethod::NearestSurface,
            snap_mode: geometry::modifiers::ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: true,
            aux_target: None,
            cull_face: Default::default(),
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let out = stack.evaluate(&src, 1).expect("shrinkwrap modifier");
    let want = sorted_verts(&golden_v, "shrinkwrap_nearest");
    assert_eq!(out.verts.len(), want.len(), "shrinkwrap vert count");
    for (p, w) in out.verts.iter().zip(&want) {
        let p_max = p.x.abs().max(p.y.abs()).max(p.z.abs());
        let w_max = w[0].abs().max(w[1].abs()).max(w[2].abs());
        assert!((p_max - 1.0).abs() < 1e-6 && (w_max - 1.0).abs() < 1e-6, "must land on target cube surface: ours={p:?} blender={w:?}");
        let mut pa = [p.x.abs(), p.y.abs(), p.z.abs()];
        let mut wa = [w[0].abs(), w[1].abs(), w[2].abs()];
        pa.sort_by(|a, b| a.total_cmp(b));
        wa.sort_by(|a, b| a.total_cmp(b));
        for i in 0..3 {
            assert!((pa[i] - wa[i]).abs() < 1e-6, "shrinkwrap sorted |coords| ours={pa:?} vs blender={wa:?}");
        }
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k15_mirror_x_matches() {
    let golden_v = golden();
    let mut mesh = make_box(2.0, 2.0, 2.0, 1);
    for v in &mut mesh.verts {
        v.x += 2.0;
    }
    let out = geometry::core::ops::mirror_mesh(&mesh, 'x', true, 1).expect("mirror_mesh");
    assert_verts_close("mirror_x", &out, &golden_v, "mirror_x");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k17_array_linear_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let out = geometry::core::ops::array_linear(&mesh, 3, geometry::core::math::Vec3::new(3.0, 0.0, 0.0), false, 1)
        .expect("array_linear");
    assert_verts_close("array_linear", &out, &golden_v, "array_linear");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k18_knife_bisect_plane_matches() {
    let golden_v = golden();
    let mesh = make_box(2.0, 2.0, 2.0, 1);
    let cut = [
        geometry::core::math::Vec3::new(-1.0, -1.0, 0.25),
        geometry::core::math::Vec3::new(1.0, -1.0, 0.25),
        geometry::core::math::Vec3::new(1.0, 1.0, 0.25),
        geometry::core::math::Vec3::new(-1.0, 1.0, 0.25),
        geometry::core::math::Vec3::new(-1.0, -1.0, 0.25),
    ];
    let out = geometry::core::ops::knife_cut(&mesh, &cut, 1).expect("knife_cut");
    assert_verts_close("bisect_plane", &out, &golden_v, "bisect_plane");
    assert_eq!(
        out.faces.len(),
        golden_v["bisect_plane"]["faces"].as_array().unwrap().len(),
        "bisect_plane face count"
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_geonode_set_position_matches() {
    let golden_v = golden();
    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("c".into(), geometry::nodes::GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
    nodes.insert(
        "t".into(),
        geometry::nodes::GeoNodeKind::Transform {
            input: "c".into(),
            translate: [0.25, -0.5, 1.0],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );
    let g = geometry::nodes::GeometryNodeGraph { nodes, output_node: "t".into() };
    let out = g.evaluate_mesh(&std::collections::BTreeMap::new()).expect("GeoNode Transform/SetPosition");
    assert_verts_close("geonode_set_position", &out, &golden_v, "geonode_set_position");
}

fn make_open_dome_mesh() -> PolyMesh {
    let mut mesh = PolyMesh::new();
    mesh.add_vert(geometry::core::math::Vec3::new(0.0, 0.0, 1.0));
    for k in 0..4 {
        let ang = k as f64 * std::f64::consts::FRAC_PI_2;
        mesh.add_vert(geometry::core::math::Vec3::new(0.7 * ang.cos(), 0.7 * ang.sin(), 0.7));
    }
    for k in 0..4 {
        let ang = k as f64 * std::f64::consts::FRAC_PI_2;
        mesh.add_vert(geometry::core::math::Vec3::new(1.0 * ang.cos(), 1.0 * ang.sin(), 0.0));
    }
    for k in 0..4 {
        let kn = (k + 1) % 4;
        mesh.add_face(smallvec::smallvec![0, 1 + k, 1 + kn], 1, None);
        mesh.add_face(smallvec::smallvec![1 + k, 5 + k, 5 + kn, 1 + kn], 1, None);
    }
    mesh
}

pub(super) fn golden_uv_area(v: &serde_json::Value, section: &str) -> f64 {
    record_golden_comparison();
    let mut area = 0.0f64;
    for f in v[section]["uvs"].as_array().expect("golden uvs") {
        let pts: Vec<[f64; 2]> = f
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let a = p.as_array().unwrap();
                [a[0].as_f64().unwrap(), a[1].as_f64().unwrap()]
            })
            .collect();
        for w in 1..pts.len().saturating_sub(1) {
            area += 0.5
                * ((pts[w][0] - pts[0][0]) * (pts[w + 1][1] - pts[0][1])
                    - (pts[w][1] - pts[0][1]) * (pts[w + 1][0] - pts[0][0]))
                    .abs();
        }
    }
    area
}

pub(super) fn mesh_uv_area(mesh: &PolyMesh) -> f64 {
    let mut area = 0.0f64;
    for fi in 0..mesh.faces.len() {
        let uvs = &mesh.faces[fi].uvs;
        for [a, b, c] in mesh.triangulate_face_corners(fi) {
            let (pa, pb, pc) = (uvs[a], uvs[b], uvs[c]);
            area += 0.5
                * (((pb[0] - pa[0]) as f64) * ((pc[1] - pa[1]) as f64)
                    - ((pb[1] - pa[1]) as f64) * ((pc[0] - pa[0]) as f64))
                    .abs();
        }
    }
    area
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_uv_unwrap_abf_and_lscm_match_quality() {
    let golden_v = golden();
    for (use_abf, section) in [(true, "uv_unwrap_abf"), (false, "uv_unwrap_lscm")] {
        let mut dome = make_open_dome_mesh();
        let stats = if use_abf {
            geometry::core::surface::uv::unwrap_abf(&mut dome, 180.0, 0.02).expect("ABF unwrap")
        } else {
            geometry::core::surface::uv::unwrap_lscm(&mut dome, 180.0, 0.02).expect("LSCM unwrap")
        };
        let want_faces = golden_v[section]["uvs"].as_array().unwrap().len();
        assert_eq!(dome.faces.len(), want_faces, "{section} face count");
        assert_eq!(stats.charts, 1, "{section}: open dome must unwrap as 1 island");
        assert_eq!(stats.inverted_tris, 0, "{section}: must have 0 inverted UV tris");
        assert!(
            geometry::core::surface::uv::select_overlap(&dome).is_empty(),
            "{section}: must have 0 UV overlap"
        );
        let b_area = golden_uv_area(&golden_v, section);
        let o_area = mesh_uv_area(&dome);
        eprintln!("{section}: uv_area ours={o_area:.4} blender={b_area:.4}");
        let uv_tol = if use_abf { 0.08 } else { 0.13 };
        assert!(
            (o_area - b_area).abs() < uv_tol,
            "{section}: atlas coverage ours={o_area:.4} vs Blender={b_area:.4} (tol={uv_tol})"
        );
        for f in &dome.faces {
            for uv in &f.uvs {
                assert!(
                    uv[0].is_finite() && uv[1].is_finite() && uv[0] >= -1e-5 && uv[0] <= 1.0 + 1e-5 && uv[1] >= -1e-5 && uv[1] <= 1.0 + 1e-5,
                    "{section}: UV out of [0,1]^2: {uv:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_uv_smart_and_cube_project_match() {
    let golden_v = golden();
    let mut cube_smart = make_box(2.0, 2.0, 2.0, 1);
    geometry::core::surface::uv::smart_uv_project(&mut cube_smart, 66.0, 0.02, 0.0)
        .expect("smart_uv_project");
    let islands = geometry::core::surface::uv::uv_islands(&cube_smart);
    assert_eq!(islands.len(), 6, "smart_uv_project on cube must produce 6 islands");
    assert!(
        geometry::core::surface::uv::select_overlap(&cube_smart).is_empty(),
        "smart_uv_project must have 0 UV overlap"
    );
    let b_smart_area = golden_uv_area(&golden_v, "uv_smart_project");
    let o_smart_area = mesh_uv_area(&cube_smart);
    eprintln!("uv_smart_project: area ours={o_smart_area:.4} blender={b_smart_area:.4}");
    assert!(
        (o_smart_area - b_smart_area).abs() < 1e-3,
        "smart_uv_project coverage ours={o_smart_area} vs Blender={b_smart_area}"
    );

    let mut cube_proj = make_box(2.0, 2.0, 2.0, 1);
    let cube_stats = geometry::core::surface::uv::cube_project(&mut cube_proj, 2.0, None, 0.0)
        .expect("cube_project");
    assert_eq!(cube_stats.charts, 6, "cube_project on cube must produce 6 islands");
    assert_eq!(cube_stats.inverted_tris, 0, "cube_project must have 0 inverted tris");
    let b_cube_area = golden_uv_area(&golden_v, "uv_cube_project");
    let o_cube_area = mesh_uv_area(&cube_proj);
    eprintln!("uv_cube_project: area ours={o_cube_area:.4} blender={b_cube_area:.4}");
    assert!((b_cube_area - 6.0).abs() < 1e-4, "Blender cube_project golden must be 6.0");
    assert!(
        (o_cube_area - b_cube_area).abs() < 1e-4,
        "default cube_project area {o_cube_area} vs Blender {b_cube_area}"
    );

    let mut cube_packed = make_box(2.0, 2.0, 2.0, 1);
    geometry::core::surface::uv::cube_project_ex(&mut cube_packed, 2.0, None, 0.0, true)
        .expect("cube_project_ex packed");
    assert!(
        geometry::core::surface::uv::select_overlap(&cube_packed).is_empty(),
        "packed cube_project_ex must have 0 UV overlap"
    );
    let o_packed_area = mesh_uv_area(&cube_packed);
    let b_packed_ref = golden_uv_area(&golden_v, "uv_pack_cube");
    eprintln!("cube_project_ex(packed): area ours={o_packed_area:.5} (margin=0 exact=0.66667; blender margin=0.02 ref={b_packed_ref:.5})");
    assert!(
        (o_packed_area - (2.0 / 3.0)).abs() < 1e-4 && o_packed_area > b_packed_ref,
        "packed cube_project_ex(margin=0) coverage ours={o_packed_area} vs ideal 2/3 (and > margin=0.02 ref {b_packed_ref})"
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k_gp8_cubic_ease_matches() {
    let golden_v = golden();
    let want: Vec<f64> = golden_v["gp_cubic_ease"]["samples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    let s0 = [geometry::grease_pencil::GpStrokeData::new(vec![
        geometry::core::math::Vec3::new(0.0, 0.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 0.0, 0.0),
    ])];
    let s1 = [geometry::grease_pencil::GpStrokeData::new(vec![
        geometry::core::math::Vec3::new(0.0, 1.0, 0.0),
        geometry::core::math::Vec3::new(1.0, 1.0, 0.0),
    ])];
    let params = geometry::grease_pencil::GpInterpolateParams {
        ease_kind: geometry::grease_pencil::GpEaseKind::Cubic,
        ease_dir: geometry::grease_pencil::GpEaseDir::InOut,
        ..Default::default()
    };
    for (i, &w) in want.iter().enumerate() {
        let t = i as f64 / 8.0;
        let mid = geometry::grease_pencil::interpolate_strokes_between_frames(&s0, &s1, t, &params)
            .expect("K-GP8 interpolate");
        assert!(
            (mid[0].points[0].y - w).abs() < 1e-9,
            "K-GP8 cubic ease at t={t}: ours={} vs Blender={w}",
            mid[0].points[0].y
        );
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k11_sculpt_kelvinlet_grab_matches() {
    let golden_v = golden();
    let rs = golden_v["sculpt_kelvinlet_grab"]["rs"].as_f64().unwrap();
    let ratios: Vec<(f64, f64)> = golden_v["sculpt_kelvinlet_grab"]["ratios"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            let a = pair.as_array().unwrap();
            (a[0].as_f64().unwrap(), a[1].as_f64().unwrap())
        })
        .collect();
    let mut grid = PolyMesh::new();
    let xs: Vec<f64> = ratios.iter().map(|&(r, _)| r).collect();
    for &x in &xs {
        grid.add_vert(geometry::core::math::Vec3::new(x, 0.0, 0.0));
        grid.add_vert(geometry::core::math::Vec3::new(x, 0.5, 0.0));
    }
    for i in 0..(xs.len() - 1) {
        let b = i * 2;
        grid.add_face(smallvec::smallvec![b, b + 2, b + 3, b + 1], 1, None);
    }
    let out = geometry::core::deform::deform_sculpt_ex(
        &grid,
        geometry::core::deform::SculptMode::ElasticDeform,
        geometry::core::math::Vec3::ZERO,
        rs,
        1.0,
        geometry::core::math::Vec3::Z,
        0,
        geometry::core::deform::SculptParams::default(),
        1,
    )
    .expect("Kelvinlet Grab sculpt");
    for (i, &(r, want_ratio)) in ratios.iter().enumerate() {
        let got_z = out.verts[i * 2].z;
        assert!(
            (got_z - want_ratio).abs() < 1e-9,
            "Kelvinlet Grab ratio at r={r}: ours={got_z} vs Blender={want_ratio}"
        );
    }
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k14_shrinkwrap_target_project_matches() {
    use geometry::core::math::Vec3;
    let golden_v = golden();
    let target = geometry::core::primitives::make_sphere(1.0, 16, 10, 1);
    let mut src = PolyMesh::new();
    for j in 0..4 {
        let y = -0.5 + (j as f64) / 3.0;
        for i in 0..4 {
            let x = -0.5 + (i as f64) / 3.0;
            src.add_vert(Vec3::new(x, y, 1.5));
        }
    }
    for j in 0..3 {
        for i in 0..3 {
            let a = j * 4 + i;
            src.add_face(smallvec::smallvec![a, a + 1, a + 5, a + 4], 1, None);
        }
    }
    let mut stack = geometry::modifiers::ModifierStack::new();
    stack.push(
        "sw_tp",
        geometry::modifiers::ModifierKind::Shrinkwrap {
            target: Box::new(target),
            offset: 0.1,
            method: geometry::modifiers::ShrinkwrapMethod::TargetProject,
            snap_mode: geometry::modifiers::ShrinkwrapSnapMode::OnSurface,
            project_axis: None,
            project_limit: 0.0,
            allow_positive_direction: true,
            allow_negative_direction: true,
            aux_target: None,
            cull_face: Default::default(),
            subsurf_levels: 0,
            vgroup: None,
        },
    );
    let out = stack.evaluate(&src, 1).expect("Shrinkwrap TargetProject");
    let want = sorted_verts(&golden_v, "shrinkwrap_target_project");
    let got = sorted_mesh_verts(&out);
    assert_eq!(got.len(), want.len(), "TargetProject vert count");
    let max_diff = out
        .verts
        .iter()
        .map(|g| {
            want.iter()
                .map(|w| (g.x - w[0]).abs().max((g.y - w[1]).abs()).max((g.z - w[2]).abs()))
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0.0f64, f64::max);
    eprintln!("shrinkwrap_target_project: max_diff={max_diff:.6}");
    assert!(max_diff < 5e-4, "TargetProject max diff {max_diff}");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_k6_solidify_nonmanifold_matches() {
    use geometry::core::math::Vec3;
    let golden_v = golden();
    let mut mesh = PolyMesh::new();
    let pts = [
        (0.0, 0.0, 0.0),
        (0.0, 0.0, 1.0),
        (1.0, 0.0, 0.0),
        (1.0, 0.0, 1.0),
        (0.0, 1.0, 0.0),
        (0.0, 1.0, 1.0),
        (-1.0, 0.0, 0.0),
        (-1.0, 0.0, 1.0),
    ];
    for &(x, y, z) in &pts {
        mesh.add_vert(Vec3::new(x, y, z));
    }
    mesh.add_face(smallvec::smallvec![0, 2, 3, 1], 1, None);
    mesh.add_face(smallvec::smallvec![0, 4, 5, 1], 1, None);
    mesh.add_face(smallvec::smallvec![0, 6, 7, 1], 1, None);
    let out = geometry::core::deform::solidify_mesh_nonmanifold(&mesh, 0.1, 0.0, false, 1)
        .expect("solidify_mesh_nonmanifold");
    let inv = geometry::invariants::MeshInvariants::compute(&out);
    assert!(
        inv.watertight && inv.non_manifold_edges == 0,
        "solidify_nonmanifold watertight: {inv:?}"
    );
    let want_vol = golden_volume(&golden_v, "solidify_nonmanifold");
    eprintln!(
        "solidify_nonmanifold: vol ours={:.6} blender={want_vol:.6}",
        inv.volume
    );
    assert!(
        (inv.volume.abs() - want_vol).abs() < 1e-5,
        "solidify_nonmanifold volume ours={} vs Blender={want_vol}",
        inv.volume
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_uv_projections_and_abf_options_match() {
    use geometry::core::math::Vec3;
    use std::collections::BTreeSet;
    let golden_v = golden();

    let mut dome = make_open_dome_mesh();
    let opts = geometry::core::surface::uv::UnwrapOptions {
        angle_deg: 179.0,
        margin: 0.02,
        correct_aspect: true,
        image_aspect: 2.0,
        minimize_stretch_iterations: 4,
        ..Default::default()
    };
    let st = geometry::core::surface::uv::unwrap_abf_with_options(&mut dome, &opts)
        .expect("unwrap_abf_with_options");
    assert_eq!(st.charts, 1);
    assert_eq!(st.inverted_tris, 0);
    assert!(geometry::core::surface::uv::select_overlap(&dome).is_empty());

    let mut fq = PolyMesh::new();
    for &(x, y) in &[
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (2.0, 0.2),
        (2.0, 1.2),
        (3.0, 0.6),
        (3.0, 1.6),
    ] {
        fq.add_vert(Vec3::new(x, y, 0.0));
    }
    fq.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    fq.add_face(smallvec::smallvec![1, 4, 5, 2], 1, None);
    fq.add_face(smallvec::smallvec![4, 6, 7, 5], 1, None);
    fq.faces[0].uvs = vec![[0.0, 0.0], [0.25, 0.0], [0.25, 0.25], [0.0, 0.25]];
    fq.faces[1].uvs = vec![[0.0, 0.0]; 4];
    fq.faces[2].uvs = vec![[0.0, 0.0]; 4];
    geometry::core::surface::uv::follow_active_quads(
        &mut fq,
        0,
        geometry::core::surface::uv::FollowMode::LengthAverage,
    )
    .expect("follow_active_quads");
    let b_fq_area = golden_uv_area(&golden_v, "uv_follow_active_quads");
    let o_fq_area = mesh_uv_area(&fq);
    eprintln!("uv_follow_active_quads: area ours={o_fq_area:.5} blender={b_fq_area:.5}");
    assert!(
        (o_fq_area - b_fq_area).abs() < 1e-4,
        "follow_active_quads UV area ours={o_fq_area} vs Blender={b_fq_area}"
    );

    let mut cyl = PolyMesh::new();
    let seg = 12usize;
    let mut bot = Vec::new();
    let mut top = Vec::new();
    for i in 0..seg {
        let a = (i as f64) * std::f64::consts::TAU / (seg as f64);
        bot.push(cyl.add_vert(Vec3::new(a.cos(), a.sin(), -1.0)));
        top.push(cyl.add_vert(Vec3::new(a.cos(), a.sin(), 1.0)));
    }
    for i in 0..seg {
        let j = (i + 1) % seg;
        cyl.add_face(smallvec::smallvec![bot[i], bot[j], top[j], top[i]], 1, None);
    }
    let cyl_st = geometry::core::surface::uv::cylinder_project(&mut cyl, Vec3::Z, None, &BTreeSet::new())
        .expect("cylinder_project");
    assert_eq!(cyl_st.inverted_tris, 0);
    let b_cyl_area = golden_uv_area(&golden_v, "uv_cylinder_project");
    let o_cyl_area = mesh_uv_area(&cyl);
    eprintln!("uv_cylinder_project: area ours={o_cyl_area:.4} blender={b_cyl_area:.4}");
    assert!(
        (o_cyl_area - b_cyl_area).abs() < 1e-4,
        "cylinder UV coverage ours={o_cyl_area} vs Blender={b_cyl_area}"
    );

    let mut sph = geometry::core::primitives::make_sphere(1.0, 12, 8, 1);
    let sph_st = geometry::core::surface::uv::sphere_project(&mut sph, Vec3::Z, None, &BTreeSet::new())
        .expect("sphere_project");
    assert_eq!(sph_st.inverted_tris, 0);
    let b_sph_area = golden_uv_area(&golden_v, "uv_sphere_project");
    let o_sph_area = mesh_uv_area(&sph);
    eprintln!("uv_sphere_project: area ours={o_sph_area:.4} blender={b_sph_area:.4}");
    assert!(
        (o_sph_area - b_sph_area).abs() < 1e-4,
        "sphere UV coverage ours={o_sph_area} vs Blender={b_sph_area}"
    );
}

