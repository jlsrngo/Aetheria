use super::*;

fn write_fbx_node<F: FnOnce(&mut Vec<u8>)>(
    buf: &mut Vec<u8>,
    name: &str,
    props: &[(&str, &[u8])],
    children: Option<F>,
) {
    let header_pos = buf.len();
    buf.extend_from_slice(&[0u8; 13]);
    buf[header_pos + 12] = name.len() as u8;
    buf.extend_from_slice(name.as_bytes());
    let prop_start = buf.len();
    for (ty, payload) in props {
        buf.push(ty.as_bytes()[0]);
        buf.extend_from_slice(payload);
    }
    let prop_len = (buf.len() - prop_start) as u32;
    if let Some(f) = children {
        f(buf);
        buf.extend_from_slice(&[0u8; 13]);
    }
    let end_off = buf.len() as u32;
    buf[header_pos..header_pos + 4].copy_from_slice(&end_off.to_le_bytes());
    buf[header_pos + 4..header_pos + 8].copy_from_slice(&(props.len() as u32).to_le_bytes());
    buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_len.to_le_bytes());
}

fn fbx_arr_header(cnt: usize, raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(cnt as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(raw);
    out
}

#[test]
fn fbx_ascii_and_binary_importers_preserve_topology_and_uvs() {
    let ascii = br#"; FBX 7.4.0 project file
Objects:  {
Geometry: 1001, "Geometry::Quad", "Mesh" {
    Vertices: *12 { a: 0,0,0, 2,0,0, 2,2,0, 0,2,0 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    LayerElementUV: 0 {
        MappingInformationType: "ByPolygonVertex"
        UV: *8 { a: 0,0, 1,0, 1,1, 0,1 }
        UVIndex: *4 { a: 0,1,2,3 }
    }
}
}
"#;
    let m_ascii = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
    assert_eq!(m_ascii.faces.len(), 1);
    assert_eq!(m_ascii.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);

    let mut verts_raw = Vec::new();
    for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
        verts_raw.extend_from_slice(&f.to_le_bytes());
    }
    let mut idx_raw = Vec::new();
    for i in [0i32, 1, 2, -4] {
        idx_raw.extend_from_slice(&i.to_le_bytes());
    }
    let v_arr = fbx_arr_header(12, &verts_raw);
    let i_arr = fbx_arr_header(4, &idx_raw);
    let mut s_prop = Vec::new();
    s_prop.extend_from_slice(&4u32.to_le_bytes());
    s_prop.extend_from_slice(b"Mesh");

    let mut bin = Vec::new();
    bin.extend_from_slice(FBX_BINARY_MAGIC);
    bin.extend_from_slice(&[0x1A, 0x00]);
    bin.extend_from_slice(&7400u32.to_le_bytes());
    write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
        write_fbx_node(
            b,
            "Geometry",
            &[("L", &42i64.to_le_bytes()), ("S", &s_prop)],
            Some(|gb: &mut Vec<u8>| {
                let none_f: Option<fn(&mut Vec<u8>)> = None;
                write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
            }),
        );
    }));
    bin.extend_from_slice(&[0u8; 13]);

    let m_bin = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
    assert_eq!(m_bin.verts.len(), 4);
    assert_eq!(m_bin.faces.len(), 1);
}

#[test]
fn fbx_ascii_nonfinite_normal_errors() {
    let ascii = br#"; FBX 7.4.0 project file
Objects:  {
Geometry: 1001, "Geometry::Quad", "Mesh" {
    Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    LayerElementNormal: 0 {
        MappingInformationType: "ByVertice"
        Normals: *12 { a: nan,0,0, 0,0,1, 0,0,1, 0,0,1 }
    }
}
}
"#;
    assert!(read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).is_err());
}

fn s_payload(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    out
}

fn assert_quad_at(m: &PolyMesh, expected: [[f64; 3]; 4]) {
    assert_eq!(m.faces.len(), 1);
    assert_eq!(m.verts.len(), 4);
    for e in expected {
        assert!(
            m.verts
                .iter()
                .any(|v| (v.x - e[0]).abs() < 1e-9 && (v.y - e[1]).abs() < 1e-9 && (v.z - e[2]).abs() < 1e-9),
            "missing transformed vertex {e:?} in {:?}",
            m.verts
        );
    }
}

