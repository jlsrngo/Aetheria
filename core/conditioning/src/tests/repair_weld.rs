use crate::hull::decompose_convex_hulls;
use crate::io::{
    export_glb, export_godot_tscn,
    export_obj, export_stl_binary, export_studio_png, export_svg_sheet, export_usda, parse_glb, parse_obj, parse_stl,
};
use crate::math::Vec3;
use crate::mesh::{generate_scan_fixture, AssetState, Mesh};
use crate::png::decode_png;
use crate::repair::{
    decimate_qem, fill_holes, fix_normals, normalize, prune_components,
    repair_non_manifold, weld,
};
use crate::uv::unwrap_and_pack_uvs;
use std::sync::Arc;

#[test]
fn messy_genai_statue_repairs_to_watertight_and_decimates_cleanly() {
    // Generate messy raw scan: 1200+ tris, 4 holes, 5 floating debris shards, 20% flipped tris, 100x cm scale!
    let mut m = generate_scan_fixture("statue", 6, 0.008, 4, 5, 0.20, 100.0).unwrap();
    let raw = m.stats();
    assert!(!raw.watertight, "raw scan must start non-watertight");
    assert!(raw.components > 1, "raw scan must have floaters");

    weld(&mut m, 1e-4);
    prune_components(&mut m, Some(1), 0.01);
    fix_normals(&mut m);
    let filled = fill_holes(&mut m, 64);
    assert!(filled >= 4, "expected >=4 holes filled, got {filled}");
    normalize(&mut m, Some(1.8), true, true);

    let repaired = m.stats();
    assert!(
        repaired.watertight,
        "repaired statue must be watertight: B={} NM={} WC={}",
        repaired.boundary_edges, repaired.non_manifold_edges, repaired.winding_conflicts
    );
    assert_eq!(repaired.components, 1);
    assert!(repaired.grounded);
    assert!((repaired.bbox.size().z - 1.8).abs() < 1e-3);

    // Garland-Heckbert QEM decimate down to 250 tris while keeping watertightness!
    decimate_qem(&mut m, 250);
    let dec = m.stats();
    assert!(
        dec.tris <= 260,
        "decimated tris should hit budget, got {}",
        dec.tris
    );
    assert!(
        dec.watertight,
        "QEM decimation must preserve watertightness: B={} NM={} WC={}",
        dec.boundary_edges, dec.non_manifold_edges, dec.winding_conflicts
    );

    // UV unwrap & pack
    let uv = unwrap_and_pack_uvs(&mut m, 45.0, 0.01);
    assert!(uv.charts >= 1);
    assert!(uv.coverage > 0.20, "UV coverage too low: {}", uv.coverage);
    assert_eq!(uv.overlapping_charts, 0);

    // Convex hull decomposition
    let hr = decompose_convex_hulls(&m, 6, 0.08, 32);
    assert!(!hr.hulls.is_empty() && hr.hulls.len() <= 6);
    assert!(hr.max_verts_per_hull <= 32);

    let mut lod1 = m.clone();
    decimate_qem(&mut lod1, 120);
    let asset = AssetState {
        mesh: m,
        high_mesh: None,
        lods: Arc::new(vec![("LOD1".into(), lod1)]),
        hull_report: Some(Arc::new(hr)),
        uv_report: Some(uv),
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let glb = export_glb(&asset, true);
    assert_eq!(&glb[0..4], b"glTF");
    assert!(
        String::from_utf8_lossy(&glb).contains("_LOD1"),
        "GLB must export LOD1 node"
    );
    let reparsed = parse_glb(&glb, "roundtrip").unwrap();
    assert!(reparsed.tris.len() >= asset.mesh.tris.len());

    let obj = export_obj(&asset);
    let obj_m = parse_obj(&obj, "obj_rt").unwrap();
    assert_eq!(obj_m.tris.len(), asset.mesh.tris.len());
    assert!(obj_m.has_uvs(), "OBJ parser must preserve vt UVs");

    let stl = export_stl_binary(&asset.mesh);
    let stl_m = parse_stl(&stl, "stl_rt").unwrap();
    assert_eq!(stl_m.tris.len(), asset.mesh.tris.len());

    let usda = export_usda(&asset, 1.0);
    assert!(usda.contains("PhysicsMeshCollisionAPI"));
    assert!(usda.contains("def Mesh \"LOD1\""), "USDA must export LOD1");
    let tscn = export_godot_tscn(&asset);
    assert!(tscn.contains("ConvexPolygonShape3D"));
    let png = export_studio_png(&asset, 320, 240);
    assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert!(
        png.len() < 80_000,
        "compressed studio PNG should be compact, got {}B",
        png.len()
    );
    let svg = export_svg_sheet(&asset);
    assert!(svg.starts_with("<svg"));
}

#[test]
fn weld_bridges_spatial_hash_cell_boundaries() {
    // Two triangles whose shared seam vertices straddle x = 1.0 (cell boundary at eps = 1e-2)
    let mut m = Mesh::new("seam");
    m.verts = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.9995, 0.0, 0.0),
        Vec3::new(0.9995, 1.0, 0.0),
        Vec3::new(1.0005, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(1.0005, 1.0, 0.0),
    ];
    m.tris = vec![[0, 1, 2], [3, 4, 5]];
    weld(&mut m, 1e-2);
    assert_eq!(
        m.verts.len(),
        4,
        "vertices 0.001 apart across cell boundary must weld"
    );
}

