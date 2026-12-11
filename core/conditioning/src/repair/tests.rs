use super::*;

#[test]
fn normal_repair_connects_split_glb_corners() {
    let points = [
        Vec3::ZERO,
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    let mut mesh = Mesh::new("split tetrahedron");
    let outward = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    for (i, face) in outward.iter().enumerate() {
        let start = mesh.verts.len();
        mesh.verts.extend(face.iter().map(|&v| points[v]));
        let mut emitted = [start, start + 1, start + 2];
        if i == 0 {
            emitted.swap(1, 2);
        }
        mesh.tris.push(emitted);
    }
    fix_normals(&mut mesh);
    let center = Vec3::new(0.25, 0.25, 0.25);
    assert_eq!(mesh.verts.len(), 12);
    for t in mesh.tris {
        let [a, b, c] = t.map(|v| mesh.verts[v]);
        assert!((b - a).cross(c - a).dot(a - center) > 0.0);
    }
}
