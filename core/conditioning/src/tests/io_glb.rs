use crate::bake::bake_pbr_maps;
use crate::hull::{decompose_convex_hulls, decompose_convex_hulls_per_part};
use crate::io::{
    detect_mesh_format, export_albedo_png, export_glb, export_godot_tscn,
    export_obj, export_stl_binary, export_usda, parse_glb, parse_obj,
};
use crate::mesh::{generate_scan_fixture, AssetState, Mesh, PbrMaterial, Texture2D};
use crate::png::{decode_png, encode_png_rgb};
use crate::repair::{
    decimate_qem, fix_normals, normalize, reorient_up, weld, weld_ex,
};
use crate::uv::unwrap_and_pack_uvs;
use std::sync::Arc;

#[test]
fn png_deflate_roundtrip_and_compression() {
    let w = 128u32;
    let h = 128u32;
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 3) as usize;
            rgb[o] = ((x * 2) & 255) as u8;
            rgb[o + 1] = ((y * 2) & 255) as u8;
            rgb[o + 2] = if (x / 16 + y / 16) % 2 == 0 { 220 } else { 40 };
        }
    }
    let encoded = encode_png_rgb(&rgb, w, h);
    let raw_sz = (w * h * 3) as usize;
    assert!(
        encoded.len() < raw_sz / 3,
        "expected strong DEFLATE compression: {} vs raw {}",
        encoded.len(),
        raw_sz
    );
    let decoded = decode_png(&encoded).expect("decode_png must succeed");
    assert_eq!(decoded.width, w);
    assert_eq!(decoded.height, h);
    for i in 0..(w * h) as usize {
        assert_eq!(decoded.rgba[i * 4], rgb[i * 3]);
        assert_eq!(decoded.rgba[i * 4 + 1], rgb[i * 3 + 1]);
        assert_eq!(decoded.rgba[i * 4 + 2], rgb[i * 3 + 2]);
        assert_eq!(decoded.rgba[i * 4 + 3], 255);
    }
}

#[test]
fn glb_albedo_transfer_rebake_and_node_transform_roundtrip() {
    // Create textured high-poly statue with embedded checkerboard albedo texture
    let mut high = generate_scan_fixture("statue", 5, 0.005, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut high, 1e-4);
    fix_normals(&mut high);
    normalize(&mut high, Some(1.8), true, true);
    unwrap_and_pack_uvs(&mut high, 45.0, 0.01);

    let tw = 32u32;
    let th = 32u32;
    let mut tex_rgba = vec![0u8; (tw * th * 4) as usize];
    for y in 0..th {
        for x in 0..tw {
            let o = ((y * tw + x) * 4) as usize;
            let red = (x / 4 + y / 4) % 2 == 0;
            tex_rgba[o] = if red { 220 } else { 30 };
            tex_rgba[o + 1] = 80;
            tex_rgba[o + 2] = if red { 40 } else { 210 };
            tex_rgba[o + 3] = 255;
        }
    }
    high.albedo_tex = Some(Arc::new(Texture2D {
        width: tw,
        height: th,
        rgba: tex_rgba,
    }));

    // Decimate, repack UVs, and bake Normal + AO + Albedo transfer
    let mut low = high.clone();
    decimate_qem(&mut low, 180);
    let uv = unwrap_and_pack_uvs(&mut low, 45.0, 0.01);
    let br = bake_pbr_maps(&low, &high, 64, 8).unwrap();
    assert!(
        br.albedo_png.is_some(),
        "bake_pbr_maps must transfer albedo texture"
    );

    let asset = AssetState {
        mesh: low,
        high_mesh: Some(Arc::new(high)),
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: Some(uv),
        bake_report: Some(Arc::new(br)),
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let alb_png = export_albedo_png(&asset).unwrap();
    assert_eq!(&alb_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let glb = export_glb(&asset, false);
    assert!(
        String::from_utf8_lossy(&glb).contains("\"baseColorTexture\""),
        "GLB must embed baked baseColorTexture"
    );

    // Reloading exported GLB must preserve UVs and decode the embedded baseColorTexture PNG!
    let reloaded = parse_glb(&glb, "reloaded").unwrap();
    assert!(reloaded.has_uvs(), "reloaded GLB must keep TEXCOORD_0");
    assert!(
        reloaded.albedo_tex.is_some(),
        "reloaded GLB must decode embedded baseColorTexture PNG"
    );
    let rt = reloaded.albedo_tex.as_ref().unwrap();
    assert_eq!((rt.width, rt.height), (64, 64));

    // Verify reorient_up works cleanly
    let mut y_up = reloaded.clone();
    let before_z = y_up.aabb().size().z;
    reorient_up(&mut y_up, "y").unwrap();
    assert!((y_up.aabb().size().y - before_z).abs() < 1e-3);
}

#[test]
fn glb_scene_node_transforms_are_applied() {
    // Build a minimal GLB with a translated & 2x-scaled child node
    let mut bin: Vec<u8> = Vec::new();
    // Single triangle in Y-up: (0,0,0), (1,0,0), (0,1,0)
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"translation":[0,5,0],"children":[1]},{"mesh":0,"scale":[2,2,2]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}]}"#;
    let mut jb = json.as_bytes().to_vec();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&jb);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);

    let m = parse_glb(&glb, "xform").unwrap();
    let bb = m.aabb();
    // glTF Y in [5, 7] maps to HullYeah Z in [5, 7], X in [0, 2]
    assert!(
        (bb.min.z - 5.0).abs() < 1e-4,
        "expected min.z=5.0, got {}",
        bb.min.z
    );
    assert!(
        (bb.max.z - 7.0).abs() < 1e-4,
        "expected max.z=7.0, got {}",
        bb.max.z
    );
    assert!(
        (bb.max.x - 2.0).abs() < 1e-4,
        "expected max.x=2.0, got {}",
        bb.max.x
    );
}

