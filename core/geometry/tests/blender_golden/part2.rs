use super::part1::{golden_uv_area, golden_volume, mesh_fan_volume, mesh_uv_area};
use super::*;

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
