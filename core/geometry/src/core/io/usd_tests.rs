use super::*;
use crate::core::io::alembic::{export_usda_animation, AlembicExportOptions, AlembicObjectSample};
use crate::core::primitives::make_box;

#[test]
fn usda_roundtrip_preserves_mesh_volume_and_uvs() {
    let m = make_box(2.0, 2.0, 2.0, 1);
    let obj = AlembicObjectSample {
        name: "crate_box",
        xform_frames: vec![],
        mesh_frames: vec![&m],
    };
    let usda = export_usda_animation(&[obj], AlembicExportOptions::default()).unwrap();
    let back = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 10_000).unwrap();
    assert_eq!(back.faces.len(), 6);
    assert!((back.signed_volume() - 8.0).abs() < 1e-4);

    let uv_usda = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)]
}
"#;
    let q = read_usd_bytes_with_limits(uv_usda.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert_eq!(q.faces.len(), 1);
    assert_eq!(q.faces[0].uvs, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
}

#[test]
fn usda_invalid_tokens_error_instead_of_shifting_indices() {
    let bad_point = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
point3f[] points = [(0, 0, 0), (nan, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    assert!(read_usd_bytes_with_limits(bad_point.as_bytes(), 1024 * 1024, 1000).is_err());
    let bad_token = bad_point.replace("(nan, 0, 0)", "(x, y, z)");
    assert!(read_usd_bytes_with_limits(bad_token.as_bytes(), 1024 * 1024, 1000).is_err());
    let no_counts = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    assert!(read_usd_bytes_with_limits(no_counts.as_bytes(), 1024 * 1024, 1000).is_err());
    let bad_count = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [x]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    assert!(read_usd_bytes_with_limits(bad_count.as_bytes(), 1024 * 1024, 1000).is_err());
    let valid_quad = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    assert!(read_usd_bytes_with_limits(valid_quad.as_bytes(), 1024 * 1024, 1000).is_ok());
    assert!(parse_tuples("(1,,2)").is_err());
    assert!(parse_tuples("(1,2,)").is_err());
    assert!(parse_tuples("(1, 2, 3)").is_ok());
    let hole = valid_quad.replace("(1, 0, 0)", "(1,, 0, 9)");
    assert!(read_usd_bytes_with_limits(hole.as_bytes(), 1024 * 1024, 1000).is_err());
    const EXTRA_EMPTY_COUNTS: &str = r#"
def Mesh "EmptyCounts" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = []
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    const EXTRA_EMPTY_POINTS: &str = r#"
def Mesh "EmptyPoints" {
point3f[] points = []
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    const EXTRA_EMPTY_INDICES: &str = r#"
def Mesh "EmptyIndices" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [4]
int[] faceVertexIndices = []
}
"#;
    for extra in [EXTRA_EMPTY_COUNTS, EXTRA_EMPTY_POINTS, EXTRA_EMPTY_INDICES] {
        let combined = format!("{valid_quad}{extra}");
        assert!(read_usd_bytes_with_limits(combined.as_bytes(), 1024 * 1024, 1000).is_err());
    }
    assert!(read_usd_bytes_with_limits(valid_quad.as_bytes(), 1024 * 1024, 1000).is_ok());
}

#[test]
fn usdc_toc_huge_offset_errors_without_panic() {
    let mut hdr = b"PXR-USDC\x00\x08\x00\x00\x00\x00\x00\x00".to_vec();
    hdr.extend_from_slice(&(u64::MAX - 1).to_le_bytes());
    hdr.resize(96, 0);
    assert!(read_usd_bytes_with_limits(&hdr, 1024 * 1024, 1000).is_err());
}

#[test]
fn usdc_compressed_ints_reject_huge_count_without_panic() {
    let buf = [1u8, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut pos = 0usize;
    assert!(usdc_read_compressed_ints(&buf, &mut pos, usize::MAX / 2 + 1, false).is_err());
}

#[test]
fn usdc_validates_pxr_header_and_toc_cleanly() {
    let mut hdr = b"PXR-USDC\x00\x08\x00\x00\x00\x00\x00\x00".to_vec();
    hdr.extend_from_slice(&24u64.to_le_bytes());
    hdr.extend_from_slice(&0u64.to_le_bytes());
    hdr.resize(96, 0);
    let err = read_usd_bytes_with_limits(&hdr, 1024 * 1024, 1000).unwrap_err();
    assert!(err.contains("TOKENS"));
}

#[test]
fn usdc_blender_cube_fixture_decodes_meshes_uvs_and_uniform_normals() {
    let bytes = include_bytes!("test_fixtures/blender_cube.usdc");
    let m = read_usd_bytes_with_limits(bytes, 1024 * 1024, 10_000).unwrap();
    assert_eq!(m.faces.len(), 12);
    assert_eq!(m.verts.len(), 8);
    assert!(
        (m.signed_volume().abs() - 16.0).abs() < 1e-6,
        "signed volume {}",
        m.signed_volume()
    );
    assert_eq!(m.faces[0].uvs.len(), 4);
    assert_eq!(m.vertex_normals.len(), m.verts.len());
    for n in &m.vertex_normals {
        assert!(
            (n.len() - 1.0).abs() < 1e-9
                && (n.x.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9
                && (n.y.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9
                && (n.z.abs() - 1.0 / 3f64.sqrt()).abs() < 1e-9,
            "corner normal should be the normalized face-normal average: {n:?}"
        );
    }
    assert!(
        matches!(m.verts.first(), Some(v) if v.x.abs() == 1.0 && v.y.abs() == 1.0 && v.z.abs() == 1.0)
    );
    assert!(
        m.faces
            .iter()
            .all(|f| f.corner_normals.len() == f.verts.len()
                && f.corner_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-6)),
        "F6: USDC uniform normals must be stored per corner"
    );
}

#[test]
fn usda_xform_ops_transform_points() {
    let usda = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:rotateXYZ", "xformOp:scale"]
double3 xformOp:translate = (10, 20, 30)
float3 xformOp:rotateXYZ = (0, 0, 90)
double3 xformOp:scale = (2, 1, 1)
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
}
"#;
    let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert_eq!(m.faces.len(), 1);
    for e in [[10.0, 20.0, 30.0], [10.0, 22.0, 30.0], [9.0, 22.0, 30.0], [9.0, 20.0, 30.0]] {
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
fn usda_primvar_normals_are_stored() {
    let usda = r#"#usda 1.0
(
upAxis = "Z"
)
def Mesh "Quad" {
point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
int[] faceVertexCounts = [4]
int[] faceVertexIndices = [0, 1, 2, 3]
normal3f[] primvars:normals = [(0, 0, 2), (0, 0, 2), (0, 0, 2), (0, 0, 2)]
}
"#;
    let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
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
fn usda_parent_prim_xform_chain_transforms_points() {
    let usda = r#"#usda 1.0
(
upAxis = "Z"
)
def Xform "Outer" {
double3 xformOp:translate = (10, 0, 0)
uniform token[] xformOpOrder = ["xformOp:translate"]
def Mesh "Quad" {
    double3 xformOp:scale = (2, 1, 1)
    float3 xformOp:rotateXYZ = (0, 0, 90)
    uniform token[] xformOpOrder = ["xformOp:rotateXYZ", "xformOp:scale"]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
}
}
"#;
    let m = read_usd_bytes_with_limits(usda.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert_eq!(m.faces.len(), 1);
    for e in [[10.0, 0.0, 0.0], [10.0, 2.0, 0.0], [9.0, 2.0, 0.0], [9.0, 0.0, 0.0]] {
        assert!(
            m.verts
                .iter()
                .any(|v| (v.x - e[0]).abs() < 1e-9 && (v.y - e[1]).abs() < 1e-9 && (v.z - e[2]).abs() < 1e-9),
            "missing chain-transformed vertex {e:?} in {:?}",
            m.verts
        );
    }
}

#[test]
fn f9_f10_f11_f13_f20_f22_f25_usda_full_fidelity() {
    let usda = r#"#usda 1.0
(
upAxis = "Z"
metersPerUnit = 0.01
)
def Xform "Root" {
uniform token[] xformOpOrder = ["xformOp:transform"]
matrix4d xformOp:transform.timeSamples = {
    0: ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (100, 0, 0, 1) ),
    1: ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (500, 0, 0, 1) ),
}
def Mesh "Quad" {
    uniform token orientation = "leftHanded"
    point3f[] points.timeSamples = {
        0: [(0, 0, 0), (100, 0, 0), (100, 100, 0), (0, 100, 0)],
        1: [(0, 0, 0), (200, 0, 0), (200, 200, 0), (0, 200, 0)],
    }
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    normal3f[] normals = [(0, 0, -1)] (
        interpolation = "constant"
    )
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (
        interpolation = "vertex"
    )
    texCoord2f[] primvars:LightMap = [(0.5, 0.5)] (
        interpolation = "constant"
    )
    color3f[] primvars:displayColor = [(1, 0, 0)] (
        interpolation = "constant"
    )
}
}
"#;
    let m0 = read_usd_bytes_with_options(usda.as_bytes(), 1024 * 1024, 1000, 0).unwrap();
    let bb0 = m0.aabb();
    assert!((bb0.min.x - 1.0).abs() < 1e-6 && (bb0.max.x - 2.0).abs() < 1e-6, "got {bb0:?}");
    assert!(m0.face_normal(0).z < -0.5, "expected reversed winding, got {:?}", m0.face_normal(0));
    assert!(m0.vertex_normals.iter().all(|n| n.z < -0.99));
    assert!(m0.uv_layers.contains_key("LightMap"));
    assert!((m0.faces[0].colors[0][0] - 1.0).abs() < 1e-6);

    let m1 = read_usd_bytes_with_options(usda.as_bytes(), 1024 * 1024, 1000, 1).unwrap();
    let bb1 = m1.aabb();
    assert!((bb1.min.x - 5.0).abs() < 1e-6 && (bb1.max.x - 7.0).abs() < 1e-6, "got {bb1:?}");
}
