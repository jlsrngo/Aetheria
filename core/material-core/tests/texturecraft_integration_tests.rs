use forma_core::enhanced::bvh::MeshBvh;
use forma_core::enhanced::uv_gbuffer::UvGBuffer;
use forma_core::math::Vec3;
use forma_core::mesh::{Face, PolyMesh};
use forma_core::primitives::make_sphere;
use forma_core::uv::unwrap_lscm_with_policy;
use forma_core::uv_policy::UvPolicy;
use material_core::blend::BlendMode;
use material_core::generators::squared_distance_line;
use material_core::image_buf::{
    diffuse_rgba_pull_push, dilate_gray_gutters, dilate_rgba_gutters, DilationMap, TextureGray,
    TextureRgba,
};
use material_core::layers::{bake_smart_material, evaluate_smart_mask};
use material_core::paint::{
    commit_paint_onto_maps, rasterize_3d_stamp, rasterize_uv_stamp, BrushStamp, PaintCanvas,
};
use material_core::{
    bake_mesh_maps, compute_uv_border_distance, evaluate_generator, evaluate_material_invariants,
    rnm, sample_projection, BakedMeshMaps, CompiledGraph, GeneratorKind, MaterialGraph,
    MeshMapKind, MeshMapSettings, PresetRegistry, ProjectionKind, SurfaceSample, WearInputs,
    WearParams,
};

#[test]
fn ten_mesh_maps_and_high_to_low_transfer_meet_g4_g9_g11_g12() {
    let mut low = make_sphere(0.30, 12, 8, 1);
    unwrap_lscm_with_policy(&mut low, 45.0, 0.01, UvPolicy::baseline()).unwrap();

    let mut high = make_sphere(0.32, 20, 14, 1);
    for (i, v) in high.verts.iter_mut().enumerate() {
        let dir = v.normalized();
        let bump = 0.012 * ((i as f64 * 0.7).sin());
        *v = dir * (0.32 + bump);
    }

    let settings = MeshMapSettings {
        resolution: 64,
        padding: 6,
        ao_rays: 12,
        thickness_rays: 12,
        pull_push_diffusion: true,
        ..Default::default()
    };

    let baked_a: BakedMeshMaps = bake_mesh_maps(&low, Some(&high), &settings).expect("bake 10 maps");
    let baked_b: BakedMeshMaps = bake_mesh_maps(&low, Some(&high), &settings).expect("bake repeat");

    assert_eq!(baked_a.width, 64);
    assert_eq!(baked_a.height, 64);
    for kind in MeshMapKind::ALL {
        let img = baked_a.get_rgba(kind).expect("map present");
        assert_eq!(img.width, 64);
        assert_eq!(img.height, 64);
    }

    // G9 determinism check across key outputs
    assert_eq!(
        baked_a.normal.as_ref().unwrap().pixels,
        baked_b.normal.as_ref().unwrap().pixels
    );
    assert_eq!(
        baked_a.bent_normal.as_ref().unwrap().pixels,
        baked_b.bent_normal.as_ref().unwrap().pixels
    );

    // G12 bent normal unit length check + height variation check
    let bn = baked_a.bent_normal.as_ref().unwrap();
    let mut unit_ok = 0usize;
    for y in 0..bn.height {
        for x in 0..bn.width {
            let p = bn.get(x, y);
            let vx = p[0] * 2.0 - 1.0;
            let vy = p[1] * 2.0 - 1.0;
            let vz = p[2] * 2.0 - 1.0;
            let len = (vx * vx + vy * vy + vz * vz).sqrt();
            if (len - 1.0).abs() <= 0.03 {
                unit_ok += 1;
            }
        }
    }
    assert!(
        unit_ok as f32 / (bn.width * bn.height) as f32 > 0.98,
        "bent normals must be unit-length: {unit_ok}"
    );
    let hm = baked_a.height_map.as_ref().unwrap();
    let min_h = *hm.pixels.iter().min().unwrap();
    let max_h = *hm.pixels.iter().max().unwrap();
    assert!(
        max_h > min_h,
        "high-to-low displacement should vary height map: {min_h}..{max_h}"
    );
}