#[test]
fn repair_non_manifold_strips_fins_and_duplicates() {
    let mut m = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-5);
    assert!(m.stats().watertight);
    // Inject a duplicate reversed face and a dangling non-manifold fin on an existing edge
    let t0 = m.tris[0];
    m.tris.push([t0[0], t0[2], t0[1]]);
    let fin_v = m.verts.len();
    m.verts.push(Vec3::new(5.0, 5.0, 5.0));
    m.tris.push([t0[0], t0[1], fin_v]);
    assert!(m.stats().non_manifold_edges > 0);

    let fixed = repair_non_manifold(&mut m);
    assert!(fixed >= 2);
    fix_normals(&mut m);
    let st = m.stats();
    assert_eq!(st.non_manifold_edges, 0);
    assert!(
        st.watertight,
        "repaired mesh must be watertight: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );
}

#[test]
fn concave_hole_ear_clipping_closes_without_adding_center_spike() {
    let mut m = generate_scan_fixture("crate", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-5);
    fix_normals(&mut m);
    // Punch an L-shaped multi-triangle concave hole on the top (+Z) face (z > 0.99)
    let mut drop_set = std::collections::HashSet::new();
    for (ti, &t) in m.tris.iter().enumerate() {
        let c = (m.verts[t[0]] + m.verts[t[1]] + m.verts[t[2]]) / 3.0;
        if c.z > 0.99
            && ((c.x > -0.25 && c.x < 0.25 && c.y > -0.25 && c.y < 0.0)
                || (c.x > -0.25 && c.x < 0.0 && c.y >= 0.0 && c.y < 0.25))
        {
            drop_set.insert(ti);
        }
    }
    assert!(
        drop_set.len() >= 4,
        "expected concave L-shaped hole of >=4 tris"
    );
    m.tris = m
        .tris
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !drop_set.contains(i))
        .map(|(_, t)| t)
        .collect();
    let verts_before = m.verts.len();
    assert!(!m.stats().watertight);

    let filled = fill_holes(&mut m, 64);
    assert_eq!(filled, 1);
    let st = m.stats();
    assert!(
        st.watertight,
        "ear-clipped concave hole must be watertight: B={} NM={} WC={}",
        st.boundary_edges, st.non_manifold_edges, st.winding_conflicts
    );
    assert_eq!(
        m.verts.len(),
        verts_before,
        "ear-clipping should close concave hole without adding a centroid vertex"
    );
}

#[test]
fn malformed_inputs_never_panic() {
    for bad in [
        &[][..],
        b"glTF",
        b"glTF\x02\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xffJSON{}",
        b"not a file",
    ] {
        assert!(parse_glb(bad, "bad").is_err());
        assert!(parse_stl(bad, "bad").is_err());
        assert!(decode_png(bad).is_err());
    }
    assert!(parse_obj("v nan inf 0\nf 999 1000 1001\n", "bad").is_err());
    // Valid-looking PNG header with corrupt zlib payload
    let mut corrupt_png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    corrupt_png.extend_from_slice(&[0, 0, 0, 13]);
    corrupt_png.extend_from_slice(b"IHDR");
    corrupt_png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    corrupt_png.extend_from_slice(&[0, 0, 0, 4]);
    corrupt_png.extend_from_slice(b"IDAT");
    corrupt_png.extend_from_slice(&[0x78, 0x01, 0xFF, 0xFF, 0, 0, 0, 0]);
    assert!(decode_png(&corrupt_png).is_err());
}