#[test]
fn multi_part_assembly_preserve_parts_and_per_part_hulls_roundtrip() {
    // Build a 3-part touching assembly: concave arch `housing` + touching `lid` + `knob`
    let mut housing = generate_scan_fixture("arch", 3, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut housing, 1e-4);
    fix_normals(&mut housing);
    normalize(&mut housing, Some(1.0), true, true);

    let mut lid = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut lid, 1e-4);
    fix_normals(&mut lid);
    // Scale & rest `lid` directly flush on top of `housing` (z = 1.0) so touching seam tests weld isolation!
    for v in &mut lid.verts {
        v.x *= 0.6;
        v.y *= 0.4;
        v.z = (v.z + 1.0) * 0.08 + 1.0;
    }

    let mut knob = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut knob, 1e-4);
    fix_normals(&mut knob);
    for v in &mut knob.verts {
        v.x *= 0.14;
        v.y *= 0.14;
        v.z = (v.z + 1.0) * 0.08 + 1.16;
    }

    let mut asm = Mesh::new("enclosure_asm");
    asm.part_names = vec!["housing".into(), "lid".into(), "knob".into()];
    asm.materials = vec![
        PbrMaterial {
            name: "anodized_teal".into(),
            base_color: [0.18, 0.56, 0.60, 1.0],
            metallic: 0.75,
            roughness: 0.30,
            ..Default::default()
        },
        PbrMaterial {
            name: "brushed_steel".into(),
            base_color: [0.76, 0.80, 0.86, 1.0],
            metallic: 0.92,
            roughness: 0.22,
            ..Default::default()
        },
        PbrMaterial {
            name: "rubber_grip".into(),
            base_color: [0.08, 0.08, 0.09, 1.0],
            metallic: 0.05,
            roughness: 0.90,
            ..Default::default()
        },
    ];
    for (pid, part) in [(0u16, &housing), (1u16, &lid), (2u16, &knob)] {
        let base = asm.verts.len();
        asm.verts.extend_from_slice(&part.verts);
        for &t in &part.tris {
            asm.tris.push([base + t[0], base + t[1], base + t[2]]);
            asm.tri_part.push(pid);
            asm.tri_mat.push(pid);
        }
    }
    assert_eq!(asm.used_part_count(), 3);

    // Export multi-part GLB -> re-import via parse_glb and verify all 3 named parts survive!
    let init_asset = AssetState {
        mesh: asm,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let raw_glb = export_glb(&init_asset, false);
    let mut reloaded = parse_glb(&raw_glb, "reloaded_asm").unwrap();
    assert_eq!(
        reloaded.used_part_count(),
        3,
        "parse_glb must preserve all 3 named sub-parts"
    );
    assert_eq!(reloaded.part_names, vec!["housing", "lid", "knob"]);

    // Part-isolated weld keeps touching parts strictly separate (3 watertight components!)
    weld_ex(&mut reloaded, 1e-4, true);
    fix_normals(&mut reloaded);
    let st = reloaded.stats();
    assert!(
        st.watertight,
        "multi-part welded assembly must remain watertight: B={} NM={}",
        st.boundary_edges, st.non_manifold_edges
    );
    assert_eq!(
        st.components, 3,
        "preserve_parts=true weld must not fuse touching parts"
    );
    assert_eq!(reloaded.used_part_count(), 3);

    // Decimate + UV pack + per-part convex hull decomposition
    decimate_qem(&mut reloaded, 220);
    assert_eq!(reloaded.used_part_count(), 3);
    let uv = unwrap_and_pack_uvs(&mut reloaded, 45.0, 0.01);
    let hr = decompose_convex_hulls_per_part(&reloaded, 7, 0.08, 32);
    assert!(hr.hulls.len() >= 3 && hr.hulls.len() <= 7);
    assert!(hr.hulls.iter().any(
        |h| h.name.starts_with("UCX_housing_") && h.part_name.as_deref() == Some("housing")
    ));
    assert!(hr
        .hulls
        .iter()
        .any(|h| h.name.starts_with("UCX_lid_") && h.part_name.as_deref() == Some("lid")));
    assert!(hr
        .hulls
        .iter()
        .any(|h| h.name.starts_with("UCX_knob_") && h.part_name.as_deref() == Some("knob")));

    let final_asset = AssetState {
        mesh: reloaded,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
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
    let glb = export_glb(&final_asset, true);
    let glb_s = String::from_utf8_lossy(&glb);
    assert!(
        glb_s.contains("\"housing\"")
            && glb_s.contains("\"lid\"")
            && glb_s.contains("\"knob\"")
    );
    assert!(
        glb_s.contains("\"UCX_housing_01\"")
            && glb_s.contains("\"UCX_lid_01\"")
            && glb_s.contains("\"UCX_knob_01\"")
    );

    let usda = export_usda(&final_asset, 1.0);
    assert!(
        usda.contains("def Xform \"housing\"")
            && usda.contains("def Xform \"lid\"")
            && usda.contains("def Xform \"knob\"")
    );
    assert!(usda.contains("UCX_lid_01"));

    let tscn = export_godot_tscn(&final_asset);
    assert!(tscn.contains("[node name=\"Asset\" type=\"Node3D\"]"));
    assert!(tscn.contains("[node name=\"housing\" type=\"StaticBody3D\" parent=\".\"]"));
    assert!(tscn.contains("[node name=\"lid\" type=\"StaticBody3D\" parent=\".\"]"));
    assert!(tscn.contains("parent=\"lid\""));

    let obj = export_obj(&final_asset);
    assert!(obj.contains("o housing") && obj.contains("o lid") && obj.contains("o knob"));
    let obj_rt = parse_obj(&obj, "obj_asm").unwrap();
    assert_eq!(obj_rt.used_part_count(), 3);
}

#[test]
fn detect_mesh_format_identifies_glb_stl_and_obj_streams() {
    let mut bx = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut bx, 1e-5);
    fix_normals(&mut bx);
    let asset = AssetState {
        mesh: bx,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let glb = export_glb(&asset, false);
    let stl = export_stl_binary(&asset.mesh);
    let obj = export_obj(&asset);
    assert_eq!(detect_mesh_format(&glb), Some("glb"));
    assert_eq!(detect_mesh_format(&stl), Some("stl"));
    assert_eq!(detect_mesh_format(obj.as_bytes()), Some("obj"));
    assert_eq!(
        detect_mesh_format(b"solid test\nfacet normal 0 0 1\nendsolid\n"),
        Some("stl")
    );
    assert_eq!(detect_mesh_format(b"random garbage"), None);
}

#[test]
fn usdz_64_byte_aligned_zip_and_pbr_textures_valid() {
    let mut m = generate_scan_fixture("arch", 4, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.0), true, true);
    unwrap_and_pack_uvs(&mut m, 45.0, 0.01);
    let br = bake_pbr_maps(&m, &m, 128, 16).expect("bake must succeed");
    let hr = decompose_convex_hulls(&m, 4, 0.08, 32);
    let asset = AssetState {
        mesh: m,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: Some(Arc::new(hr)),
        uv_report: None,
        bake_report: Some(Arc::new(br)),
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };

    let usdz = crate::io::export_usdz(&asset, 1.0);
    assert!(usdz.len() > 512, "USDZ bundle too small");
    assert_eq!(
        &usdz[0..4],
        &[0x50, 0x4B, 0x03, 0x04],
        "must start with ZIP local file header"
    );

    // Parse every local file header and verify 64-byte payload alignment & STORE method
    let mut off = 0usize;
    let mut names = Vec::new();
    while off + 30 <= usdz.len() && &usdz[off..off + 4] == &[0x50, 0x4B, 0x03, 0x04] {
        let method = u16::from_le_bytes([usdz[off + 8], usdz[off + 9]]);
        let comp_sz = u32::from_le_bytes([
            usdz[off + 18],
            usdz[off + 19],
            usdz[off + 20],
            usdz[off + 21],
        ]) as usize;
        let uncomp_sz = u32::from_le_bytes([
            usdz[off + 22],
            usdz[off + 23],
            usdz[off + 24],
            usdz[off + 25],
        ]) as usize;
        let name_len = u16::from_le_bytes([usdz[off + 26], usdz[off + 27]]) as usize;
        let extra_len = u16::from_le_bytes([usdz[off + 28], usdz[off + 29]]) as usize;
        assert_eq!(method, 0, "USDZ must use uncompressed STORE (method 0)");
        assert_eq!(comp_sz, uncomp_sz, "STORE sizes must match");
        let name = std::str::from_utf8(&usdz[off + 30..off + 30 + name_len])
            .unwrap()
            .to_string();
        let payload_off = off + 30 + name_len + extra_len;
        assert_eq!(
            payload_off % 64,
            0,
            "USDZ entry '{name}' payload offset {payload_off} must be 64-byte aligned"
        );
        let payload = &usdz[payload_off..payload_off + comp_sz];
        if name.ends_with(".png") {
            assert_eq!(
                &payload[0..8],
                &[137, 80, 78, 71, 13, 10, 26, 10],
                "embedded PNG header invalid"
            );
            let dec = decode_png(payload).expect("embedded PNG must decode");
            assert_eq!((dec.width, dec.height), (128, 128));
        } else if name == "asset.usda" {
            let txt = std::str::from_utf8(payload).unwrap();
            assert!(txt.contains("UsdPreviewSurface"));
            assert!(txt.contains("UsdUVTexture"));
            assert!(txt.contains("@textures/normal.png@"));
            assert!(txt.contains("PhysicsMassAPI"));
            assert!(txt.contains("PhysicsMeshCollisionAPI"));
        }
        names.push(name);
        off = payload_off + comp_sz;
    }
    assert_eq!(
        names.first().map(|s| s.as_str()),
        Some("asset.usda"),
        "USDZ entry 0 must be asset.usda"
    );
    assert!(names.iter().any(|n| n == "textures/normal.png"));
    assert!(names
        .iter()
        .any(|n| n == "textures/orm.png" || n == "textures/ao.png"));
    // Central directory header follows local entries, ending with EOCD signature
    assert_eq!(
        &usdz[off..off + 4],
        &[0x50, 0x4B, 0x01, 0x02],
        "central directory signature expected"
    );
    assert_eq!(
        &usdz[usdz.len() - 22..usdz.len() - 18],
        &[0x50, 0x4B, 0x05, 0x06],
        "EOCD signature expected"
    );
}

