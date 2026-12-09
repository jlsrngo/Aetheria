use aetheria_render::mesh::{box_mesh, capsule, tapered_limb, uv_sphere, MeshData};
use aetheria_render::mesh_modifiers::{apply_modifiers, ModifierSpec};
use aetheria_render::parametric::forma_bridge::{forma_check_invariants, poly_mesh_to_mesh_data};
use aetheria_render::skeleton::RigProportions;
use aetheria_render::unified_anime_base::{AnimeMorphSpec, UnifiedAnimeRig};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GoldenEntry {
    name: String,
    params: String,
    vertices: usize,
    tris: usize,
    bbox_min: [f64; 3],
    bbox_max: [f64; 3],
    volume: f64,
    watertight: bool,
    non_manifold_edges: usize,
    normals_valid: bool,
}

fn measure_entry(name: &str, params: &str, m: &MeshData) -> GoldenEntry {
    let inv = forma_check_invariants(m);
    let normals_valid = m.vertices.iter().all(|v| {
        let n = v.smooth_normal;
        let len2 = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        n.iter().all(|x| x.is_finite()) && (len2 - 1.0).abs() < 0.05
    });
    GoldenEntry {
        name: name.to_string(),
        params: params.to_string(),
        vertices: m.vertices.len(),
        tris: m.indices.len() / 3,
        bbox_min: inv.bbox_min,
        bbox_max: inv.bbox_max,
        volume: inv.volume,
        watertight: inv.watertight,
        non_manifold_edges: inv.non_manifold_edges,
        normals_valid,
    }
}

#[test]
fn capture_m0_golden_geometry_baseline() {
    let mut entries = Vec::new();
    for (r, rings, segs) in [(0.5f32, 8u32, 12u32), (1.0, 12, 16), (0.25, 6, 8)] {
        entries.push(measure_entry(
            "mesh::uv_sphere",
            &format!("r={r},rings={rings},segs={segs}"),
            &uv_sphere(r, rings, segs),
        ));
    }
    for (r, h, segs) in [(0.15f32, 0.6f32, 10u32), (0.25, 1.2, 16), (0.1, 0.4, 8)] {
        entries.push(measure_entry(
            "mesh::capsule",
            &format!("r={r},h={h},segs={segs}"),
            &capsule(r, h, segs, 4, true),
        ));
    }
    for (rb, rt, h, segs) in [
        (0.2f32, 0.1f32, 0.8f32, 10u32),
        (0.3, 0.15, 1.0, 16),
        (0.1, 0.05, 0.5, 8),
    ] {
        entries.push(measure_entry(
            "mesh::tapered_limb",
            &format!("rb={rb},rt={rt},h={h},segs={segs}"),
            &tapered_limb(rb, rt, h, segs),
        ));
    }
    for (hx, hy, hz) in [(0.5f32, 0.5f32, 0.5f32), (1.0, 0.4, 0.6), (0.2, 1.2, 0.3)] {
        entries.push(measure_entry(
            "mesh::box_mesh",
            &format!("hx={hx},hy={hy},hz={hz}"),
            &box_mesh([hx, hy, hz]),
        ));
    }
    let cube = box_mesh([0.5, 0.5, 0.5]);
    let mut sub_cube = cube.clone();
    apply_modifiers(&mut sub_cube, &[ModifierSpec::Subsurf { level: 1 }], "cube").unwrap();
    entries.push(measure_entry(
        "mesh_modifiers::subsurf_forma",
        "level=1",
        &sub_cube,
    ));
    let mut sol_cube = cube;
    apply_modifiers(
        &mut sol_cube,
        &[ModifierSpec::Solidify { thickness: 0.05 }],
        "cube",
    )
    .unwrap();
    entries.push(measure_entry(
        "mesh_modifiers::solidify_forma",
        "t=0.05",
        &sol_cube,
    ));
    let contour = vec![(0.0, 0.0), (1.0, 0.0), (1.0, 0.6), (0.0, 0.6)];
    for d in [0.1f32, 0.25, 0.5] {
        let poly = forma_core::primitives::make_extrude_2d(&contour, -d as f64, d as f64, 1)
            .expect("forma make_extrude_2d");
        entries.push(measure_entry(
            "forma::make_extrude_2d",
            &format!("d={d}"),
            &poly_mesh_to_mesh_data(&poly),
        ));
    }

    // Character build median 20-run timing
    let mut times_ms = Vec::with_capacity(20);
    let props = RigProportions::anime_hero();
    let morphs = AnimeMorphSpec::default();
    for _ in 0..20 {
        let t0 = Instant::now();
        let _rig = UnifiedAnimeRig::build("golden_aria", props, &morphs);
        times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    times_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_char_ms = times_ms[10];

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("benchmarks/forma-100/baseline");
    std::fs::create_dir_all(&out_dir).unwrap();
    let doc = serde_json::json!({
        "entries": entries,
        "standardCharacterBuildMedianMs": median_char_ms,
    });
    std::fs::write(
        out_dir.join("golden-generators.json"),
        serde_json::to_string_pretty(&doc).unwrap(),
    )
    .unwrap();
    println!(
        "GOLDEN_CAPTURED entries={} median_char_ms={:.3}",
        doc["entries"].as_array().unwrap().len(),
        median_char_ms
    );
}