#[test]
fn fbx_binary_model_trs_transforms_geometry() {
    let expected = [
        [10.0, 20.0, 30.0],
        [10.0, 22.0, 30.0],
        [9.0, 22.0, 30.0],
        [9.0, 20.0, 30.0],
    ];
    let mut verts_raw = Vec::new();
    for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
        verts_raw.extend_from_slice(&f.to_le_bytes());
    }
    let mut idx_raw = Vec::new();
    for i in [0i32, 1, 2, -4] {
        idx_raw.extend_from_slice(&i.to_le_bytes());
    }
    let v_arr = fbx_arr_header(12, &verts_raw);
    let i_arr = fbx_arr_header(4, &idx_raw);
    let s_mesh = s_payload("Mesh");
    let d = |v: f64| v.to_le_bytes();
    let p_trans = s_payload("Lcl Translation");
    let p_rot = s_payload("Lcl Rotation");
    let p_scale = s_payload("Lcl Scaling");
    let s_a = s_payload("A");
    let s_empty = s_payload("");

    let mut bin = Vec::new();
    bin.extend_from_slice(FBX_BINARY_MAGIC);
    bin.extend_from_slice(&[0x1A, 0x00]);
    bin.extend_from_slice(&7400u32.to_le_bytes());
    write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
        write_fbx_node(
            b,
            "Geometry",
            &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
            Some(|gb: &mut Vec<u8>| {
                let none_f: Option<fn(&mut Vec<u8>)> = None;
                write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
            }),
        );
        write_fbx_node(
            b,
            "Model",
            &[("L", &7i64.to_le_bytes()), ("S", &s_mesh)],
            Some(|mb: &mut Vec<u8>| {
                write_fbx_node(mb, "Properties70", &[], Some(|pb: &mut Vec<u8>| {
                    let none_f: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(
                        pb,
                        "P",
                        &[
                            ("S", &p_trans),
                            ("S", &p_trans),
                            ("S", &s_empty),
                            ("S", &s_a),
                            ("D", &d(10.0)),
                            ("D", &d(20.0)),
                            ("D", &d(30.0)),
                        ],
                        none_f,
                    );
                    write_fbx_node(
                        pb,
                        "P",
                        &[
                            ("S", &p_rot),
                            ("S", &p_rot),
                            ("S", &s_empty),
                            ("S", &s_a),
                            ("D", &d(0.0)),
                            ("D", &d(0.0)),
                            ("D", &d(90.0)),
                        ],
                        none_f,
                    );
                    write_fbx_node(
                        pb,
                        "P",
                        &[
                            ("S", &p_scale),
                            ("S", &p_scale),
                            ("S", &s_empty),
                            ("S", &s_a),
                            ("D", &d(2.0)),
                            ("D", &d(1.0)),
                            ("D", &d(1.0)),
                        ],
                        none_f,
                    );
                }));
            }),
        );
    }));
    let s_oo = s_payload("OO");
    write_fbx_node(
        &mut bin,
        "Connections",
        &[],
        Some(|cb: &mut Vec<u8>| {
            let none_f: Option<fn(&mut Vec<u8>)> = None;
            write_fbx_node(
                cb,
                "C",
                &[("S", &s_oo), ("L", &42i64.to_le_bytes()), ("L", &7i64.to_le_bytes())],
                none_f,
            );
        }),
    );
    bin.extend_from_slice(&[0u8; 13]);

    let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
    assert_quad_at(&m, expected);
}

