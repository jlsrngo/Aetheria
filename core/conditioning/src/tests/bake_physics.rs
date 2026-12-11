use crate::bake::bake_pbr_maps;
use crate::hull::decompose_convex_hulls_per_part;
use crate::io::{
    export_glb, export_mujoco_mjcf,
    export_obj, export_orm_png,
    export_urdf, export_usda, parse_glb,
};
use crate::mesh::{generate_scan_fixture, AssetState, Mesh, PbrMaterial};
use crate::physics::{compute_physics_report, infer_density_from_material};
use crate::png::decode_png;
use crate::remesh::remesh_isotropic;
use crate::repair::{
    decimate_qem, fill_holes, fix_normals, normalize, prune_components, weld,
};
use crate::uv::unwrap_and_pack_uvs;
use std::sync::Arc;

#[test]
fn remesh_and_high_to_low_bake_embeds_pbr_textures_in_glb() {
    let mut m = generate_scan_fixture("statue", 6, 0.008, 2, 2, 0.15, 10.0).unwrap();
    weld(&mut m, 1e-4);
    prune_components(&mut m, Some(1), 0.01);
    fix_normals(&mut m);
    fill_holes(&mut m, 64);
    normalize(&mut m, Some(1.8), true, true);
    let high = m.clone();

    // Isotropic remesh preserves watertightness
    remesh_isotropic(&mut m, 500, 2);
    let rm = m.stats();
    assert!(
        rm.watertight,
        "remesh must remain watertight: B={} NM={} WC={}",
        rm.boundary_edges, rm.non_manifold_edges, rm.winding_conflicts
    );

    // Decimate + ARAP + OBB MaxRects UV pack
    decimate_qem(&mut m, 300);
    let uv = unwrap_and_pack_uvs(&mut m, 45.0, 0.01);
    assert!(
        uv.coverage >= 0.45,
        "OBB+MaxRects UV coverage expected >= 45%, got {:.1}%",
        uv.coverage * 100.0
    );
    assert_eq!(uv.overlapping_charts, 0);

    // Bake tangent-space normal + Fast-SDF-AO from high -> low
    let br = bake_pbr_maps(&m, &high, 128, 8).unwrap();
    assert!(
        br.baked_texels > 4000,
        "expected substantial baked texels, got {}",
        br.baked_texels
    );
    assert!(
        br.mean_ao > 0.15 && br.mean_ao <= 1.0,
        "unexpected mean_ao={}",
        br.mean_ao
    );
    assert_eq!(&br.normal_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&br.ao_png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let asset = AssetState {
        mesh: m,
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
    let glb = export_glb(&asset, false);
    assert_eq!(&glb[0..4], b"glTF");
    let glb_str = String::from_utf8_lossy(&glb);
    assert!(
        glb_str.contains("\"normalTexture\""),
        "GLB must embed normalTexture"
    );
    assert!(
        glb_str.contains("\"occlusionTexture\""),
        "GLB must embed occlusionTexture"
    );
    assert!(
        glb_str.contains("\"TANGENT\""),
        "GLB must emit VEC4 TANGENT attribute"
    );
}

#[test]
fn multi_material_pbr_preservation_and_packed_orm_bake_roundtrip() {
    let mut high = generate_scan_fixture("statue", 5, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut high, 1e-4);
    fix_normals(&mut high);
    normalize(&mut high, Some(1.6), true, true);

    // Assign two distinct Forma-style PBR materials by Z height: anodized_teal (metal) + rubber_grip (matte)
    high.materials = vec![
        PbrMaterial {
            name: "anodized_teal".into(),
            base_color: [0.18, 0.56, 0.60, 1.0],
            metallic: 0.85,
            roughness: 0.25,
            emissive: [0.0, 0.0, 0.0],
            albedo_tex: None,
        },
        PbrMaterial {
            name: "rubber_grip".into(),
            base_color: [0.08, 0.08, 0.09, 1.0],
            metallic: 0.05,
            roughness: 0.90,
            emissive: [0.0, 0.0, 0.0],
            albedo_tex: None,
        },
    ];
    high.tri_mat = high
        .tris
        .iter()
        .map(|&t| {
            let cz = (high.verts[t[0]].z + high.verts[t[1]].z + high.verts[t[2]].z) / 3.0;
            if cz < 0.8 {
                0u16
            } else {
                1u16
            }
        })
        .collect();
    assert_eq!(high.used_material_count(), 2);

    // 1) Unbaked multi-material GLB round-trip preserves names, baseColorFactor, metallic, roughness, tri_mat!
    let unbaked_asset = AssetState {
        mesh: high.clone(),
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
    let raw_glb = export_glb(&unbaked_asset, false);
    let reloaded = parse_glb(&raw_glb, "reloaded_multi").unwrap();
    assert_eq!(
        reloaded.used_material_count(),
        2,
        "reloaded GLB must preserve both PBR materials"
    );
    let teal = reloaded
        .materials
        .iter()
        .find(|m| m.name == "anodized_teal")
        .expect("anodized_teal missing");
    let rubber = reloaded
        .materials
        .iter()
        .find(|m| m.name == "rubber_grip")
        .expect("rubber_grip missing");
    assert!((teal.metallic - 0.85).abs() < 1e-3 && (teal.roughness - 0.25).abs() < 1e-3);
    assert!((teal.base_color[1] - 0.56).abs() < 1e-3);
    assert!((rubber.metallic - 0.05).abs() < 1e-3 && (rubber.roughness - 0.90).abs() < 1e-3);

    // 2) Geometry ops (remesh + QEM decimate + UV pack) preserve both materials and watertightness!
    let mut low = reloaded.clone();
    weld(&mut low, 1e-4);
    remesh_isotropic(&mut low, 420, 2);
    assert!(low.stats().watertight);
    assert_eq!(
        low.used_material_count(),
        2,
        "remesh must preserve multi-material assignments"
    );
    decimate_qem(&mut low, 220);
    assert!(low.stats().watertight);
    assert_eq!(
        low.used_material_count(),
        2,
        "QEM decimate must preserve multi-material assignments"
    );
    let uv = unwrap_and_pack_uvs(&mut low, 45.0, 0.01);

    // 3) Unbaked OBJ & USDA exports emit usemtl & UsdPreviewSurface + GeomSubset bindings
    let unbaked_low = AssetState {
        mesh: low.clone(),
        high_mesh: Some(Arc::new(reloaded.clone())),
        lods: Arc::new(Vec::new()),
        hull_report: None,
        uv_report: Some(uv.clone()),
        bake_report: None,
        physics_report: None,
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };
    let obj = export_obj(&unbaked_low);
    assert!(obj.contains("usemtl anodized_teal") && obj.contains("usemtl rubber_grip"));
    let usda = export_usda(&unbaked_low, 1.0);
    assert!(usda.contains("UsdPreviewSurface") && usda.contains("GeomSubset"));
    assert!(usda.contains("anodized_teal") && usda.contains("rubber_grip"));

    // 4) Single-draw-call Packed ORM (`R=AO, G=Roughness, B=Metallic`) + multi-material Albedo bake
    let br = bake_pbr_maps(&low, &reloaded, 64, 8).unwrap();
    assert!(
        br.albedo_png.is_some(),
        "multi-material bake must generate albedo_png"
    );
    assert!(br.orm_png.is_some(), "bake must generate packed orm_png");

    let baked_asset = AssetState {
        mesh: low,
        high_mesh: Some(Arc::new(reloaded)),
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
    let orm_bytes = export_orm_png(&baked_asset).unwrap();
    let orm_img = decode_png(&orm_bytes).unwrap();
    // Verify ORM pixels actually encode BOTH metallic/smooth teal (B>180, G<90) and matte rubber (B<40, G>200)
    let mut saw_metal = false;
    let mut saw_matte = false;
    for px in orm_img.rgba.chunks_exact(4) {
        if px[2] > 180 && px[1] < 90 {
            saw_metal = true;
        }
        if px[2] < 40 && px[1] > 200 {
            saw_matte = true;
        }
    }
    assert!(
        saw_metal && saw_matte,
        "ORM texture must contain both metallic and matte regions"
    );

    let baked_glb = export_glb(&baked_asset, false);
    let glb_str = String::from_utf8_lossy(&baked_glb);
    assert!(
        glb_str.contains("\"baseColorTexture\""),
        "baked multi-material GLB must embed baseColorTexture"
    );
    assert!(
        glb_str.contains("\"metallicRoughnessTexture\""),
        "baked multi-material GLB must embed metallicRoughnessTexture (ORM)"
    );
    assert!(glb_str.contains("\"normalTexture\"") && glb_str.contains("\"occlusionTexture\""));
}

#[test]
fn exact_polyhedral_inertia_matches_analytical_box_and_tipping_stability() {
    // 1) Watertight rectangular solid: sx=2.0, sy=1.0, sz=0.5, density=2700 kg/m^3 (aluminum)
    // Analytical volume = 1.0 m^3, mass = 2700.0 kg
    // Ixx = m*(sy^2 + sz^2)/12 = 2700 * 1.25 / 12 = 281.25
    // Iyy = m*(sx^2 + sz^2)/12 = 2700 * 4.25 / 12 = 956.25
    // Izz = m*(sx^2 + sy^2)/12 = 2700 * 5.00 / 12 = 1125.00
    let mut bx = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut bx, 1e-5);
    fix_normals(&mut bx);
    let bb = bx.aabb();
    let sz = bb.size();
    for v in &mut bx.verts {
        v.x = (v.x - bb.min.x) / sz.x * 2.0 + 3.0; // offset center to (4.0, -1.5, 0.25) to test parallel-axis shift!
        v.y = (v.y - bb.min.y) / sz.y * 1.0 - 2.0;
        v.z = (v.z - bb.min.z) / sz.z * 0.5;
    }
    assert!(bx.stats().watertight);
    assert_eq!(infer_density_from_material("anodized_aluminum"), 2700.0);
    assert_eq!(infer_density_from_material("brushed_steel"), 7850.0);
    assert_eq!(infer_density_from_material("rubber_grip"), 1150.0);

    let phys = compute_physics_report(&bx, Some(2700.0), None);
    let t = &phys.total;
    assert!((t.volume - 1.0).abs() < 1e-5, "vol={}", t.volume);
    assert!((t.mass - 2700.0).abs() < 1e-2, "mass={}", t.mass);
    assert!(
        (t.com.x - 4.0).abs() < 1e-5
            && (t.com.y + 1.5).abs() < 1e-5
            && (t.com.z - 0.25).abs() < 1e-5,
        "com={:?}",
        t.com
    );
    assert!((t.inertia[0] - 281.25).abs() < 1e-2, "Ixx={}", t.inertia[0]);
    assert!((t.inertia[1] - 956.25).abs() < 1e-2, "Iyy={}", t.inertia[1]);
    assert!((t.inertia[2] - 1125.0).abs() < 1e-2, "Izz={}", t.inertia[2]);
    assert!(
        t.inertia[3].abs() < 1e-3 && t.inertia[4].abs() < 1e-3 && t.inertia[5].abs() < 1e-3,
        "off-diag={:?}",
        &t.inertia[3..]
    );
    assert!(phys.stable, "centered box must be stable");
    assert!(
        (phys.support_margin - 0.5).abs() < 1e-4,
        "expected support_margin=0.5, got {}",
        phys.support_margin
    );

    // 2) Severe cantilever overhang: small grounded foot + massive heavy cantilevered arm -> unstable!
    let mut foot = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut foot, 1e-5);
    fix_normals(&mut foot);
    for v in &mut foot.verts {
        v.x = v.x * 0.10;
        v.y = v.y * 0.10;
        v.z = (v.z + 1.0) * 0.10; // z in [0, 0.20]
    }
    let mut arm = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut arm, 1e-5);
    fix_normals(&mut arm);
    for v in &mut arm.verts {
        v.x = v.x * 0.50 + 0.80; // overhanging +X in [0.30, 1.30]
        v.y = v.y * 0.20;
        v.z = (v.z + 1.0) * 0.20 + 0.20; // z in [0.20, 0.60], off the ground!
    }
    let mut cant = Mesh::new("cantilever");
    cant.verts.extend_from_slice(&foot.verts);
    cant.tris.extend_from_slice(&foot.tris);
    let base = cant.verts.len();
    cant.verts.extend_from_slice(&arm.verts);
    for &tri in &arm.tris {
        cant.tris
            .push([base + tri[0], base + tri[1], base + tri[2]]);
    }
    let cant_phys = compute_physics_report(&cant, Some(1000.0), None);
    assert!(
        !cant_phys.stable,
        "heavily cantilevered mesh must report unstable (margin={})",
        cant_phys.support_margin
    );
    assert!(
        cant_phys.support_margin < -0.2,
        "expected negative support margin, got {}",
        cant_phys.support_margin
    );
}

#[test]
fn multipart_robotics_mjcf_urdf_and_usd_physics_export() {
    // Two-part multi-material assembly: aluminum base + brushed_steel top block
    let mut base_part = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut base_part, 1e-5);
    fix_normals(&mut base_part);
    let bbb = base_part.aabb();
    let bsz = bbb.size();
    for v in &mut base_part.verts {
        v.x = ((v.x - bbb.min.x) / bsz.x - 0.5) * 0.4;
        v.y = ((v.y - bbb.min.y) / bsz.y - 0.5) * 0.4;
        v.z = (v.z - bbb.min.z) / bsz.z * 0.2; // 0.4 x 0.4 x 0.2 -> vol = 0.032 m^3
    }
    let mut top_part = generate_scan_fixture("crate", 2, 0.0, 0, 0, 0.0, 1.0).unwrap();
    weld(&mut top_part, 1e-5);
    fix_normals(&mut top_part);
    let tbb = top_part.aabb();
    let tsz = tbb.size();
    for v in &mut top_part.verts {
        v.x = ((v.x - tbb.min.x) / tsz.x - 0.5) * 0.2;
        v.y = ((v.y - tbb.min.y) / tsz.y - 0.5) * 0.2;
        v.z = (v.z - tbb.min.z) / tsz.z * 0.2 + 0.2; // 0.2 x 0.2 x 0.2 -> vol = 0.008 m^3
    }

    let mut asm = Mesh::new("robot_base");
    asm.part_names = vec!["chassis".into(), "turret".into()];
    asm.materials = vec![
        PbrMaterial {
            name: "anodized_aluminum".into(),
            base_color: [0.3, 0.5, 0.7, 1.0],
            metallic: 0.8,
            roughness: 0.3,
            ..Default::default()
        },
        PbrMaterial {
            name: "brushed_steel".into(),
            base_color: [0.7, 0.7, 0.75, 1.0],
            metallic: 0.9,
            roughness: 0.2,
            ..Default::default()
        },
    ];
    for (pid, p) in [(0u16, &base_part), (1u16, &top_part)] {
        let b = asm.verts.len();
        asm.verts.extend_from_slice(&p.verts);
        for &t in &p.tris {
            asm.tris.push([b + t[0], b + t[1], b + t[2]]);
            asm.tri_part.push(pid);
            asm.tri_mat.push(pid);
        }
    }

    // Auto-infer density from material names: chassis=2700 * 0.032 = 86.4 kg, turret=7850 * 0.008 = 62.8 kg -> total = 149.2 kg
    let phys = compute_physics_report(&asm, None, None);
    assert_eq!(phys.parts.len(), 2);
    assert!(
        (phys.parts[0].mass - 86.4).abs() < 0.05,
        "chassis mass={}",
        phys.parts[0].mass
    );
    assert!(
        (phys.parts[1].mass - 62.8).abs() < 0.05,
        "turret mass={}",
        phys.parts[1].mass
    );
    assert!(
        (phys.total.mass - 149.2).abs() < 0.1,
        "total mass={}",
        phys.total.mass
    );
    assert!(phys.stable);

    let hr = decompose_convex_hulls_per_part(&asm, 6, 0.08, 32);
    let asset = AssetState {
        mesh: asm,
        high_mesh: None,
        lods: Arc::new(Vec::new()),
        hull_report: Some(Arc::new(hr)),
        uv_report: None,
        bake_report: None,
        physics_report: Some(Arc::new(phys)),
        quad_report: None,
        local_report: None,
        audit_report: None,
        fair_report: None,
        stabilize_report: None,
    };

    let mjcf = export_mujoco_mjcf(&asset);
    assert!(mjcf.contains("<mujoco model=\"robot_base\">"));
    assert!(mjcf.contains("<body name=\"chassis\""));
    assert!(mjcf.contains("<body name=\"turret\""));
    assert!(mjcf.contains("fullinertia="));
    assert!(mjcf.contains("mesh=\"chassis_vis\"") && mjcf.contains("mesh=\"turret_vis\""));
    assert!(
        mjcf.contains("mesh=\"UCX_chassis_01\"") && mjcf.contains("mesh=\"UCX_turret_01\"")
    );

    let urdf = export_urdf(&asset, "robot_base");
    assert!(urdf.contains("<robot name=\"robot_base\">"));
    assert!(
        urdf.contains("<link name=\"chassis\">") && urdf.contains("<link name=\"turret\">")
    );
    assert!(urdf.contains("<joint name=\"joint_turret\" type=\"fixed\">"));
    assert!(urdf.contains("<inertia ixx="));

    let usda = export_usda(&asset, 1.0);
    assert!(usda.contains("PhysicsRigidBodyAPI") && usda.contains("PhysicsMassAPI"));
    assert!(usda.contains("physics:mass = 86.400000"));
    assert!(usda.contains("physics:mass = 62.800000"));
    assert!(usda.contains("physics:diagonalInertia ="));
    assert!(usda.contains("physics:principalAxes ="));
}