#[test]
fn bfs_dilation_and_pull_push_diffusion_fill_gutters_cleanly() {
    let mut covered = vec![false; 16 * 16];
    for y in 6..10 {
        for x in 6..10 {
            covered[y * 16 + x] = true;
        }
    }
    let dmap = DilationMap::new(&covered, 16, 16, Some(4));
    assert!(dmap.source(5, 7).is_some());
    assert!(dmap.source(0, 0).is_none());

    let mut tex = TextureRgba::filled(16, 16, [0, 0, 0, 0]);
    for y in 6..10 {
        for x in 6..10 {
            tex.set(x, y, [0.9, 0.3, 0.2, 1.0]);
        }
    }
    dilate_rgba_gutters(&mut tex, 4);
    assert!(tex.pixels[(7 * 16 + 4) * 4] > 180);

    let mut gray = TextureGray::filled(16, 16, 0);
    for y in 6..10 {
        for x in 6..10 {
            gray.set(x, y, 0.8);
        }
    }
    dilate_gray_gutters(&mut gray, &covered, 3);
    assert!(gray.pixels[7 * 16 + 4] > 180);

    diffuse_rgba_pull_push(&mut tex, &covered);
    assert!(
        tex.pixels[0] > 150,
        "pull-push must fill far corner from center texels"
    );
}

#[test]
fn sixteen_generators_edt_and_five_projections_evaluate_validly() {
    let mut line = [
        0.0f32,
        f32::INFINITY,
        f32::INFINITY,
        f32::INFINITY,
        f32::INFINITY,
        0.0,
        f32::INFINITY,
    ];
    squared_distance_line(&mut line);
    assert_eq!(line, [0.0, 1.0, 4.0, 4.0, 1.0, 0.0, 1.0]);

    let mut covered = vec![false; 32 * 32];
    for y in 8..24 {
        for x in 8..24 {
            covered[y * 32 + x] = true;
        }
    }
    let edt = compute_uv_border_distance(&covered, 32, 32, 0.25);
    assert!(edt[8 * 32 + 16] > edt[16 * 32 + 16]);

    let params = WearParams::default();
    let edge_in = WearInputs {
        curvature: 0.9,
        blurred_curvature: 0.85,
        ao: 0.95,
        ..Default::default()
    };
    let cavity_in = WearInputs {
        curvature: 0.15,
        blurred_curvature: 0.2,
        ao: 0.15,
        ..Default::default()
    };
    assert!(
        evaluate_generator(GeneratorKind::EdgeWear, &params, &edge_in)
            > evaluate_generator(GeneratorKind::EdgeWear, &params, &cavity_in)
    );
    assert!(
        evaluate_generator(GeneratorKind::Dirt, &params, &cavity_in)
            > evaluate_generator(GeneratorKind::Dirt, &params, &edge_in)
    );

    for kind in GeneratorKind::ALL {
        let v = evaluate_generator(kind, &params, &edge_in);
        assert!(v.is_finite() && (0.0..=1.0).contains(&v), "{kind:?} = {v}");
    }
    for proj in ProjectionKind::ALL {
        let s = sample_projection(
            proj,
            [0.2, 0.4, -0.3],
            [0.0, 1.0, 0.0],
            [0.35, 0.65],
            3.0,
            4.0,
            |p| (p[0].sin() * 0.5 + 0.5).clamp(0.0, 1.0),
        );
        assert!(s.is_finite() && (0.0..=1.0).contains(&s));
    }

    // Also verify RNM identity
    let flat = [0.5, 0.5, 1.0];
    let tilted = [0.7, 0.4, 0.9];
    let res = rnm(tilted, flat);
    assert!((res[0] - tilted[0]).abs() < 0.15);
    let _ = BlendMode::parse("NormalMapDetail").unwrap();
}

