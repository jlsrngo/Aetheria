use super::super::*;
use crate::core::attributes::AttributeStorage;
use crate::core::model::geometry_set::VolumeGrid;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn grid_const(dims: [usize; 3], val: f32) -> VolumeGrid {
    VolumeGrid::new(
        crate::core::math::Vec3::ZERO,
        0.5,
        dims,
        vec![val; dims[0] * dims[1] * dims[2]],
    )
    .unwrap()
}

#[test]
fn bundle_list_and_closure_nodes_evaluate_deterministically() {
    let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
    nodes.insert(
        "box_a".into(),
        GeoNodeKind::Cube {
            sx: 1.0,
            sy: 1.0,
            sz: 1.0,
        },
    );
    nodes.insert(
        "sphere_b".into(),
        GeoNodeKind::UvSphere {
            radius: 0.4,
            u_segs: 8,
            v_segs: 6,
        },
    );
    let mut entries_a = BTreeMap::new();
    entries_a.insert("hero".into(), "box_a".into());
    nodes.insert(
        "bundle_a".into(),
        GeoNodeKind::CombineBundle { entries: entries_a },
    );

    let mut entries_b = BTreeMap::new();
    entries_b.insert("prop".into(), "sphere_b".into());
    nodes.insert(
        "bundle_b".into(),
        GeoNodeKind::CombineBundle { entries: entries_b },
    );

    nodes.insert(
        "joined_bundle".into(),
        GeoNodeKind::JoinBundle {
            bundles: vec!["bundle_a".into(), "bundle_b".into()],
        },
    );
    nodes.insert(
        "sep_hero".into(),
        GeoNodeKind::SeparateBundle {
            bundle: "joined_bundle".into(),
            key: "hero".into(),
        },
    );

    nodes.insert(
        "list".into(),
        GeoNodeKind::CombineList {
            items: vec!["box_a".into(), "sphere_b".into()],
        },
    );
    nodes.insert(
        "item_1".into(),
        GeoNodeKind::GetListItem {
            list: "list".into(),
            index: 1,
        },
    );

    let mut body = BTreeMap::new();
    body.insert(
        "shifted".into(),
        GeoNodeKind::Transform {
            input: "geom".into(),
            translate: [2.0, 0.0, 0.0],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );
    nodes.insert(
        "shift_closure".into(),
        GeoNodeKind::Closure {
            input_param: "geom".into(),
            body_nodes: body,
            output_node: "shifted".into(),
        },
    );
    nodes.insert(
        "eval_closure".into(),
        GeoNodeKind::EvaluateClosure {
            closure: "shift_closure".into(),
            input: "sep_hero".into(),
        },
    );

    let graph = GeometryNodeGraph {
        nodes,
        output_node: "eval_closure".into(),
    };
    let shifted_mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
    let cx = shifted_mesh.verts.iter().map(|v| v.x).sum::<f64>() / shifted_mesh.verts.len() as f64;
    assert!((cx - 2.0).abs() < 1e-6, "closure should translate x by +2, got {cx}");

    let list_item = graph
        .eval_node("item_1", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap();
    assert!(matches!(list_item, GeoValue::Mesh(_)));
}

#[test]
fn volume_grid_17_operators_compute_expected_fields() {
    let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
    nodes.insert(
        "sph".into(),
        GeoNodeKind::SdfSphereVolume {
            center: [0.0, 0.0, 0.0],
            radius: 0.8,
            voxel_size: 0.25,
            padding: 0.5,
        },
    );
    nodes.insert(
        "boxv".into(),
        GeoNodeKind::SdfBoxVolume {
            min: [-0.4, -0.4, -0.4],
            max: [0.6, 0.6, 0.6],
            voxel_size: 0.25,
            padding: 0.5,
        },
    );
    nodes.insert(
        "clipped".into(),
        GeoNodeKind::GridClip {
            volume: "sph".into(),
            min: 0.0,
            max: 0.5,
        },
    );
    nodes.insert(
        "advected".into(),
        GeoNodeKind::GridAdvect {
            volume: "sph".into(),
            velocity: [1.0, 0.0, 0.0],
            dt: 0.5,
        },
    );
    nodes.insert(
        "grad_mag".into(),
        GeoNodeKind::GridGradient {
            volume: "sph".into(),
            axis: "magnitude".into(),
        },
    );
    nodes.insert(
        "curl".into(),
        GeoNodeKind::GridCurl {
            vx: "sph".into(),
            vy: "boxv".into(),
            vz: "sph".into(),
        },
    );
    nodes.insert(
        "div".into(),
        GeoNodeKind::GridDivergence {
            vx: "sph".into(),
            vy: "boxv".into(),
            vz: "sph".into(),
        },
    );
    nodes.insert(
        "lap".into(),
        GeoNodeKind::GridLaplacian { volume: "sph".into() },
    );
    nodes.insert(
        "mean".into(),
        GeoNodeKind::GridMean {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "median".into(),
        GeoNodeKind::GridMedian { volume: "sph".into() },
    );
    nodes.insert(
        "poisson".into(),
        GeoNodeKind::GridPoisson {
            rhs: "sph".into(),
            iterations: 8,
        },
    );
    nodes.insert(
        "pruned".into(),
        GeoNodeKind::GridPrune {
            volume: "sph".into(),
            threshold: 0.2,
        },
    );
    nodes.insert(
        "dilated".into(),
        GeoNodeKind::GridDilate {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "eroded".into(),
        GeoNodeKind::GridErode {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "bool_union".into(),
        GeoNodeKind::GridTopologyBoolean {
            a: "sph".into(),
            b: "boxv".into(),
            op: "union".into(),
        },
    );
    nodes.insert(
        "sampled_adv".into(),
        GeoNodeKind::GridSample {
            volume: "advected".into(),
            position: [0.5, 0.0, 0.0],
        },
    );
    nodes.insert(
        "active_dil".into(),
        GeoNodeKind::GridVoxelInfo {
            volume: "dilated".into(),
        },
    );
    nodes.insert(
        "active_ero".into(),
        GeoNodeKind::GridVoxelInfo {
            volume: "eroded".into(),
        },
    );
    nodes.insert(
        "resampled".into(),
        GeoNodeKind::GridResample {
            volume: "sph".into(),
            voxel_size: 0.5,
        },
    );
    nodes.insert(
        "math_mul".into(),
        GeoNodeKind::GridMath {
            a: "sph".into(),
            b: None,
            op: "mul".into(),
            scalar: 2.0,
        },
    );

    let graph = GeometryNodeGraph {
        nodes,
        output_node: "sph".into(),
    };
    let eval = |id: &str| {
        graph
            .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_or_else(|e| panic!("node {id}: {e}"))
    };

    let GeoValue::Volume(clip) = eval("clipped") else { unreachable!() };
    assert!(clip.density.iter().all(|&v| v <= 0.5 + 1e-6));

    let GeoValue::Float(adv_center) = eval("sampled_adv") else { unreachable!() };
    assert!(adv_center > 0.7, "advected sphere center should have high density at x=0.5, got {adv_center}");

    let GeoValue::Float(n_dil) = eval("active_dil") else { unreachable!() };
    let GeoValue::Float(n_ero) = eval("active_ero") else { unreachable!() };
    assert!(n_dil > n_ero, "dilated active voxels ({n_dil}) must exceed eroded ({n_ero})");

    for id in [
        "grad_mag",
        "curl",
        "div",
        "lap",
        "mean",
        "median",
        "poisson",
        "pruned",
        "bool_union",
        "resampled",
        "math_mul",
    ] {
        match eval(id) {
            GeoValue::Volume(v) => assert!(v.density.iter().all(|x| x.is_finite())),
            other => panic!("expected Volume for {id}, got {:?}", std::mem::discriminant(&other)),
        }
    }
    let _ = grid_const([2, 2, 2], 1.0);
}

#[test]
fn simulation_zone_bake_and_import_nodes_work() {
    let mut step_nodes = BTreeMap::new();
    step_nodes.insert(
        "move_step".into(),
        GeoNodeKind::Transform {
            input: "state".into(),
            translate: [1.0, 0.0, 0.0],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );

    let mut nodes = BTreeMap::new();
    nodes.insert(
        "init".into(),
        GeoNodeKind::Cube {
            sx: 1.0,
            sy: 1.0,
            sz: 1.0,
        },
    );
    nodes.insert(
        "sim".into(),
        GeoNodeKind::SimulationZone {
            initial: "init".into(),
            step_nodes,
            state_param: "state".into(),
            step_output: "move_step".into(),
            steps: 4,
            dt: 1.0 / 24.0,
            skip_frames: 0,
        },
    );
    nodes.insert(
        "baked".into(),
        GeoNodeKind::BakeGeometry {
            input: "sim".into(),
            bake_id: "cache_v1".into(),
        },
    );
    let graph = GeometryNodeGraph {
        nodes,
        output_node: "baked".into(),
    };
    let val = graph
        .eval_node("baked", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap();
    match val {
        GeoValue::Attributed { mesh, attributes } => {
            let cx = mesh.verts.iter().map(|v| v.x).sum::<f64>() / mesh.verts.len() as f64;
            assert!((cx - 4.0).abs() < 1e-6, "4 steps of +1 X shift should yield cx=4.0, got {cx}");
            assert!(matches!(
                attributes.get("bake_hash").unwrap().storage,
                AttributeStorage::Float(_)
            ));
        }
        _ => panic!("expected Attributed mesh from BakeGeometry"),
    }

    // Temp import files
    let tmp = std::env::temp_dir().join(format!("aetheria_geonode_imports_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    let obj_p = tmp.join("tri.obj");
    std::fs::write(&obj_p, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let stl_p = tmp.join("tri.stl");
    std::fs::write(
        &stl_p,
        "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
    )
    .unwrap();
    let csv_p = tmp.join("pts.csv");
    std::fs::write(&csv_p, "x,y,z\n0.0,1.0,2.0\n3.0,4.0,5.0\n").unwrap();
    let txt_p = tmp.join("notes.txt");
    std::fs::write(&txt_p, "alpha\nbeta\ngamma\n").unwrap();
    let ply_p = tmp.join("tri.ply");
    std::fs::write(
        &ply_p,
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    )
    .unwrap();

    let mut imp_nodes = BTreeMap::new();
    imp_nodes.insert("obj".into(), GeoNodeKind::ImportObj { path: obj_p.to_string_lossy().into() });
    imp_nodes.insert("stl".into(), GeoNodeKind::ImportStl { path: stl_p.to_string_lossy().into() });
    imp_nodes.insert("csv".into(), GeoNodeKind::ImportCsv { path: csv_p.to_string_lossy().into() });
    imp_nodes.insert("txt".into(), GeoNodeKind::ImportText { path: txt_p.to_string_lossy().into() });
    imp_nodes.insert("ply".into(), GeoNodeKind::ImportPly { path: ply_p.to_string_lossy().into() });
    let imp_graph = GeometryNodeGraph {
        nodes: imp_nodes,
        output_node: "obj".into(),
    };
    let eval_imp = |id: &str| {
        imp_graph
            .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
    };
    assert!(matches!(eval_imp("obj"), GeoValue::Mesh(ref m) if m.faces.len() == 1));
    assert!(matches!(eval_imp("stl"), GeoValue::Mesh(ref m) if m.faces.len() == 1));
    assert!(matches!(eval_imp("ply"), GeoValue::Mesh(ref m) if m.faces.len() == 1 && m.verts.len() == 3));
    assert!(matches!(eval_imp("csv"), GeoValue::Points(ref pts) if pts.len() == 2));
    match eval_imp("txt") {
        GeoValue::Bundle(b) => {
            assert!(matches!(b.get("line_count"), Some(GeoValue::Float(n)) if (*n - 3.0).abs() < 1e-9));
        }
        _ => panic!("expected Bundle from ImportText"),
    }

    let _ = std::fs::remove_dir_all(&tmp);
    let _ = PolyMesh::new();
}

#[test]
fn geonode_sparse_volume_vdb_spz_and_xpbd_parity() {
    use crate::core::math::Vec3;
    use crate::core::model::geometry_set::SparseVolumeGrid;
    use crate::nodes::io_formats::{encode_vdb_sparse, parse_spz_bytes, parse_vdb_bytes};

    // 1. SparseVolumeGrid brick allocation + trilinear sample + roundtrip
    let mut sparse = SparseVolumeGrid::new(Vec3::ZERO, 0.25, 0.0).unwrap();
    sparse.set_voxel(1, 2, 1, 1.0).unwrap();
    sparse.set_voxel(12, 12, 12, 0.75).unwrap();
    assert_eq!(sparse.brick_count(), 2);
    assert_eq!(sparse.active_voxel_count(), 2);
    let vdb_bytes = encode_vdb_sparse(&sparse);
    let parsed_vdb = parse_vdb_bytes(&vdb_bytes).unwrap();
    assert_eq!(parsed_vdb.brick_count(), 2);
    assert!((parsed_vdb.get_voxel(12, 12, 12) - 0.75).abs() < 1e-6);

    // Audit B1: a real OpenVDB file (starts with the u32 format version, no
    // custom magic) must be rejected with an explicit "not supported" error,
    // never silently misparsed as the Aetheria custom container.
    let mut fake_openvdb = 224u32.to_le_bytes().to_vec(); // real .vdb header version
    fake_openvdb.extend_from_slice(&[0u8; 64]);
    let err = parse_vdb_bytes(&fake_openvdb).unwrap_err();
    assert!(err.contains("OpenVDB") && err.contains("not supported"), "B1 honest error: {err}");

    // 2. SPZ NGSP v2 wrapped in RFC 1952 gzip + stored DEFLATE block
    let mut spz_raw = Vec::new();
    spz_raw.extend_from_slice(&0x5053_474Eu32.to_le_bytes()); // NGSP
    spz_raw.extend_from_slice(&2u32.to_le_bytes()); // v2
    spz_raw.extend_from_slice(&1u32.to_le_bytes()); // 1 point
    spz_raw.extend_from_slice(&[0, 12, 0, 0]); // sh_degree=0, fractional_bits=12 (scale=1/4096)
    let enc_i24 = |v: i32| -> [u8; 3] {
        [(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8]
    };
    spz_raw.extend_from_slice(&enc_i24(4096)); // x = 1.0
    spz_raw.extend_from_slice(&enc_i24(-2048)); // y = -0.5
    spz_raw.extend_from_slice(&enc_i24(8192)); // z = 2.0
    // B2: full v2 sections after positions (alpha, DC colors, log scales,
    // first-three rotation) — the parser now requires and decodes all of them.
    spz_raw.push(255); // alpha byte -> opacity 1.0
    spz_raw.extend_from_slice(&[128, 128, 128]); // DC bytes -> display ~0.5+0.2821*(128/255-0.5)/0.15
    spz_raw.extend_from_slice(&[160, 160, 160]); // log scales: 160/16-10 = 0 -> linear 1.0
    spz_raw.extend_from_slice(&[128, 128, 128]); // v2 rotation xyz ~0.00392 each, w ~ 1

    let mut gzip_spz = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3];
    // Stored DEFLATE block: BFINAL=1, BTYPE=00 => 0x01, LEN, NLEN
    let len = spz_raw.len() as u16;
    gzip_spz.push(0x01);
    gzip_spz.extend_from_slice(&len.to_le_bytes());
    gzip_spz.extend_from_slice(&(!len).to_le_bytes());
    gzip_spz.extend_from_slice(&spz_raw);
    gzip_spz.extend_from_slice(&[0u8; 8]); // trailer (CRC32 + ISIZE)
    let pts = parse_spz_bytes(&gzip_spz).unwrap();
    assert_eq!(pts.len(), 1);
    // RUB (1.0, -0.5, 2.0) -> Blender RFU (1.0, -2.0, -0.5)
    assert!((pts[0].pos - Vec3::new(1.0, -2.0, -0.5)).len() < 1e-6);
    // B2: full Gaussian decode (opacity / DC color / linear scale / quaternion).
    let g = crate::nodes::io_formats::parse_spz_gaussians(&gzip_spz).unwrap();
    assert_eq!(g.opacity, vec![1.0]);
    assert!((g.color_dc[0][0] - 0.503_68).abs() < 1e-3, "DC color: {:?}", g.color_dc[0]);
    assert!(g.scales[0].iter().all(|&s| (s - 1.0).abs() < 1e-6), "scales: {:?}", g.scales[0]);
    let q = g.rotations[0];
    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        (qlen - 1.0).abs() < 1e-6 && (q[0] - s).abs() < 0.02 && (q[3] - s).abs() < 0.02,
        "v2 first-three quat (RUB->RFU Rx(+pi/2)): {q:?}"
    );
    assert!(g.sh_raw.is_empty() && g.sh_degree == 0);

    // 3. Graph evaluation: ImportVdb -> VolumeToMesh, ToSparseVolume -> ToDenseVolume, ImportSpz, XpbdSolver
    let tmp = std::env::temp_dir().join(format!("aetheria_vdb_spz_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let vdb_path = tmp.join("smoke.vdb");
    let spz_path = tmp.join("cloud.spz");
    std::fs::write(&vdb_path, &vdb_bytes).unwrap();
    std::fs::write(&spz_path, &gzip_spz).unwrap();

    let mut nodes = BTreeMap::new();
    nodes.insert(
        "sph".into(),
        GeoNodeKind::SdfSphereVolume {
            center: [0.0, 0.0, 0.0],
            radius: 0.4,
            voxel_size: 0.1,
            padding: 0.2,
        },
    );
    nodes.insert(
        "to_sparse".into(),
        GeoNodeKind::ToSparseVolume {
            volume: "sph".into(),
            tolerance: 1e-4,
        },
    );
    nodes.insert(
        "to_dense".into(),
        GeoNodeKind::ToDenseVolume {
            volume: "to_sparse".into(),
        },
    );
    nodes.insert(
        "vdb".into(),
        GeoNodeKind::ImportVdb {
            path: vdb_path.to_string_lossy().into(),
        },
    );
    nodes.insert(
        "spz".into(),
        GeoNodeKind::ImportSpz {
            path: spz_path.to_string_lossy().into(),
        },
    );
    nodes.insert(
        "sheet".into(),
        GeoNodeKind::Grid {
            size_x: 1.0,
            size_y: 1.0,
            verts_x: 5,
            verts_y: 5,
            thickness: 0.04,
        },
    );
    nodes.insert(
        "xpbd".into(),
        GeoNodeKind::XpbdSolver {
            mesh: "sheet".into(),
            steps: 10,
            dt: 1.0 / 60.0,
            gravity: [0.0, 0.0, -9.81],
            stiffness: 0.9,
            damping: 0.02,
            pin_top: false,
            floor_z: Some(-0.2),
            iterations: 4,
            pinned_indices: vec![],
            bend_stiffness: 0.0,
            friction: 0.0,
            constraint_coloring: false,
            collider: None,
        },
    );
    let g = GeometryNodeGraph {
        nodes,
        output_node: "xpbd".into(),
    };
    let eval = |id: &str| {
        g.eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
    };
    assert!(matches!(eval("to_sparse"), GeoValue::SparseVolume(ref sg) if sg.active_voxel_count() > 0));
    assert!(matches!(eval("to_dense"), GeoValue::Volume(ref vg) if !vg.density.is_empty()));
    assert!(matches!(eval("vdb"), GeoValue::SparseVolume(ref sg) if sg.brick_count() == 2));
    assert!(matches!(eval("spz"), GeoValue::Points(ref p) if p.len() == 1));
    match eval("xpbd") {
        GeoValue::Mesh(m) => {
            let min_z = m.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            let max_z = m.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
            assert!(max_z < -1e-4, "gravity should move free cloth vertices down, max_z={max_z}");
            assert!(min_z >= -0.2 - 1e-9, "floor_z clamp must hold, min_z={min_z}");
        }
        _ => panic!("expected Mesh from XpbdSolver"),
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
