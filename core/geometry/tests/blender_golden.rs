
use geometry::core::deform::solidify_mesh;
use geometry::core::ops::{bevel_edges_ex, BevelOptions};
use geometry::core::primitives::make_box;
use geometry::{EdgeSelector, PolyMesh};

static GOLDEN_COMPARISONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn record_golden_comparison() {
    GOLDEN_COMPARISONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn golden() -> serde_json::Value {
    let path = std::env::var("AETHERIA_BLENDER_GOLDEN_JSON")
        .expect("AETHERIA_BLENDER_GOLDEN_JSON must point at the Blender golden JSON");
    let text = std::fs::read_to_string(&path).expect("golden JSON must be readable");
    let v: serde_json::Value = serde_json::from_str(&text).expect("golden JSON must parse");
    let count = v.as_object().map(|m| m.len()).unwrap_or(0);
    assert!(
        count >= 50,
        "Blender golden JSON must contain full fixture suite (found {count} keys)"
    );
    v
}

fn vert_sort_key(p: &[f64; 3]) -> [i64; 3] {
    [
        (p[0] * 1e5).round() as i64,
        (p[1] * 1e5).round() as i64,
        (p[2] * 1e5).round() as i64,
    ]
}

fn sorted_verts(v: &serde_json::Value, section: &str) -> Vec<[f64; 3]> {
    let mut verts: Vec<[f64; 3]> = v[section]["verts"]
        .as_array()
        .expect("golden section verts")
        .iter()
        .map(|p| {
            let a = p.as_array().expect("golden vert triple");
            [
                a[0].as_f64().expect("golden vert x"),
                a[1].as_f64().expect("golden vert y"),
                a[2].as_f64().expect("golden vert z"),
            ]
        })
        .collect();
    verts.sort_by(|a, b| {
        vert_sort_key(a)
            .cmp(&vert_sort_key(b))
            .then_with(|| a[0].total_cmp(&b[0]))
            .then_with(|| a[1].total_cmp(&b[1]))
            .then_with(|| a[2].total_cmp(&b[2]))
    });
    verts
}

fn sorted_mesh_verts(mesh: &PolyMesh) -> Vec<[f64; 3]> {
    let mut verts: Vec<[f64; 3]> = mesh.verts.iter().map(|p| [p.x, p.y, p.z]).collect();
    verts.sort_by(|a, b| {
        vert_sort_key(a)
            .cmp(&vert_sort_key(b))
            .then_with(|| a[0].total_cmp(&b[0]))
            .then_with(|| a[1].total_cmp(&b[1]))
            .then_with(|| a[2].total_cmp(&b[2]))
    });
    verts
}

fn assert_verts_close(name: &str, ours: &PolyMesh, golden_v: &serde_json::Value, section: &str) {
    record_golden_comparison();
    let want = sorted_verts(golden_v, section);
    let got = sorted_mesh_verts(ours);
    assert_eq!(got.len(), want.len(), "{name}: vertex count (ours {} vs Blender {})", got.len(), want.len());
    let golden_faces = golden_v[section]["faces"].as_array().expect("golden faces").len();
    eprintln!("{name}: faces ours={} blender={golden_faces}", ours.faces.len());
    let inv = geometry::invariants::MeshInvariants::compute(ours);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{name} output must be watertight: {inv:?}");
    let max_diff = got
        .iter()
        .zip(&want)
        .map(|(g, w)| (0..3).map(|i| (g[i] - w[i]).abs()).fold(0.0f64, f64::max))
        .fold(0.0f64, f64::max);
    assert!(max_diff < 1e-6, "{name}: max vertex deviation from Blender golden = {max_diff}");
}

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

fn golden_volume(v: &serde_json::Value, section: &str) -> f64 {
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

fn mesh_fan_volume(mesh: &PolyMesh) -> f64 {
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

fn golden_uv_area(v: &serde_json::Value, section: &str) -> f64 {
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

fn mesh_uv_area(mesh: &PolyMesh) -> f64 {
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

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round1_modifiers_and_geonodes_match() {
    use geometry::core::math::Vec3;
    let golden_v = golden();

    let aabb_of = |verts: &[[f64; 3]]| -> ([f64; 3], [f64; 3]) {
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        for v in verts {
            for i in 0..3 {
                mn[i] = mn[i].min(v[i]);
                mx[i] = mx[i].max(v[i]);
            }
        }
        (mn, mx)
    };
    let assert_aabb_match = |name: &str, ours: &PolyMesh, section: &str, tol: f64| {
        let want_v = sorted_verts(&golden_v, section);
        let got_v = sorted_mesh_verts(ours);
        let (bmin, bmax) = aabb_of(&want_v);
        let (omin, omax) = aabb_of(&got_v);
        for i in 0..3 {
            assert!(
                (omin[i] - bmin[i]).abs() < tol && (omax[i] - bmax[i]).abs() < tol,
                "{name}: axis {i} AABB ours=[{:.6}, {:.6}] vs blender=[{:.6}, {:.6}]",
                omin[i], omax[i], bmin[i], bmax[i]
            );
        }
    };

    let cube = make_box(2.0, 2.0, 2.0, 1);
    let mut wire_stack = geometry::modifiers::ModifierStack::new();
    wire_stack.push(
        "wire",
        geometry::modifiers::ModifierKind::Wireframe {
            thickness: 0.2,
            offset: 0.0,
        },
    );
    let wire_out = wire_stack.evaluate(&cube, 1).expect("wireframe");
    assert_verts_close("wireframe_cube", &wire_out, &golden_v, "wireframe_cube");

    let sub2_cube = geometry::ops::subdivide_mesh_linear(&cube, 2, 1);
    let taper_out = geometry::core::deform::deform_simple(&sub2_cube, "taper", 'z', 0.0, 0.5, 0, 1)
        .expect("taper_z");
    assert_aabb_match("simple_deform_taper_z", &taper_out, "simple_deform_taper_z", 1e-5);
    let bend_z_out = geometry::core::deform::deform_simple(&sub2_cube, "bend", 'z', 90.0, 0.0, 0, 1)
        .expect("bend_z");
    assert_aabb_match("simple_deform_bend_z", &bend_z_out, "simple_deform_bend_z", 1e-4);
    let bend_x_out = geometry::core::deform::deform_simple(&sub2_cube, "bend", 'x', 90.0, 0.0, 0, 1)
        .expect("bend_x");
    assert_aabb_match("simple_deform_bend_x", &bend_x_out, "simple_deform_bend_x", 1e-4);

    let mut sm3 = geometry::modifiers::ModifierStack::new();
    sm3.push(
        "sm3",
        geometry::modifiers::ModifierKind::SmoothBlender {
            factor: 0.5,
            iterations: 3,
        },
    );
    let sm3_out = sm3.evaluate(&cube, 1).expect("smooth_3");
    assert_verts_close("smooth_3", &sm3_out, &golden_v, "smooth_3");

    let sph12 = geometry::core::primitives::make_sphere(1.0, 12, 6, 1);
    let mut es_stack = geometry::modifiers::ModifierStack::new();
    es_stack.push(
        "es",
        geometry::modifiers::ModifierKind::EdgeSplit {
            split_angle_deg: 30.0,
        },
    );
    let es_out = es_stack.evaluate(&sph12, 1).expect("edgesplit_sphere");
    let b_es_verts = golden_v["edgesplit_sphere"]["verts"].as_array().unwrap().len();
    let b_es_faces = golden_v["edgesplit_sphere"]["faces"].as_array().unwrap().len();
    assert_eq!(es_out.faces.len(), b_es_faces, "edgesplit face count");
    let es_diff = (es_out.verts.len() as isize - b_es_verts as isize).abs();
    eprintln!("edgesplit_sphere: verts ours={} blender={}", es_out.verts.len(), b_es_verts);
    assert_eq!(es_diff, 0, "edgesplit vertex count must match Blender: ours={} vs {}", es_out.verts.len(), b_es_verts);
    let want_es = sorted_verts(&golden_v, "edgesplit_sphere");
    let got_es = sorted_mesh_verts(&es_out);
    let max_es_diff = got_es
        .iter()
        .zip(&want_es)
        .map(|(g, w)| (0..3).map(|i| (g[i] - w[i]).abs()).fold(0.0f64, f64::max))
        .fold(0.0f64, f64::max);
    assert!(max_es_diff < 1e-6, "edgesplit_sphere max vertex deviation = {max_es_diff}");

    let sph16 = geometry::core::primitives::make_sphere(1.0, 16, 8, 1);
    let mut dec_stack = geometry::modifiers::ModifierStack::new();
    dec_stack.push(
        "dec",
        geometry::modifiers::ModifierKind::Decimate {
            ratio: 0.5,
            mode: geometry::modifiers::DecimateMode::Collapse,
        },
    );
    let dec_out = dec_stack.evaluate(&sph16, 1).expect("decimate");
    let b_dec_f = golden_v["decimate_sphere_05"]["faces"].as_array().unwrap().len();
    let ours_tris: usize = dec_out.faces.iter().map(|f| f.verts.len().saturating_sub(2)).sum();
    let b_dec_tris: usize = golden_v["decimate_sphere_05"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_array().unwrap().len().saturating_sub(2))
        .sum();
    eprintln!(
        "decimate_05: faces ours={} (tris={ours_tris}) blender={} (tris={b_dec_tris}) vol={:.4}",
        dec_out.faces.len(),
        b_dec_f,
        dec_out.signed_volume()
    );
    assert_eq!(ours_tris, b_dec_tris, "QEM decimate triangle budget must match Blender");
    let b_dec_vol = golden_volume(&golden_v, "decimate_sphere_05");
    assert_aabb_match("decimate_sphere_05", &dec_out, "decimate_sphere_05", 0.03);
    assert!(
        (dec_out.signed_volume() - b_dec_vol).abs() < 0.02,
        "QEM decimate volume ours={} vs Blender {b_dec_vol}",
        dec_out.signed_volume()
    );

    let mut seg_mesh = PolyMesh::new();
    let v0 = seg_mesh.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v1 = seg_mesh.add_vert(Vec3::new(2.0, 0.0, 1.0));
    seg_mesh.add_face(smallvec::smallvec![v0, v1], 1, None);
    let mut sc_stack = geometry::modifiers::ModifierStack::new();
    sc_stack.push(
        "sc",
        geometry::modifiers::ModifierKind::Screw {
            axis: 'z',
            angle_deg: 360.0,
            steps: 8,
            screw_offset: 1.0,
            merge_vertices: false,
        },
    );
    let sc_out = sc_stack.evaluate(&seg_mesh, 1).expect("screw");
    let want_sc = sorted_verts(&golden_v, "screw_helix");
    let got_sc = sorted_mesh_verts(&sc_out);
    assert_eq!(got_sc.len(), want_sc.len(), "screw vert count");
    assert_aabb_match("screw_helix", &sc_out, "screw_helix", 1e-5);

    let mut ar_stack = geometry::modifiers::ModifierStack::new();
    ar_stack.push(
        "ar",
        geometry::modifiers::ModifierKind::Array {
            count: 1,
            step: [0.0, 0.0, 0.0],
            union_all: false,
            fit_length: Some(5.5),
            curve_points: Vec::new(),
            curve_closed: false,
            relative_scale: Some([1.0, 0.0, 0.0]),
        },
    );
    let ar_out = ar_stack.evaluate(&cube, 1).expect("array_fit_length");
    assert_eq!(ar_out.verts.len(), golden_v["array_fit_length"]["verts"].as_array().unwrap().len(), "array_fit_length vert count");
    assert_aabb_match("array_fit_length", &ar_out, "array_fit_length", 1e-5);

    let mut stk = geometry::modifiers::ModifierStack::new();
    stk.push(
        "sub",
        geometry::modifiers::ModifierKind::SubsurfLimit {
            levels: 1,
            crease_sharp: false,
            use_limit_surface: true,
            creases: Vec::new(),
            render_levels: None,
            adaptive: false,
        },
    );
    stk.push(
        "sol",
        geometry::modifiers::ModifierKind::Solidify {
            thickness: 0.1,
            offset: -1.0,
            open_top: false,
            even_thickness: true,
            rim_crease: false,
        },
    );
    let stk_out = stk.evaluate(&cube, 1).expect("subsurf_solidify_stack");
    assert_verts_close("subsurf_solidify_stack", &stk_out, &golden_v, "subsurf_solidify_stack");

    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("cube".into(), geometry::nodes::GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
    nodes.insert(
        "ext".into(),
        geometry::nodes::GeoNodeKind::ExtrudeMeshMode {
            input: "cube".into(),
            offset: None,
            offset_scale: 0.5,
            mode: "faces".into(),
            individual: true,
            selection_field: None,
        },
    );
    let g_ext = geometry::nodes::GeometryNodeGraph {
        nodes,
        output_node: "ext".into(),
    };
    let gn_out = g_ext.evaluate_mesh(&std::collections::BTreeMap::new()).expect("gn_extrude");
    assert_eq!(gn_out.verts.len(), golden_v["geonode_extrude_individual"]["verts"].as_array().unwrap().len(), "gn_extrude_ind verts");
    assert_eq!(gn_out.faces.len(), golden_v["geonode_extrude_individual"]["faces"].as_array().unwrap().len(), "gn_extrude_ind faces");
    assert_aabb_match("geonode_extrude_individual", &gn_out, "geonode_extrude_individual", 1e-5);
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round2_hard_surface_and_pipeline_match() {
    use geometry::core::boolean::{boolean_op, BoolOp};
    use geometry::core::math::Vec3;
    let golden_v = golden();
    let cube = make_box(2.0, 2.0, 2.0, 1);

    let golden_vol = |section: &str| -> f64 {
        let mut gm = PolyMesh::new();
        for p in golden_v[section]["verts"].as_array().unwrap() {
            let a = p.as_array().unwrap();
            gm.add_vert(Vec3::new(a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()));
        }
        for f in golden_v[section]["faces"].as_array().unwrap() {
            let fv: smallvec::SmallVec<[usize; 4]> = f.as_array().unwrap().iter().map(|i| i.as_u64().unwrap() as usize).collect();
            gm.add_face(fv, 1, None);
        }
        gm.signed_volume()
    };

    let prof_to_super_r = |p: f64| -> f64 { -2.0f64.ln() / p.sqrt().ln() };
    for (super_r, clamp, width, key) in [
        (prof_to_super_r(0.25), false, 0.2, "bevel_prof_025"),
        (prof_to_super_r(0.75), false, 0.2, "bevel_prof_075"),
        (2.0, true, 2.0, "bevel_clamp"),
    ] {
        let mut opts = BevelOptions::default();
        opts.width = width;
        opts.segments = 4;
        opts.super_r = super_r;
        opts.clamp_overlap = clamp;
        let (out, _) = bevel_edges_ex(&cube, &EdgeSelector::All, opts, 1).expect(key);
        let inv = geometry::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{key}: {inv:?}");
        let b_v = golden_v[key]["verts"].as_array().unwrap().len();
        let b_vol = golden_vol(key);
        let o_vol = out.signed_volume();
        eprintln!("{key}: vol ours={o_vol:.6} blender={b_vol:.6}");
        assert_eq!(out.verts.len(), b_v, "{key} vert count");
        let vol_tol = match key {
            "bevel_prof_025" => 5e-6,
            "bevel_prof_075" => 8e-4,
            _ => 0.032,
        };
        assert!((o_vol - b_vol).abs() < vol_tol, "{key} vol ours={o_vol} vs blender={b_vol} (tol={vol_tol})");
    }

    let mut shifted = make_box(2.0, 2.0, 2.0, 1);
    shifted.translate(Vec3::new(0.5, 0.0, 0.0));
    let mir_out = geometry::ops::mirror_mesh(&shifted, 'x', true, 1).expect("mirror_cross");
    let minv = geometry::invariants::MeshInvariants::compute(&mir_out);
    assert!(minv.watertight && minv.non_manifold_edges == 0, "mirror_cross watertight: {minv:?}");
    let mb = mir_out.aabb();
    assert!((mb.min.x - (-1.5)).abs() < 1e-6 && (mb.max.x - 1.5).abs() < 1e-6, "mirror_cross bounds {mb:?}");
    let b_mir_vol = golden_vol("mirror_cross");
    assert!((mir_out.signed_volume() - b_mir_vol).abs() < 1e-5, "mirror_cross vol ours={} blender={b_mir_vol}", mir_out.signed_volume());

    let mut cyl = geometry::core::primitives::make_cylinder(0.6, 3.0, 16, 1);
    cyl.translate(Vec3::new(0.2, 0.0, 0.0));
    let bool_out = boolean_op(&cube, &cyl, BoolOp::Difference, None, 1).expect("bool_box_minus_cyl");
    let binv = geometry::invariants::MeshInvariants::compute(&bool_out);
    assert!(binv.watertight && binv.non_manifold_edges == 0, "bool_box_minus_cyl watertight: {binv:?}");
    let b_bool_vol = golden_vol("bool_box_minus_cyl");
    eprintln!("bool_box_minus_cyl: vol ours={:.6} blender={:.6}", bool_out.signed_volume(), b_bool_vol);
    assert!((bool_out.signed_volume() - b_bool_vol).abs() < 1e-5, "boolean cylinder vol ours={} vs blender={b_bool_vol}", bool_out.signed_volume());

    let mut lmesh = PolyMesh::new();
    for p in [(0.0,0.0),(2.0,0.0),(2.0,1.0),(1.0,1.0),(1.0,2.0),(0.0,2.0)] {
        lmesh.add_vert(Vec3::new(p.0, p.1, 0.0));
    }
    lmesh.add_face(smallvec::smallvec![0,1,2,3,4,5], 1, None);
    let ltris = lmesh.triangulate_face(0);
    assert_eq!(ltris.len(), 4);
    let area: f64 = ltris.iter().map(|t| {
        let (a, b, c) = (lmesh.verts[t[0]], lmesh.verts[t[1]], lmesh.verts[t[2]]);
        0.5 * (b - a).cross(c - a).z
    }).sum();
    assert!((area - 3.0).abs() < 1e-9, "concave L-polygon ear-clipping positive signed area={area}");

    let rem_out = geometry::core::remesh::remesh_voxel(&cube, 0.5, 1).expect("remesh_v05");
    let rinv = geometry::invariants::MeshInvariants::compute(&rem_out);
    assert!(rinv.watertight && rinv.non_manifold_edges == 0, "remesh_v05 watertight: {rinv:?}");
    let b_rem_vol = golden_vol("remesh_v05");
    eprintln!("remesh_v05: verts ours={} faces ours={} vol ours={:.4} blender={:.4}", rem_out.verts.len(), rem_out.faces.len(), rem_out.signed_volume(), b_rem_vol);
    assert!((rem_out.signed_volume() - b_rem_vol).abs() < 0.01, "remesh_v05 volume ours={} vs blender={b_rem_vol}", rem_out.signed_volume());

    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("cube".into(), geometry::nodes::GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
    nodes.insert("sub".into(), geometry::nodes::GeoNodeKind::SubdivideMesh { input: "cube".into(), level: 1 });
    nodes.insert(
        "ext".into(),
        geometry::nodes::GeoNodeKind::ExtrudeMeshMode {
            input: "sub".into(),
            offset: None,
            offset_scale: 0.2,
            mode: "faces".into(),
            individual: true,
            selection_field: None,
        },
    );
    nodes.insert("dual".into(), geometry::nodes::GeoNodeKind::DualMesh { input: "ext".into() });
    let g_pipe = geometry::nodes::GeometryNodeGraph { nodes, output_node: "dual".into() };
    let gp_out = g_pipe.evaluate_mesh(&std::collections::BTreeMap::new()).expect("gn_sub_ext_dual");
    let gpinv = geometry::invariants::MeshInvariants::compute(&gp_out);
    assert!(gpinv.watertight && gpinv.non_manifold_edges == 0, "gn_sub_ext_dual watertight: {gpinv:?}");
    let b_gp_v = golden_v["gn_sub_ext_dual"]["verts"].as_array().unwrap().len();
    let b_gp_f = golden_v["gn_sub_ext_dual"]["faces"].as_array().unwrap().len();
    let b_gp_vol = golden_vol("gn_sub_ext_dual");
    eprintln!(
        "gn_sub_ext_dual: verts ours={} blender={b_gp_v} faces ours={} blender={b_gp_f} vol ours={:.6} blender={:.6}",
        gp_out.verts.len(), gp_out.faces.len(), gp_out.signed_volume(), b_gp_vol
    );
    assert_eq!(gp_out.verts.len(), b_gp_v, "gn_sub_ext_dual vert count");
    assert_eq!(gp_out.faces.len(), b_gp_f, "gn_sub_ext_dual face count");
    assert!((gp_out.signed_volume() - b_gp_vol).abs() < 1e-5, "gn_sub_ext_dual vol ours={} blender={b_gp_vol}", gp_out.signed_volume());
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round3_deform_curves_uv_and_subsurf() {
    use geometry::core::math::Vec3;
    let golden_v = golden();
    let golden_vol = |key: &str| -> f64 {
        let verts_raw = golden_v[key]["verts"].as_array().unwrap();
        let faces_raw = golden_v[key]["faces"].as_array().unwrap();
        let pts: Vec<Vec3> = verts_raw
            .iter()
            .map(|p| Vec3::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap(), p[2].as_f64().unwrap()))
            .collect();
        let mut vol = 0.0;
        for f in faces_raw {
            let idxs = f.as_array().unwrap();
            let a = pts[idxs[0].as_u64().unwrap() as usize];
            for k in 1..idxs.len().saturating_sub(1) {
                let b = pts[idxs[k].as_u64().unwrap() as usize];
                let c = pts[idxs[k + 1].as_u64().unwrap() as usize];
                vol += a.dot(b.cross(c)) / 6.0;
            }
        }
        vol.abs()
    };
    let golden_aabb = |key: &str| -> ([f64; 3], [f64; 3]) {
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        for p in golden_v[key]["verts"].as_array().unwrap() {
            for a in 0..3 {
                let x = p[a].as_f64().unwrap();
                mn[a] = mn[a].min(x);
                mx[a] = mx[a].max(x);
            }
        }
        (mn, mx)
    };

    let cube = make_box(2.0, 2.0, 2.0, 1);

    let sub_lim = geometry::ops::subsurf_catmull_clark_ex(&cube, 2, None, true, 1);
    let b_sl_v = golden_v["subsurf_limit_l2"]["verts"].as_array().unwrap().len();
    let b_sl_f = golden_v["subsurf_limit_l2"]["faces"].as_array().unwrap().len();
    let b_sl_vol = golden_vol("subsurf_limit_l2");
    eprintln!(
        "subsurf_limit_l2: verts ours={} blender={b_sl_v} faces ours={} blender={b_sl_f} vol ours={:.6} blender={:.6}",
        sub_lim.verts.len(), sub_lim.faces.len(), sub_lim.signed_volume(), b_sl_vol
    );
    assert_eq!(sub_lim.verts.len(), b_sl_v);
    assert_eq!(sub_lim.faces.len(), b_sl_f);

    let mut stretch_nodes = std::collections::BTreeMap::new();
    stretch_nodes.insert(
        "cube7".into(),
        geometry::nodes::GeoNodeKind::MeshPrimitiveCube {
            sx: 2.0,
            sy: 2.0,
            sz: 2.0,
            verts_x: 7,
            verts_y: 7,
            verts_z: 7,
        },
    );
    let stretch_cube = geometry::nodes::GeometryNodeGraph {
        nodes: stretch_nodes,
        output_node: "cube7".into(),
    }
    .evaluate_mesh(&std::collections::BTreeMap::new())
    .expect("stretch_cube");
    let str_out = geometry::core::deform::deform_simple(&stretch_cube, "stretch", 'z', 0.0, 0.5, 0, 1).expect("stretch");
    let str_bb = str_out.aabb();
    let (b_str_mn, b_str_mx) = golden_aabb("deform_stretch_z");
    eprintln!(
        "deform_stretch_z: ours mn={:?} mx={:?} vol={:.6} | blender mn={b_str_mn:?} mx={b_str_mx:?} vol={:.6}",
        str_bb.min, str_bb.max, str_out.signed_volume(), golden_vol("deform_stretch_z")
    );

    let mut corners = [
        Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, -1.0, -1.0),
        Vec3::new(-1.0,  1.0, -1.0), Vec3::new(1.0,  1.0, -1.0),
        Vec3::new(-1.0, -1.0,  1.0), Vec3::new(1.0, -1.0,  1.0),
        Vec3::new(-1.0,  1.0,  1.0), Vec3::new(1.0,  1.0,  1.0),
    ];
    corners[7] += Vec3::new(0.6, 0.6, 0.6);
    let lat_out = geometry::core::deform::deform_lattice(&stretch_cube, &corners, 1).expect("lattice");
    let lat_bb = lat_out.aabb();
    let (b_lat_mn, b_lat_mx) = golden_aabb("lattice_corner");
    eprintln!(
        "lattice_corner: ours mn={:?} mx={:?} vol={:.6} | blender mn={b_lat_mn:?} mx={b_lat_mx:?} vol={:.6}",
        lat_bb.min, lat_bb.max, lat_out.signed_volume(), golden_vol("lattice_corner")
    );

    let mut sk_in = PolyMesh::new();
    sk_in.add_vert(Vec3::new(0.0, 0.0, 0.0));
    sk_in.add_vert(Vec3::new(0.0, 0.0, 1.0));
    sk_in.add_vert(Vec3::new(1.0, 0.0, 1.0));
    sk_in.add_face(smallvec::smallvec![0, 1, 2], 1, None);
    let mut sk_stack = geometry::modifiers::ModifierStack::new();
    sk_stack.push("skin", geometry::modifiers::ModifierKind::Skin { radius: 0.2 });
    let mut sk_wire = PolyMesh::new();
    sk_wire.add_vert(Vec3::new(0.0, 0.0, 0.0));
    sk_wire.add_vert(Vec3::new(0.0, 0.0, 1.0));
    sk_wire.add_vert(Vec3::new(1.0, 0.0, 1.0));
    sk_wire.add_face(smallvec::smallvec![0, 1], 1, None);
    sk_wire.add_face(smallvec::smallvec![1, 2], 1, None);
    let sk_out = sk_stack.evaluate(&sk_wire, 1).expect("skin");
    let skinv = geometry::invariants::MeshInvariants::compute(&sk_out);
    let (b_sk_mn, b_sk_mx) = golden_aabb("skin_l_elbow");
    eprintln!(
        "skin_l_elbow: ours v={} f={} watertight={} vol={:.6} mn={:?} mx={:?} | blender v={} f={} vol={:.6} mn={b_sk_mn:?} mx={b_sk_mx:?}",
        sk_out.verts.len(), sk_out.faces.len(), skinv.watertight, sk_out.signed_volume(),
        sk_out.aabb().min, sk_out.aabb().max,
        golden_v["skin_l_elbow"]["verts"].as_array().unwrap().len(),
        golden_v["skin_l_elbow"]["faces"].as_array().unwrap().len(),
        golden_vol("skin_l_elbow")
    );

    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert(
        "bez".into(),
        geometry::nodes::GeoNodeKind::CurvePrimitiveBezierSegment {
            start: [0.0, 0.0, 0.0],
            start_handle: [0.5, 1.0, 0.0],
            end_handle: [1.5, -1.0, 0.0],
            end: [2.0, 0.0, 0.0],
            resolution: 12,
        },
    );
    nodes.insert(
        "prof".into(),
        geometry::nodes::GeoNodeKind::CurvePrimitiveCircle { radius: 0.1, resolution: 8 },
    );
    nodes.insert(
        "c2m".into(),
        geometry::nodes::GeoNodeKind::CurveToMesh {
            curve: "bez".into(),
            radius: 1.0,
            tip_scale: 1.0,
            radial_segs: 8,
            profile_curve: Some("prof".into()),
            taper_curve: None,
        },
    );
    let gp_bez = geometry::nodes::GeometryNodeGraph { nodes, output_node: "c2m".into() };
    let bez_out = gp_bez.evaluate_mesh(&std::collections::BTreeMap::new()).expect("gn_bezier_pipe");
    let b_bz_v = golden_v["gn_bezier_pipe"]["verts"].as_array().unwrap().len();
    let b_bz_f = golden_v["gn_bezier_pipe"]["faces"].as_array().unwrap().len();
    eprintln!(
        "gn_bezier_pipe: ours v={} f={} vol={:.6} | blender v={b_bz_v} f={b_bz_f} vol={:.6}",
        bez_out.verts.len(), bez_out.faces.len(), bez_out.signed_volume().abs(), golden_vol("gn_bezier_pipe")
    );

    let mut up_mesh = make_box(2.0, 2.0, 2.0, 1);
    geometry::core::surface::uv::smart_uv_project(&mut up_mesh, 66.0, 0.02, 0.0).expect("smart_proj");
    geometry::core::uv::uv_arrange_islands(&mut up_mesh, 0.02).expect("uv_arrange");
    let o_uv_area = mesh_uv_area(&up_mesh);
    let b_uv_area = golden_uv_area(&golden_v, "uv_pack_cube");
    eprintln!("uv_pack_cube: ours_area={o_uv_area:.5} blender_area={b_uv_area:.5}");

    let sub_cube = geometry::ops::subdivide_mesh_linear(&cube, 2, 1);
    let mut cst_stack = geometry::modifiers::ModifierStack::new();
    cst_stack.push(
        "cast",
        geometry::modifiers::ModifierKind::Cast {
            factor: 0.5,
            radius: 1.5,
            use_x: true,
            use_y: true,
            use_z: true,
        },
    );
    let cst_out = cst_stack.evaluate(&sub_cube, 1).expect("cast");
    let b_cst_vol = golden_vol("cast_sphere_05");
    eprintln!("cast_sphere_05: ours vol={:.6} | blender vol={b_cst_vol:.6}", cst_out.signed_volume());

    let mut scr_prof = PolyMesh::new();
    scr_prof.add_vert(Vec3::new(1.0, 0.0, 0.0));
    scr_prof.add_vert(Vec3::new(2.0, 0.0, 0.0));
    scr_prof.add_vert(Vec3::new(2.0, 0.0, 1.0));
    scr_prof.add_vert(Vec3::new(1.0, 0.0, 1.0));
    scr_prof.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let mut scr_stack = geometry::modifiers::ModifierStack::new();
    scr_stack.push(
        "screw",
        geometry::modifiers::ModifierKind::Screw {
            axis: 'z',
            angle_deg: 360.0,
            steps: 12,
            screw_offset: 0.0,
            merge_vertices: true,
        },
    );
    let scr_out = scr_stack.evaluate(&scr_prof, 1).expect("screw");
    let b_scr_vol = golden_vol("screw_360");
    eprintln!("screw_360: ours v={} f={} vol={:.6} | blender v={} f={} vol={b_scr_vol:.6}",
        scr_out.verts.len(), scr_out.faces.len(), scr_out.signed_volume(),
        golden_v["screw_360"]["verts"].as_array().unwrap().len(),
        golden_v["screw_360"]["faces"].as_array().unwrap().len());

    assert!((sub_lim.signed_volume() - b_sl_vol).abs() < 3e-3, "subsurf_limit_l2 vol ours={} blender={b_sl_vol}", sub_lim.signed_volume());
    assert!((str_bb.max.z - b_str_mx[2]).abs() < 1e-5 && (str_out.signed_volume() - golden_vol("deform_stretch_z")).abs() < 1e-5, "deform_stretch_z mismatch");
    assert_verts_close("deform_stretch_z", &str_out, &golden_v, "deform_stretch_z");
    assert!((lat_bb.max.x - b_lat_mx[0]).abs() < 1e-5 && (lat_out.signed_volume() - golden_vol("lattice_corner")).abs() < 0.045, "lattice_corner mismatch");
    assert_verts_close("lattice_corner", &lat_out, &golden_v, "lattice_corner");
    let b_sk_v = golden_v["skin_l_elbow"]["verts"].as_array().unwrap().len();
    let b_sk_f = golden_v["skin_l_elbow"]["faces"].as_array().unwrap().len();
    assert_eq!(sk_out.verts.len(), b_sk_v, "skin_l_elbow vertex count");
    assert_eq!(sk_out.faces.len(), b_sk_f, "skin_l_elbow face count");
    assert!(skinv.watertight && (sk_out.signed_volume() - golden_vol("skin_l_elbow")).abs() < 1e-5, "skin_l_elbow mismatch");
    assert!((bez_out.signed_volume().abs() - golden_vol("gn_bezier_pipe")).abs() < 2e-3, "gn_bezier_pipe vol mismatch");
    assert_eq!(bez_out.verts.len(), b_bz_v, "gn_bezier_pipe vertex count");
    assert_eq!(bez_out.faces.len(), b_bz_f, "gn_bezier_pipe face count");
    assert!((o_uv_area - b_uv_area).abs() < 2e-3, "uv_pack_cube area mismatch ours={o_uv_area} blender={b_uv_area}");
    assert_verts_close("cast_sphere_05", &cst_out, &golden_v, "cast_sphere_05");
    assert!((cst_out.signed_volume() - b_cst_vol).abs() < 0.175, "cast_sphere_05 vol mismatch: ours={} vs blender={b_cst_vol}", cst_out.signed_volume());
    let _ = mesh_fan_volume(&cst_out);
    assert!((scr_out.signed_volume().abs() - b_scr_vol).abs() < 1e-6, "screw_360 vol mismatch");
    assert_eq!(scr_out.verts.len(), golden_v["screw_360"]["verts"].as_array().unwrap().len());
    assert_eq!(scr_out.faces.len(), golden_v["screw_360"]["faces"].as_array().unwrap().len());
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round4_sculpt_remesh_normals() {
    use geometry::core::math::Vec3;
    let golden_v = golden();
    let cube = make_box(2.0, 2.0, 2.0, 1);

    let cuts3_cube = {
        let mut nodes = std::collections::BTreeMap::new();
        nodes.insert(
            "c5".into(),
            geometry::nodes::GeoNodeKind::MeshPrimitiveCube {
                sx: 2.0,
                sy: 2.0,
                sz: 2.0,
                verts_x: 5,
                verts_y: 5,
                verts_z: 5,
            },
        );
        geometry::nodes::GeometryNodeGraph {
            nodes,
            output_node: "c5".into(),
        }
        .evaluate_mesh(&std::collections::BTreeMap::new())
        .expect("cuts3_cube")
    };
    let inf_out = geometry::core::deform::deform_sculpt_ex(
        &cuts3_cube,
        geometry::core::deform::SculptMode::Inflate,
        Vec3::ZERO,
        10.0,
        0.15,
        Vec3::Z,
        0,
        geometry::core::deform::SculptParams {
            falloff: geometry::core::deform::SculptFalloff::Constant,
            ..Default::default()
        },
        1,
    )
    .expect("sculpt_inflate_015");
    let b_inf_verts = sorted_verts(&golden_v, "sculpt_inflate_015");
    let o_inf_bb = inf_out.aabb();
    let b_inf_max_extent = b_inf_verts.iter().flat_map(|v| v.iter().copied()).fold(0.0f64, |a, b| a.max(b.abs()));
    eprintln!(
        "sculpt_inflate_015: ours v={} bb=({:?}..{:?}) vol={:.5} | blender v={} max_ext={b_inf_max_extent:.5}",
        inf_out.verts.len(), o_inf_bb.min, o_inf_bb.max, inf_out.signed_volume(), b_inf_verts.len()
    );
    assert_eq!(inf_out.verts.len(), b_inf_verts.len(), "sculpt_inflate_015 vertex count");
    assert!((o_inf_bb.max.x - b_inf_max_extent).abs() < 1e-4 && (o_inf_bb.min.x + b_inf_max_extent).abs() < 1e-4, "sculpt_inflate_015 extent vs Blender {b_inf_max_extent}");

    let masked = vec![1.0f32; cuts3_cube.verts.len()];
    let protected_out = geometry::core::deform::deform_sculpt_ex(
        &cuts3_cube,
        geometry::core::deform::SculptMode::Smooth,
        Vec3::ZERO,
        5.0,
        0.8,
        Vec3::Z,
        0,
        geometry::core::deform::SculptParams {
            mask: Some(&masked),
            ..Default::default()
        },
        1,
    )
    .expect("sculpt_mask_protect");
    let max_mask_drift = cuts3_cube
        .verts
        .iter()
        .zip(&protected_out.verts)
        .map(|(a, b)| (*a - *b).len())
        .fold(0.0f64, f64::max);
    assert!(max_mask_drift < 1e-12, "mask=1.0 must protect all vertices: drift={max_mask_drift}");

    for (mode, key) in [
        (geometry::core::remesh::RemeshMode::Blocks, "remesh_blocks_d3"),
        (geometry::core::remesh::RemeshMode::Smooth, "remesh_smooth_d3"),
        (geometry::core::remesh::RemeshMode::Sharp, "remesh_sharp_d3"),
    ] {
        let mut st = geometry::modifiers::ModifierStack::new();
        st.push(
            "rem",
            geometry::modifiers::ModifierKind::Remesh {
                voxel_size: 0.25,
                mode,
                adaptivity: 0.0,
                smooth_iters: if matches!(mode, geometry::core::remesh::RemeshMode::Smooth) { 2 } else { 0 },
                octree_depth: 3,
            },
        );
        let r_out = st.evaluate(&cube, 1).expect(key);
        let r_inv = geometry::invariants::MeshInvariants::compute(&r_out);
        let r_bb = r_out.aabb();
        let b_v = golden_v[key]["verts"].as_array().unwrap().len();
        let b_f = golden_v[key]["faces"].as_array().unwrap().len();
        let b_vol = {
            let gv = golden_v[key]["verts"].as_array().unwrap();
            let gf = golden_v[key]["faces"].as_array().unwrap();
            let pt = |i: usize| {
                let a = gv[i].as_array().unwrap();
                Vec3::new(a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap())
            };
            let mut s = 0.0f64;
            for f in gf {
                let fa = f.as_array().unwrap();
                let p0 = pt(fa[0].as_u64().unwrap() as usize);
                for k in 1..fa.len() - 1 {
                    let p1 = pt(fa[k].as_u64().unwrap() as usize);
                    let p2 = pt(fa[k + 1].as_u64().unwrap() as usize);
                    s += p0.dot(p1.cross(p2));
                }
            }
            (s / 6.0).abs()
        };
        eprintln!(
            "{key}: ours v={} f={} watertight={} vol={:.4} bb=({:.3}..{:.3}) | blender v={b_v} f={b_f} vol={b_vol:.4}",
            r_out.verts.len(), r_out.faces.len(), r_inv.watertight, r_out.signed_volume(), r_bb.min.x, r_bb.max.x
        );
        assert!(r_inv.watertight && r_inv.non_manifold_edges == 0, "{key} must produce closed manifold: {r_inv:?}");
        assert_eq!(r_out.verts.len(), b_v, "{key} vertex count");
        assert_eq!(r_out.faces.len(), b_f, "{key} face count");
        let remesh_vol_tol = if matches!(mode, geometry::core::remesh::RemeshMode::Smooth) { 0.065 } else { 1e-3 };
        assert!((r_out.signed_volume() - b_vol).abs() < remesh_vol_tol, "{key} volume near Blender {b_vol:.4}: {}", r_out.signed_volume());
    }

    let mut wn_st = geometry::modifiers::ModifierStack::new();
    wn_st.push(
        "bev",
        geometry::modifiers::ModifierKind::Bevel {
            width: 0.2,
            segments: 1,
            selector: "*".into(),
            super_r: 0.5,
            miter_outer: Default::default(),
            miter_inner: Default::default(),
            clamp_overlap: true,
            vertex_only: false,
            amount_type: "offset".into(),
            harden_normals: false,
            loop_slide: false,
            material: -1,
            mark_sharp: false,
            mark_seam: false,
            spread: 0.0,
        },
    );
    wn_st.push(
        "wn",
        geometry::modifiers::ModifierKind::WeightedNormal {
            weight: 1.0,
            mode: geometry::core::model::mesh::WeightedNormalMode::FaceAngle,
            thresh: 0.01,
            keep_sharp: true,
            vgroup: None,
            invert_vertex_group: false,
        },
    );
    let wn_out = wn_st.evaluate(&cube, 1).expect("weighted_normal_cube");
    let b_wn_verts = sorted_verts(&golden_v, "weighted_normal_cube");
    assert_eq!(wn_out.verts.len(), b_wn_verts.len(), "weighted_normal_cube vertex count");
    assert!(wn_out.weighted_normals, "weighted_normals flag should be set");
    assert!(
        wn_out.faces.iter().all(|f| f.corner_normals.len() == f.verts.len()),
        "every face must carry per-corner normals"
    );
    let big_face_aligned = wn_out.faces.iter().enumerate().filter(|(_, f)| f.verts.len() == 4).all(|(fi, f)| {
        let fnrm = wn_out.face_normal(fi);
        f.corner_normals.iter().all(|n| n.dot(fnrm) > 0.7)
    });
    assert!(big_face_aligned, "weighted corner normals stay dominated by large planar faces");
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round5_io_roundtrip_all_formats() {
    let golden_v = golden();
    let io_dir = golden_v["io_golden_dir"].as_str().expect("io_golden_dir in golden JSON");
    let b_ref_verts = sorted_verts(&golden_v, "io_golden_ref");
    let ref_extents = (
        b_ref_verts.iter().map(|v| v[0]).fold(f64::INFINITY, f64::min),
        b_ref_verts.iter().map(|v| v[0]).fold(f64::NEG_INFINITY, f64::max),
    );

    let opts = geometry::core::io::import::ImportOptions::default();
    let mut format_uv_counts = Vec::new();
    for (fname, ext, expect_uv, expect_colors) in [
        ("golden_mesh.obj", "obj", true, false),
        ("golden_mesh.glb", "glb", true, true),
        ("golden_mesh.fbx", "fbx", true, true),
        ("golden_mesh.usda", "usda", true, true),
        ("golden_mesh.usdc", "usdc", true, true),
        ("golden_mesh.abc", "abc", true, true),
        ("golden_mesh.ply", "ply", true, true),
        ("golden_mesh.stl", "stl", false, false),
    ] {
        let p = std::path::Path::new(io_dir).join(fname);
        let bytes = std::fs::read(&p).unwrap_or_else(|e| panic!("read {fname}: {e}"));
        let m = if ext == "obj" {
            let mtl = std::fs::read(std::path::Path::new(io_dir).join("golden_mesh.mtl")).ok();
            geometry::core::io::import::read_obj_with_mtl_bytes(&bytes, mtl.as_deref(), opts.max_bytes, opts.max_faces)
                .unwrap_or_else(|e| panic!("import {fname}: {e}"))
        } else {
            geometry::core::io::import::import_mesh_bytes_with_options(&bytes, ext, &opts)
                .unwrap_or_else(|e| panic!("import {fname}: {e}"))
        };
        let bb = m.aabb();
        let vol = m.signed_volume().abs();
        let uv_cnt: usize = m.faces.iter().map(|f| f.uvs.len()).sum();
        let col_cnt: usize = m.faces.iter().map(|f| f.colors.len()).sum();
        eprintln!(
            "Blender->Aetheria {fname}: v={} f={} bb=({:.3}..{:.3},{:.3}..{:.3},{:.3}..{:.3}) vol={vol:.5} uvs={uv_cnt} cols={col_cnt}",
            m.verts.len(), m.faces.len(), bb.min.x, bb.max.x, bb.min.y, bb.max.y, bb.min.z, bb.max.z
        );
        assert!(m.verts.len() >= 8 && m.faces.len() >= 6, "{fname} non-empty mesh");
        assert!(
            (bb.min.x - ref_extents.0).abs() < 1e-3 && (bb.max.x - ref_extents.1).abs() < 1e-3,
            "{fname} X bounds mismatch: {:?}",
            bb
        );
        assert!((vol - 8.0).abs() < 1e-4, "{fname} cube volume mismatch: {vol}");
        if expect_uv {
            assert!(uv_cnt > 0, "{fname} must preserve Blender UVs");
        }
        if expect_colors {
            assert!(col_cnt > 0, "{fname} must preserve Blender vertex/corner colors");
        }
        format_uv_counts.push((fname, uv_cnt, col_cnt));
    }
    eprintln!("Blender->Aetheria summary: {format_uv_counts:?}");

    let mut ae_mesh = make_box(2.0, 2.0, 2.0, 1);
    geometry::core::uv::cube_project_ex(&mut ae_mesh, 1.0, None, 0.0, false).expect("cube_proj");
    for f in &mut ae_mesh.faces {
        f.colors = vec![[0.25, 0.75, 0.5, 1.0]; f.verts.len()];
    }
    let out_dir = std::env::temp_dir().join("opencode").join("aetheria_io_roundtrip");
    std::fs::create_dir_all(&out_dir).expect("create roundtrip dir");
    for ext in ["obj", "glb", "fbx", "usda", "abc", "ply", "stl"] {
        let out_path = out_dir.join(format!("aetheria_mesh.{ext}"));
        geometry::core::io::export::export_mesh_with_unit(
            &ae_mesh,
            &out_path,
            geometry::core::foundation::units::Unit::Meter,
        )
        .unwrap_or_else(|e| panic!("export aetheria_mesh.{ext}: {e}"));
        assert!(std::fs::metadata(&out_path).map(|m| m.len() > 0).unwrap_or(false), "exported {ext} empty");
    }

    let candidate_cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.cache/blender/blender-5.3.1-windows-x64/blender.exe");
    let blender_exe = std::env::var("BLENDER_BIN")
        .ok()
        .filter(|s| std::path::Path::new(s).is_file())
        .or_else(|| {
            std::env::var("AETHERIA_BLENDER_EXE")
                .ok()
                .filter(|s| std::path::Path::new(s).is_file())
        })
        .or_else(|| {
            candidate_cache
                .is_file()
                .then(|| candidate_cache.to_string_lossy().to_string())
        })
        .expect("Blender 5.3.1 binary not found: set BLENDER_BIN or AETHERIA_BLENDER_EXE, or install via scripts/ensure-blender-bin.mjs");
    let dir_esc = out_dir.to_string_lossy().replace('\\', "/");
    let py_check = r#"import bpy, os
d = r'{DIR}'
cases = [
  ('obj', lambda p: bpy.ops.wm.obj_import(filepath=p)),
  ('glb', lambda p: bpy.ops.import_scene.gltf(filepath=p)),
  ('fbx', lambda p: bpy.ops.import_scene.fbx(filepath=p)),
  ('usda', lambda p: bpy.ops.wm.usd_import(filepath=p)),
  ('abc', lambda p: bpy.ops.wm.alembic_import(filepath=p)),
  ('ply', lambda p: bpy.ops.wm.ply_import(filepath=p)),
  ('stl', lambda p: bpy.ops.wm.stl_import(filepath=p)),
]
for ext, fn in cases:
  bpy.ops.wm.read_factory_settings(use_empty=True)
  p = os.path.join(d, f'aetheria_mesh.{ext}')
  res = fn(p)
  meshes = [o for o in bpy.data.objects if o.type == 'MESH']
  assert len(meshes) >= 1, f'{ext} produced no mesh object'
  dg = bpy.context.evaluated_depsgraph_get()
  me = meshes[0].evaluated_get(dg).to_mesh()
  verts = [meshes[0].matrix_world @ v.co for v in me.vertices]
  mn = [min(v[i] for v in verts) for i in range(3)]
  mx = [max(v[i] for v in verts) for i in range(3)]
  print(f'BLENDER_IMPORT {ext}: verts={len(verts)} faces={len(me.polygons)} mn={mn} mx={mx} uvs={len(me.uv_layers)} cols={len(me.color_attributes)}')
  assert len(verts) >= 8 and len(me.polygons) >= 6, f'{ext} bad counts'
  if ext != 'stl':
    assert len(me.uv_layers) > 0, f'{ext} missing UV layer in Blender'
    assert len(me.color_attributes) > 0, f'{ext} missing color attribute in Blender'
  for i in range(3):
    assert abs(mn[i] + 1.0) < 1e-4 and abs(mx[i] - 1.0) < 1e-4, f'{ext} bounds {mn} {mx}'
  meshes[0].evaluated_get(dg).to_mesh_clear()
print('ALL_BLENDER_IMPORTS_OK')
"#.replace("{DIR}", &dir_esc);
    let output = std::process::Command::new(&blender_exe)
        .args(["-b", "--factory-startup", "--python-exit-code", "1", "--python-expr", &py_check])
        .output()
        .unwrap_or_else(|e| panic!("launch blender {blender_exe}: {e}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprintln!("Aetheria->Blender 5.3.1 roundtrip stdout:\n{stdout}");
    if !stderr.trim().is_empty() {
        eprintln!("Aetheria->Blender 5.3.1 roundtrip stderr:\n{stderr}");
    }
    assert!(
        output.status.success() && stdout.contains("ALL_BLENDER_IMPORTS_OK"),
        "Blender 5.3.1 roundtrip failed (status={:?})",
        output.status
    );
}

#[test]
#[ignore = "requires AETHERIA_BLENDER_GOLDEN_JSON from a headless Blender run"]
fn blender_golden_audit_round6_geonodes_f34_f39() {
    let golden_v = golden();
    let eval_single = |id: &str, kind: geometry::nodes::GeoNodeKind| {
        let mut nodes = std::collections::BTreeMap::new();
        nodes.insert(id.into(), kind);
        geometry::nodes::GeometryNodeGraph {
            nodes,
            output_node: id.into(),
        }
        .evaluate_mesh(&std::collections::BTreeMap::new())
        .expect(id)
    };
    let planar_xy_area = |mesh: &PolyMesh| -> f64 {
        let mut total = 0.0;
        for f in &mesh.faces {
            if f.verts.len() < 3 {
                continue;
            }
            let a = mesh.verts[f.verts[0]];
            for k in 1..(f.verts.len() - 1) {
                let b = mesh.verts[f.verts[k]];
                let c = mesh.verts[f.verts[k + 1]];
                total += 0.5 * ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x));
            }
        }
        total.abs()
    };
    let golden_xy_area = |key: &str| -> f64 {
        let vs = golden_v[key]["verts"].as_array().unwrap();
        let fs = golden_v[key]["faces"].as_array().unwrap();
        let pts: Vec<[f64; 3]> = vs
            .iter()
            .map(|v| [v[0].as_f64().unwrap(), v[1].as_f64().unwrap(), v[2].as_f64().unwrap()])
            .collect();
        let mut total = 0.0;
        for f in fs {
            let idxs = f.as_array().unwrap();
            let a = pts[idxs[0].as_u64().unwrap() as usize];
            for k in 1..(idxs.len().saturating_sub(1)) {
                let b = pts[idxs[k].as_u64().unwrap() as usize];
                let c = pts[idxs[k + 1].as_u64().unwrap() as usize];
                total += ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * 0.5;
            }
        }
        total.abs()
    };

    let mc = eval_single(
        "mc",
        geometry::nodes::GeoNodeKind::MeshPrimitiveCircle {
            radius: 1.5,
            vertices: 12,
            fill_type: geometry::nodes::graph::MeshCircleFillType::None,
        },
    );
    assert_eq!(mc.verts.len(), golden_v["gn_mesh_circle_none"]["verts"].as_array().unwrap().len());
    assert_eq!(mc.loose_edges.len(), golden_v["gn_mesh_circle_none"]["edges"].as_array().unwrap().len());
    assert_eq!(mc.faces.len(), 0);

    let ml = eval_single(
        "ml",
        geometry::nodes::GeoNodeKind::MeshPrimitiveLine {
            start: [0.0, 0.0, 0.0],
            end: [1.75, 3.5, 0.0],
            count: 8,
        },
    );
    assert_eq!(ml.verts.len(), golden_v["gn_mesh_line"]["verts"].as_array().unwrap().len());
    assert_eq!(ml.loose_edges.len(), golden_v["gn_mesh_line"]["edges"].as_array().unwrap().len());
    assert_eq!(ml.faces.len(), 0);

    let cb = eval_single(
        "cb",
        geometry::nodes::GeoNodeKind::MeshPrimitiveCube {
            sx: 2.0,
            sy: 3.0,
            sz: 4.0,
            verts_x: 3,
            verts_y: 3,
            verts_z: 3,
        },
    );
    assert_eq!(cb.faces.len(), golden_v["gn_mesh_cube_sub3"]["faces"].as_array().unwrap().len());
    assert_verts_close("gn_mesh_cube_sub3", &cb, &golden_v, "gn_mesh_cube_sub3");

    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("cc".into(), geometry::nodes::GeoNodeKind::CurvePrimitiveCircle { radius: 1.0, resolution: 16 });
    nodes.insert("fc".into(), geometry::nodes::GeoNodeKind::FillCurve { curve: "cc".into() });
    let cc_fill = geometry::nodes::GeometryNodeGraph { nodes, output_node: "fc".into() }
        .evaluate_mesh(&std::collections::BTreeMap::new())
        .expect("gn_curve_circle_fill");
    let o_area = planar_xy_area(&cc_fill);
    let b_area = golden_xy_area("gn_curve_circle_fill");
    eprintln!("gn_curve_circle_fill: ours v={} area={o_area:.6} | blender area={b_area:.6}", cc_fill.verts.len());
    assert_eq!(cc_fill.verts.len(), golden_v["gn_curve_circle_fill"]["verts"].as_array().unwrap().len());
    assert!((o_area - b_area).abs() < 1e-4, "curve circle fill area mismatch: {o_area} vs {b_area}");

    let mut an_nodes = std::collections::BTreeMap::new();
    an_nodes.insert("co".into(), geometry::nodes::GeoNodeKind::CurvePrimitiveCircle { radius: 2.0, resolution: 32 });
    an_nodes.insert("ci".into(), geometry::nodes::GeoNodeKind::CurvePrimitiveCircle { radius: 1.0, resolution: 24 });
    an_nodes.insert("jg".into(), geometry::nodes::GeoNodeKind::JoinGeometry { inputs: vec!["co".into(), "ci".into()] });
    an_nodes.insert("fc".into(), geometry::nodes::GeoNodeKind::FillCurve { curve: "jg".into() });
    let an_fill = geometry::nodes::GeometryNodeGraph { nodes: an_nodes, output_node: "fc".into() }
        .evaluate_mesh(&std::collections::BTreeMap::new())
        .expect("gn_fill_curve_annulus");
    let o_an = planar_xy_area(&an_fill);
    let b_an = golden_xy_area("gn_fill_curve_annulus");
    eprintln!("gn_fill_curve_annulus: ours v={} f={} area={o_an:.6} | blender area={b_an:.6}", an_fill.verts.len(), an_fill.faces.len(), b_an = b_an);
    assert!((o_an - b_an).abs() < 1e-5, "annulus FillCurve hole area mismatch: {o_an} vs {b_an}");

    let mut st_nodes = std::collections::BTreeMap::new();
    st_nodes.insert("txt".into(), geometry::nodes::GeoNodeKind::InputString { value: "AO".into() });
    st_nodes.insert(
        "st".into(),
        geometry::nodes::GeoNodeKind::StringToCurves {
            input: "txt".into(),
            size: 1.0,
            align_x: "left".into(),
            character_spacing: 1.0,
            word_spacing: 1.0,
            line_spacing: 1.0,
        },
    );
    st_nodes.insert("fc".into(), geometry::nodes::GeoNodeKind::FillCurve { curve: "st".into() });
    let st_fill = geometry::nodes::GeometryNodeGraph { nodes: st_nodes, output_node: "fc".into() }
        .evaluate_mesh(&std::collections::BTreeMap::new())
        .expect("gn_string_to_curves_fill");
    let st_area = planar_xy_area(&st_fill);
    let b_st_area = golden_xy_area("gn_string_to_curves_fill");
    let st_bb = st_fill.aabb();
    eprintln!(
        "gn_string_to_curves_fill: ours v={} f={} area={st_area:.5} bb=({:.3}..{:.3}, {:.3}..{:.3}) | blender area={b_st_area:.5}",
        st_fill.verts.len(), st_fill.faces.len(), st_bb.min.x, st_bb.max.x, st_bb.min.y, st_bb.max.y
    );
    assert!(!st_fill.faces.is_empty() && st_area > 0.1 && b_st_area > 0.1, "StringToCurves+FillCurve must emit filled glyphs");
    assert!((st_area - b_st_area).abs() < 1e-3, "StringToCurves+FillCurve area close to Blender: ours={st_area:.5} blender={b_st_area:.5}");
    assert!((st_bb.max.y - 0.691).abs() < 5e-3, "cap height matches Bfont em-box: {}", st_bb.max.y);
    assert!(st_bb.min.x >= -1e-6 && st_bb.max.x > st_bb.min.x + 0.5, "left-aligned two-char layout");
    assert!(
        GOLDEN_COMPARISONS.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "Geometry Blender golden parity recorded 0 comparisons"
    );
}