#[test]
fn fbx_ascii_declared_yup_axes_convert_to_zup() {
    let ascii = br#"; FBX 7.4.0 project file
GlobalSettings:  {
Properties70:  {
    P: "UpAxis", "int", "Integer", "", 1
    P: "UpAxisSign", "int", "Integer", "", 1
    P: "FrontAxis", "int", "Integer", "", 2
    P: "FrontAxisSign", "int", "Integer", "", -1
    P: "CoordAxis", "int", "Integer", "", 0
    P: "CoordAxisSign", "int", "Integer", "", 1
}
}
Objects:  {
Geometry: 1001, "Geometry::Quad", "Mesh" {
    Vertices: *12 { a: 0,2,0, 2,2,0, 2,2,1, 0,2,1 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
}
Model: 2002, "Model::Quad", "Mesh" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 0, 0, 0
        P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
        P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
    }
}
}
"#;
    let m = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
    let bb = m.aabb();
    let size = bb.size();
    assert!(
        (size.x - 2.0).abs() < 1e-9 && (size.y - 1.0).abs() < 1e-9 && size.z.abs() < 1e-9,
        "F1: Y-up quad must convert to Z-up plane, aabb size {size:?}"
    );
    assert!(
        m.verts.iter().all(|v| (v.z - 2.0).abs() < 1e-9),
        "F1: all verts must sit at engine z=2, got {:?}",
        m.verts
    );
}

#[test]
fn fbx_ascii_model_trs_transforms_geometry() {
    let ascii = br#"; FBX 7.4.0 project file
Objects:  {
Geometry: 1001, "Geometry::Quad", "Mesh" {
    Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
}
Model: 2002, "Model::Quad", "Mesh" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 10, 20, 30
        P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 90
        P: "Lcl Scaling", "Lcl Scaling", "", "A", 2, 1, 1
    }
}
}
"#;
    let m = read_fbx_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
    assert_quad_at(
        &m,
        [
            [10.0, 20.0, 30.0],
            [10.0, 22.0, 30.0],
            [9.0, 22.0, 30.0],
            [9.0, 20.0, 30.0],
        ],
    );
}

#[test]
fn fbx_binary_normals_are_stored_per_vertex() {
    let mut verts_raw = Vec::new();
    for f in [0.0f64, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
        verts_raw.extend_from_slice(&f.to_le_bytes());
    }
    let mut idx_raw = Vec::new();
    for i in [0i32, 1, 2, -4] {
        idx_raw.extend_from_slice(&i.to_le_bytes());
    }
    let mut normals_raw = Vec::new();
    for _ in 0..4 {
        for f in [0.0f64, 0.0, 2.0] {
            normals_raw.extend_from_slice(&f.to_le_bytes());
        }
    }
    let v_arr = fbx_arr_header(12, &verts_raw);
    let i_arr = fbx_arr_header(4, &idx_raw);
    let n_arr = fbx_arr_header(12, &normals_raw);
    let s_mesh = s_payload("Mesh");
    let s_byvert = s_payload("ByVertice");

    let mut bin = Vec::new();
    bin.extend_from_slice(FBX_BINARY_MAGIC);
    bin.extend_from_slice(&[0x1A, 0x00]);
    bin.extend_from_slice(&7400u32.to_le_bytes());
    write_fbx_node(&mut bin, "Objects", &[], Some(|b: &mut Vec<u8>| {
        write_fbx_node(
            b,
            "Geometry",
            &[("L", &42i64.to_le_bytes()), ("S", &s_mesh)],
            Some(|gb: &mut Vec<u8>| {
                let none_f: Option<fn(&mut Vec<u8>)> = None;
                write_fbx_node(gb, "Vertices", &[("d", &v_arr)], none_f);
                write_fbx_node(gb, "PolygonVertexIndex", &[("i", &i_arr)], none_f);
                write_fbx_node(gb, "LayerElementNormal", &[], Some(|nb: &mut Vec<u8>| {
                    let none_f2: Option<fn(&mut Vec<u8>)> = None;
                    write_fbx_node(nb, "MappingInformationType", &[("S", &s_byvert)], none_f2);
                    write_fbx_node(nb, "Normals", &[("d", &n_arr)], none_f2);
                }));
            }),
        );
    }));
    bin.extend_from_slice(&[0u8; 13]);

    let m = read_fbx_bytes_with_limits(&bin, 1024 * 1024, 1000).unwrap();
    assert_eq!(m.verts.len(), 4);
    assert_eq!(m.vertex_normals.len(), m.verts.len());
    assert!(
        m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
        "stored unit +z normals expected: {:?}",
        m.vertex_normals
    );
    assert_eq!(m.faces.len(), 1);
    assert!(
        m.faces[0]
            .corner_normals
            .iter()
            .all(|n| (n.len() - 1.0).abs() < 1e-12 && n.z > 0.999),
        "per-corner +z normals expected: {:?}",
        m.faces[0].corner_normals
    );
    assert_eq!(m.faces[0].corner_normals.len(), m.faces[0].verts.len());
}

