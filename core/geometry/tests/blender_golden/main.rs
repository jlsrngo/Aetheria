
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


mod part1;
mod part2;