#[test]
fn smart_masks_24_smart_materials_21_and_new_ir_ops_work_end_to_end() {
    let reg = PresetRegistry::builtin();
    assert_eq!(reg.preset_names().len(), 11);
    assert_eq!(reg.smart_mask_names().len(), 24);
    assert_eq!(reg.smart_material_names().len(), 21);

    let mut mesh = make_sphere(0.25, 10, 6, 1);
    unwrap_lscm_with_policy(&mut mesh, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let maps = bake_mesh_maps(
        &mesh,
        None,
        &MeshMapSettings {
            resolution: 32,
            padding: 4,
            ao_rays: 8,
            thickness_rays: 8,
            ..Default::default()
        },
    )
    .expect("bake base maps");

    for mask_id in reg.smart_mask_names() {
        let def = reg.get_smart_mask(&mask_id).unwrap();
        let vals = evaluate_smart_mask(def, &maps, &mesh);
        assert_eq!(vals.len(), 32 * 32);
        assert!(vals.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }

    for mat_id in reg.smart_material_names() {
        let def = reg.get_smart_material(&mat_id).unwrap();
        let baked = bake_smart_material(def, &reg, &mesh, &maps).expect("bake smart mat");
        let rep = evaluate_material_invariants(&mesh, &baked, None);
        assert!(rep.g11_aux_maps_valid, "G11 failed for {mat_id}");
        assert!(
            rep.pct_unit_normals >= 95.0,
            "G4 unit normals failed for {mat_id}: {}",
            rep.pct_unit_normals
        );
    }

    // Verify new MaterialGraph IR ops (`blend`, `levels`, `wear_mask`) and new AttrKinds
    let ir_json = r#"{
      "version": 1,
      "nodes": {
        "w": { "op": "wear_mask", "kind": "edge_wear", "level": 0.55 },
        "lvl": { "op": "levels", "input": "w", "in_low": 0.1, "in_high": 0.9, "gamma": 1.2 },
        "bn": { "op": "attr", "attr": "bent_normal" },
        "th": { "op": "attr", "attr": "thickness" },
        "col": { "op": "blend", "mode": "overlay", "a": [0.4, 0.5, 0.6], "b": "bn", "factor": 0.5 }
      },
      "outputs": {
        "base_color": "col",
        "roughness": "lvl",
        "metallic": 0.2,
        "height": "lvl",
        "ao": "th"
      }
    }"#;
    let g: MaterialGraph = serde_json::from_str(ir_json).expect("parse new IR ops");
    let cg = CompiledGraph::compile(&g, "test_new_ops").expect("compile new ops");
    let out = cg.evaluate(&SurfaceSample::default());
    assert!(out.base_color.iter().all(|v| v.is_finite()));
    assert!(out.roughness.is_finite() && out.ao.is_finite());
}

#[test]
fn painting_crosses_uv_seams_via_bvh_and_commits_cleanly() {
    // Two triangles sharing the 3D edge (0,0,0)-(0,1,0) but placed on opposite UV islands!
    let mut m = PolyMesh::new();
    let v0 = m.add_vert(Vec3::new(-0.5, 0.0, 0.0));
    let v1 = m.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v2 = m.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let v3 = m.add_vert(Vec3::new(0.5, 0.0, 0.0));
    let mut f0 = Face::new(vec![v0, v1, v2], 1, 1);
    f0.uvs = vec![[0.05, 0.15], [0.25, 0.15], [0.25, 0.45]];
    let mut f1 = Face::new(vec![v1, v3, v2], 1, 1);
    f1.uvs = vec![[0.75, 0.55], [0.95, 0.55], [0.75, 0.85]];
    m.faces.push(f0);
    m.faces.push(f1);

    let mesh_maps = bake_mesh_maps(
        &m,
        None,
        &MeshMapSettings {
            resolution: 64,
            padding: 2,
            ao_rays: 4,
            thickness_rays: 4,
            ..Default::default()
        },
    )
    .unwrap();
    let reg = PresetRegistry::builtin();
    let smart = reg.get_smart_material("steel_painted_worn").unwrap();
    let mut baked = bake_smart_material(smart, &reg, &m, &mesh_maps).unwrap();

    let bvh = MeshBvh::build(&m);
    let gbuf = UvGBuffer::build(&m, None, 64, 64).unwrap();
    let mut canvas = PaintCanvas::from_maps(&baked, Some(&gbuf.covered));
    let stamp = BrushStamp {
        color: [0.02, 0.95, 0.15],
        roughness: Some(0.12),
        metallic: Some(0.95),
        height: Some(0.9),
        radius: 0.25,
        hardness: 0.5,
        opacity: 1.0,
        blend: BlendMode::Normal,
    };

    // Stamp at the shared 3D seam midpoint (0, 0.5, 0)
    rasterize_3d_stamp(
        &mut canvas,
        &m,
        &bvh,
        &gbuf,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::Z,
        &stamp,
    );
    rasterize_uv_stamp(
        &mut canvas,
        [0.18, 0.25],
        &BrushStamp {
            radius: 0.04,
            ..stamp
        },
    );
    commit_paint_onto_maps(&canvas, &mut baked);

    // Check green channel increased on BOTH UV islands near the shared seam
    let px_left = baked.albedo.get((0.22 * 64.0) as u32, (0.30 * 64.0) as u32);
    let px_right = baked.albedo.get((0.78 * 64.0) as u32, (0.68 * 64.0) as u32);
    assert!(
        px_left[1] > 0.70 && px_right[1] > 0.70,
        "3D brush dab must paint across both split UV islands: left={px_left:?}, right={px_right:?}"
    );
    // Painting height=0.9 onto 0.5 baseline must also perturb normals from flat [0.5, 0.5, 1.0]
    let n_edge = baked.normal.get((0.20 * 64.0) as u32, (0.25 * 64.0) as u32);
    assert!(n_edge[2] > 0.5, "committed normal must stay outward +Z");
}

#[test]
fn audit_batch1_fixes_dilation_z_up_position_thin_ir_and_g7_ids_hold() {
    use forma_core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
    use material_core::bake::{bake_material, BakeParams};

    // 1. Pull-push must preserve BFS-dilated gutter texel color without overwriting with coarse background.
    let mut quad = PolyMesh::new();
    let v0 = quad.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let v1 = quad.add_vert(Vec3::new(1.0, 0.0, 0.0));
    let v2 = quad.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let v3 = quad.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let f0 = quad.add_face(vec![v0, v1, v2, v3], 1, None);
    quad.faces[f0].uvs = vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]];
    quad.faces[f0].mat_id = 2;

    let bmaps = bake_mesh_maps(
        &quad,
        None,
        &MeshMapSettings {
            resolution: 32,
            padding: 4,
            ao_rays: 4,
            thickness_rays: 4,
            pull_push_diffusion: true,
            ..Default::default()
        },
    )
    .expect("bake quad maps");
    let id_map = bmaps.id.as_ref().unwrap();
    // 1px outside UV square (x=7, y=16) was filled by BFS dilation with same ID color as interior (x=16, y=16).
    let inner = id_map.get(16, 16);
    let gutter = id_map.get(7, 16);
    assert!(
        (inner[0] - gutter[0]).abs() < 0.04
            && (inner[1] - gutter[1]).abs() < 0.04
            && (inner[2] - gutter[2]).abs() < 0.04,
        "pull-push must preserve BFS-dilated gutter color: inner={inner:?}, gutter={gutter:?}"
    );

    // 2. Z-up Position & ThinAreas generators work as intended (`ground_dirt` peaks at z=0, `dust_top` at z=1).
    let reg = PresetRegistry::builtin();
    let ground_mask = evaluate_smart_mask(reg.get_smart_mask("ground_dirt").unwrap(), &bmaps, &quad);
    let g_pos_bot = evaluate_generator(
        GeneratorKind::Position,
        &WearParams {
            direction: [0.0, 0.0, -1.0],
            level: 0.5,
            softness: 0.2,
            noise_amount: 0.0,
            ..Default::default()
        },
        &WearInputs {
            position: [0.5, 0.5, 0.0],
            ..Default::default()
        },
    );
    let g_pos_top = evaluate_generator(
        GeneratorKind::Position,
        &WearParams {
            direction: [0.0, 0.0, -1.0],
            level: 0.5,
            softness: 0.2,
            noise_amount: 0.0,
            ..Default::default()
        },
        &WearInputs {
            position: [0.5, 0.5, 1.0],
            ..Default::default()
        },
    );
    assert!(g_pos_bot > 0.9 && g_pos_top < 0.1, "bottom={g_pos_bot}, top={g_pos_top}");
    assert!(ground_mask.iter().all(|v| v.is_finite()));

    let thin_val = evaluate_generator(
        GeneratorKind::ThinAreas,
        &WearParams {
            level: 0.6,
            softness: 0.2,
            noise_amount: 0.0,
            ..Default::default()
        },
        &WearInputs {
            thickness: 0.1,
            ..Default::default()
        },
    );
    let thick_val = evaluate_generator(
        GeneratorKind::ThinAreas,
        &WearParams {
            level: 0.6,
            softness: 0.2,
            noise_amount: 0.0,
            ..Default::default()
        },
        &WearInputs {
            thickness: 0.95,
            ..Default::default()
        },
    );
    assert!(thin_val > 0.8 && thick_val < 0.1, "thin={thin_val}, thick={thick_val}");

    // 3. bake_material propagates Thickness & MatId into IR graphs.
    let ir_attr_json = r#"{
      "version": 1,
      "nodes": {
        "th": { "op": "attr", "attr": "thickness" }
      },
      "outputs": {
        "base_color": [0.5, 0.5, 0.5],
        "roughness": "th",
        "metallic": 0.0,
        "height": 0.5,
        "ao": 1.0
      }
    }"#;
    let g_attr: MaterialGraph = serde_json::from_str(ir_attr_json).unwrap();
    let cg_attr = CompiledGraph::compile(&g_attr, "attr_test").unwrap();
    let mut sph = make_sphere(0.25, 12, 8, 1);
    unwrap_lscm_with_policy(&mut sph, 45.0, 0.01, UvPolicy::baseline()).unwrap();
    let sig = compute_surface_signals(&sph, Vec3::Z, &SurfaceSignalBudget::default());
    let baked_ir = bake_material(
        "test",
        &sph,
        &sig,
        &cg_attr,
        &BakeParams {
            texels_per_meter: 64.0,
            min_res: 32,
            max_res: 32,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(baked_ir.orm.pixels.chunks_exact(4).any(|px| px[1] < 240));

    // 4. validate_graph rejects NaN on Blend/Levels/WearMask.
    let bad_blend: MaterialGraph = serde_json::from_value(serde_json::json!({
        "version": 1,
        "nodes": { "b": { "op": "blend", "mode": "overlay", "a": 0.5, "b": 0.5, "factor": 0.5 } },
        "outputs": { "base_color": [0.5, 0.5, 0.5], "roughness": "b", "metallic": 0.0, "height": 0.5, "ao": 1.0 }
    }))
    .unwrap();
    let mut bad_nan = bad_blend;
    if let Some(material_core::ir::NodeOp::Blend { factor, .. }) = bad_nan.nodes.get_mut("b") {
        *factor = f32::NAN;
    }
    assert!(CompiledGraph::compile(&bad_nan, "nan_blend").is_err());

    // 5. G7 check: no domain/anatomy object-noun IDs in built-in presets.
    for forbidden in ["military_paint", "bronze_statue", "brick_mossy", "fingerprints"] {
        assert!(reg.get_smart_material(forbidden).is_none());
        assert!(reg.get_smart_mask(forbidden).is_none());
    }
}