#[test]
fn fbx_ascii_writer_roundtrips_through_own_reader() {
    let m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let bytes = write_fbx_ascii_bytes(&m).unwrap();
    let back = read_fbx_bytes_with_limits(&bytes, 1024 * 1024, 10000).unwrap();
    assert_eq!(back.faces.len(), m.faces.len());
    assert!(
        (back.signed_volume() - m.signed_volume()).abs() < 1e-6,
        "roundtrip volume {} vs {}",
        back.signed_volume(),
        m.signed_volume()
    );
    assert_eq!(back.vertex_normals.len(), back.verts.len(), "writer normals must be stored on reimport");
}

#[test]
fn fbx_blender_rigged_fixture_recovers_bones_weights_and_curves() {
    let bytes = include_bytes!("test_fixtures/blender_rigged.fbx");
    let rig = read_fbx_rigged_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
    assert_eq!(rig.mesh.faces.len(), 1);
    assert_eq!(rig.mesh.verts.len(), 4);

    let bone = |name: &str| {
        rig.bones
            .iter()
            .find(|b| b.name == name)
            .unwrap_or_else(|| panic!("bone {name} missing from {:?}", rig.bones))
    };
    let root = bone("Root");
    let tip = bone("Tip");
    assert_eq!(tip.parent_id, Some(root.id));
    assert_eq!(root.parent_id, None);
    assert!(root.bind_world.is_some() && tip.bind_world.is_some());
    assert_eq!(bone("Tip_end").parent_id, Some(tip.id));

    let weight_of = |vertex: usize, bone_id: i64| {
        rig.skin_weights
            .iter()
            .find(|w| w.vertex == vertex && w.bone_id == bone_id)
            .map(|w| w.weight)
    };
    assert_eq!(weight_of(0, root.id), Some(1.0));
    assert_eq!(weight_of(3, root.id), Some(1.0));
    assert_eq!(weight_of(1, tip.id), Some(1.0));
    assert_eq!(weight_of(2, tip.id), Some(1.0));
    assert_eq!(rig.skin_weights.len(), 4);

    let curve = rig
        .animations
        .iter()
        .find(|c| {
            c.target_id == tip.id && c.property == "Lcl Rotation" && c.channel == "d|Z"
        })
        .expect("Tip rotation Z curve missing");
    assert_eq!(curve.times_sec.len(), 10);
    assert_eq!(curve.values.len(), 10);
    assert!((curve.times_sec[0] - 1.0 / 24.0).abs() < 1e-9);
    assert!((curve.times_sec[9] - 10.0 / 24.0).abs() < 1e-9);
    assert!(curve.values[0].abs() < 1e-6);
    assert!((curve.values[9] - 45.0).abs() < 1e-4, "values: {:?}", curve.values);

    let mesh = read_fbx_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
    assert_eq!(mesh.faces.len(), 1);
}