#[test]
fn glb_khr_mesh_quantization_shrinks_geometry_and_roundtrips() {
    let mut m = generate_scan_fixture("statue", 6, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut m, 1e-4);
    fix_normals(&mut m);
    normalize(&mut m, Some(1.8), true, true);
    unwrap_and_pack_uvs(&mut m, 45.0, 0.01);
    let orig_tris = m.tris.len();
    let orig_bb = m.aabb();

    let asset = AssetState {
        mesh: m,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: None,
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };

    let raw_glb = export_glb(&asset, false);
    let q_glb = crate::io::export_glb_quantized(&asset, false);
    let ratio = raw_glb.len() as f64 / q_glb.len() as f64;
    assert!(
        ratio >= 2.0,
        "KHR_mesh_quantization should shrink geometry GLB >=2.0x, got {ratio:.2}x (raw={}B vs q={}B)",
        raw_glb.len(),
        q_glb.len()
    );
    let q_txt = String::from_utf8_lossy(&q_glb);
    assert!(q_txt.contains("KHR_mesh_quantization"));
    assert!(q_txt.contains(r#""componentType":5122"#));
    assert!(q_txt.contains(r#""componentType":5120"#));

    // Round-trip quantized GLB back through parse_glb
    let mut reloaded =
        crate::io::parse_glb(&q_glb, "statue_q").expect("quantized GLB must reload");
    weld(&mut reloaded, 1e-4);
    assert_eq!(reloaded.tris.len(), orig_tris);
    let r_bb = reloaded.aabb();
    assert!(
        (r_bb.min - orig_bb.min).len() < 2e-3,
        "min bbox drift too large"
    );
    assert!(
        (r_bb.max - orig_bb.max).len() < 2e-3,
        "max bbox drift too large"
    );
    assert!(reloaded.has_uvs(), "quantized UVs must round-trip");
}