#[test]
fn fbx_ascii_rigged_scene_recovers_bones_weights_and_curves() {
    let ascii = br#"; FBX 7.4.0 project file
Objects:  {
Geometry: 1001, "Geometry::Quad", "Mesh" {
    Vertices: *12 { a: 0,0,0, 2,0,0, 2,1,0, 0,1,0 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
}
Model: 2001, "Model::Root", "LimbNode" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 0, 0, 0
        P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
        P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
    }
}
Model: 2002, "Model::Tip", "LimbNode" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 0, 1, 0
        P: "Lcl Rotation", "Lcl Rotation", "", "A", 0, 0, 0
        P: "Lcl Scaling", "Lcl Scaling", "", "A", 1, 1, 1
    }
}
Pose: 3001, "Pose::Bind", "BindPose" {
    PoseNode:  {
        Node: 2001
        Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1 }
    }
    PoseNode:  {
        Node: 2002
        Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,5, 0,0,0,1 }
    }
}
Deformer: 4001, "Deformer::Skin", "Skin" {
}
Deformer: 4002, "Deformer::RootSub", "Cluster" {
    Indexes: *2 { a: 0,3 }
    Weights: *2 { a: 1,1 }
}
Deformer: 4003, "Deformer::TipSub", "Cluster" {
    Indexes: *2 { a: 1,2 }
    Weights: *2 { a: 0.25,0.75 }
}
AnimationCurveNode: 5001, "AnimCurveNode::R", "" {
    Properties70:  {
        P: "d|X", "Number", "", "A", 0
        P: "d|Z", "Number", "", "A", 0
    }
}
AnimationCurve: 6001, "AnimCurve::", "" {
    KeyTime: *2 { a: 0,46186158000 }
    KeyValueFloat: *2 { a: 0,90 }
}
}
Connections:  {
C: "OO", 4001, 1001
C: "OO", 4002, 4001
C: "OO", 2001, 4002
C: "OO", 4003, 4001
C: "OO", 2002, 4003
C: "OO", 2002, 2001
C: "OP", 6001, 5001, "d|Z"
C: "OP", 5001, 2002, "Lcl Rotation"
}
"#;
    let rig = read_fbx_rigged_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
    assert_eq!(rig.mesh.faces.len(), 1);
    assert_eq!(rig.mesh.verts.len(), 4);
    let root = rig.bones.iter().find(|b| b.name == "Root").unwrap();
    let tip = rig.bones.iter().find(|b| b.name == "Tip").unwrap();
    assert_eq!(tip.parent_id, Some(root.id));
    assert_eq!(root.parent_id, None);
    assert!(root.bind_world.is_some_and(|m| m[15] == 1.0));
    assert!(tip.bind_world.is_some_and(|m| m[11] == 5.0));
    assert_eq!(rig.skin_weights.len(), 4);
    let w = |bone_id: i64, vertex: usize| {
        rig.skin_weights
            .iter()
            .find(|s| s.bone_id == bone_id && s.vertex == vertex)
            .map(|s| s.weight)
    };
    assert_eq!(w(root.id, 0), Some(1.0));
    assert_eq!(w(tip.id, 1), Some(0.25));
    assert_eq!(w(tip.id, 2), Some(0.75));
    assert_eq!(rig.animations.len(), 1);
    let curve = &rig.animations[0];
    assert_eq!(curve.target_id, tip.id);
    assert_eq!(curve.property, "Lcl Rotation");
    assert_eq!(curve.channel, "d|Z");
    assert_eq!(curve.times_sec, vec![0.0, 1.0]);
    assert_eq!(curve.values, vec![0.0, 90.0]);
}

#[test]
fn fbx_deeply_nested_nodes_error_instead_of_stack_overflow() {
    fn nested_bytes(depth: usize) -> Vec<u8> {
        let mut sizes = vec![27usize; depth];
        for i in (0..depth - 1).rev() {
            sizes[i] = 14 + sizes[i + 1] + 13;
        }
        let mut starts = Vec::with_capacity(depth);
        let mut p = 27usize;
        for i in 0..depth {
            starts.push(p);
            p += 14;
            let _ = sizes[i];
        }
        let mut buf = Vec::new();
        buf.extend_from_slice(FBX_BINARY_MAGIC);
        buf.extend_from_slice(&[0x1A, 0x00]);
        buf.extend_from_slice(&7400u32.to_le_bytes());
        for i in 0..depth {
            let end = starts[i] + sizes[i];
            buf.extend_from_slice(&(end as u32).to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.push(1u8);
            buf.push(b'N');
        }
        for _ in 0..=depth {
            buf.extend_from_slice(&[0u8; 13]);
        }
        buf
    }
    let bytes = nested_bytes(300);
    let err = read_fbx_bytes_with_limits(&bytes, 1024 * 1024, 1000).unwrap_err();
    assert!(err.contains("depth"), "got: {err}");
}

#[test]
fn zlib_limited_rejects_expansion_beyond_cap() {
    fn zlib_stored(payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78u8, 0x01];
        let mut chunks = payload.chunks(65_535).peekable();
        while let Some(c) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(if last { 1 } else { 0 });
            let len = c.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(c);
        }
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }
    let payload = vec![0u8; 100_000];
    let stream = zlib_stored(&payload);
    assert!(crate::nodes::io_formats::inflate_zlib_limited(&stream, 1024).is_err());
    let ok = crate::nodes::io_formats::inflate_zlib_limited(&stream, 200_000).expect("under cap");
    assert_eq!(ok.len(), 100_000);
}

#[test]
fn f6_f20_f22_f25_fbx_roundtrips_split_normals_multi_uv_colors_materials_and_units() {
    let mut m = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
    m.materials.push(Material {
        name: "Gold".into(),
        color: [0.9, 0.7, 0.2, 1.0],
        metallic: 0.9,
        roughness: 0.2,
        ..Material::default()
    });
    m.materials.push(Material {
        name: "Slate".into(),
        color: [0.2, 0.3, 0.4, 1.0],
        metallic: 0.1,
        roughness: 0.8,
        ..Material::default()
    });
    m.faces[0].mat_id = 0;
    m.faces[1].mat_id = 1;
    let n0 = Vec3::new(0.0, 0.0, -1.0);
    let n_tilted = Vec3::new(0.6, 0.0, -0.8).normalized();
    m.faces[0].corner_normals = vec![n0, n_tilted, n0, n0];

    let lm_uvs: Vec<Vec<[f32; 2]>> = m
        .faces
        .iter()
        .map(|f| vec![[0.25, 0.75]; f.verts.len()])
        .collect();
    let base_uvs: Vec<Vec<[f32; 2]>> = m.faces.iter().map(|f| f.uvs.clone()).collect();
    m.uv_layers.insert("UVMap".into(), base_uvs);
    m.uv_layers.insert("LightMap".into(), lm_uvs);
    m.active_uv_layer = Some("UVMap".into());

    let cols: Vec<Vec<[f32; 4]>> = m
        .faces
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            let r = if fi == 0 { 0.8 } else { 0.2 };
            vec![[r, 0.4, 0.6, 1.0]; f.verts.len()]
        })
        .collect();
    m.color_layers.insert("Col".into(), cols);
    m.active_color_layer = Some("Col".into());
    m.faces[0].colors = vec![[0.8, 0.4, 0.6, 1.0]; m.faces[0].verts.len()];

    let bytes = write_fbx_ascii_bytes_with_unit(&m, Unit::Centimeter).unwrap();
    let back = read_fbx_bytes_with_limits(&bytes, 2 * 1024 * 1024, 10_000).unwrap();

    let bb = back.aabb();
    let sz = bb.size();
    assert!((sz.x - 0.02).abs() < 1e-6, "expected 0.02m size, got {sz:?}");
    assert!(back.uv_layers.contains_key("UVMap"), "missing UVMap: {:?}", back.uv_layers.keys());
    assert!(back.uv_layers.contains_key("LightMap"), "missing LightMap: {:?}", back.uv_layers.keys());
    assert!((back.uv_layers["LightMap"][0][0][0] - 0.25).abs() < 1e-5);
    assert!(back.color_layers.contains_key("Col"));
    assert!((back.color_layers["Col"][0][0][0] - 0.8).abs() < 1e-5);
    assert_eq!(back.materials.len(), 2);
    assert_eq!(back.materials[0].name, "Gold");
    assert!((back.materials[0].metallic - 0.9).abs() < 1e-5);
    assert_eq!(back.faces[0].corner_normals.len(), 4);
    assert!(
        (back.faces[0].corner_normals[0] - back.faces[0].corner_normals[1]).len() > 0.2,
        "expected split corner normals: {:?}",
        back.faces[0].corner_normals
    );
}

#[test]
fn f7_f17_f18_fbx_hierarchy_pivots_tangents_transformlink_and_animstack() {
    let ascii = br#"; FBX 7.4.0 project file
GlobalSettings:  {
Properties70:  {
    P: "UpAxis", "int", "Integer", "", 1
    P: "UpAxisSign", "int", "Integer", "", 1
    P: "FrontAxis", "int", "Integer", "", 2
    P: "FrontAxisSign", "int", "Integer", "", 1
    P: "CoordAxis", "int", "Integer", "", 0
    P: "CoordAxisSign", "int", "Integer", "", 1
    P: "UnitScaleFactor", "double", "Number", "", 100
}
}
Objects:  {
Geometry: 1001, "Geometry::GeoA", "Mesh" {
    Vertices: *12 { a: 0,0,0, 1,0,0, 1,1,0, 0,1,0 }
    PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    LayerElementTangent: 0 {
        MappingInformationType: "ByVertice"
        Tangents: *12 { a: 1,0,0, 1,0,0, 1,0,0, 1,0,0 }
    }
}
Model: 2000, "Model::ParentGrp", "Null" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 10, 0, 0
    }
}
Model: 2001, "Model::ChildMesh", "Mesh" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 0, 5, 0
        P: "GeometricTranslation", "Vector3D", "", "", 1, 0, 0
    }
}
Model: 3001, "Model::RootBone", "LimbNode" {
    Properties70:  {
        P: "Lcl Translation", "Lcl Translation", "", "A", 0, 3, 0
    }
}
Pose: 4001, "Pose::Bind", "BindPose" {
    PoseNode:  {
        Node: 3001
        Matrix: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 99,0,0,1 }
    }
}
Deformer: 5001, "Deformer::Skin", "Skin" {}
Deformer: 5002, "Deformer::RootCluster", "Cluster" {
    Indexes: *2 { a: 0,1 }
    Weights: *2 { a: 1,1 }
    TransformLink: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,7,0,1 }
}
AnimationStack: 6001, "AnimStack::Idle", "" {}
AnimationStack: 6002, "AnimStack::Walk", "" {}
AnimationLayer: 6101, "AnimLayer::IdleL", "" {}
AnimationLayer: 6102, "AnimLayer::WalkL", "" {}
AnimationCurveNode: 7001, "AnimCurveNode::T", "" {}
AnimationCurveNode: 7002, "AnimCurveNode::T", "" {}
AnimationCurve: 8001, "AnimCurve::", "" {
    KeyTime: *2 { a: 0,46186158000 }
    KeyValueFloat: *2 { a: 0,999 }
}
AnimationCurve: 8002, "AnimCurve::", "" {
    KeyTime: *2 { a: 0,46186158000 }
    KeyValueFloat: *2 { a: 0,4 }
}
}
Connections:  {
C: "OO", 1001, 2001
C: "OO", 2001, 2000
C: "OO", 5001, 1001
C: "OO", 5002, 5001
C: "OO", 3001, 5002
C: "OO", 6101, 6001
C: "OO", 6102, 6002
C: "OO", 7001, 6101
C: "OO", 7002, 6102
C: "OP", 8001, 7001, "d|Y"
C: "OP", 7001, 3001, "Lcl Translation"
C: "OP", 8002, 7002, "d|Y"
C: "OP", 7002, 3001, "Lcl Translation"
}
Takes:  {
Current: "Walk"
}
"#;
    let rig = read_fbx_rigged_bytes_with_limits(ascii, 1024 * 1024, 1000).unwrap();
    assert!(rig.mesh.verts.iter().any(|v| (v.x - 11.0).abs() < 1e-6 && (v.z - 5.0).abs() < 1e-6));
    assert!(rig.mesh.named_attributes.get("tangent").is_some(), "expected FBX tangent attribute");

    let root = &rig.bones[0];
    let bw = root.bind_world.expect("bind_world");
    assert!((bw[14] - 7.0).abs() < 1e-6, "TransformLink Z-up translation expected 7.0, got {:?}", bw);
    assert!((root.translation[2] - 3.0).abs() < 1e-6, "got {:?}", root.translation);

    assert_eq!(rig.animations.len(), 1);
    assert_eq!(rig.animations[0].channel, "d|Z");
    assert_eq!(rig.animations[0].values, vec![0.0, 4.0]);
}
