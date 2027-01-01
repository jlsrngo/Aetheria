use crate::core::bvh::MeshBvh;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

use super::anchor::MeasureAxis;

pub fn anchor_distance(a: Vec3, b: Vec3) -> f64 {
    (a - b).len()
}

pub fn anchor_axis_distance(a: Vec3, b: Vec3, axis: MeasureAxis) -> f64 {
    (axis.coord(a) - axis.coord(b)).abs()
}

pub fn point_to_mesh_distance(point: Vec3, mesh: &PolyMesh) -> Result<f64, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("cannot measure point distance to empty mesh".into());
    }
    let bvh = MeshBvh::build(mesh);
    let cp = bvh
        .nearest_point(point, f64::INFINITY)
        .ok_or_else(|| "mesh has no valid triangles for distance query".to_string())?;
    Ok(cp.dist_sq.max(0.0).sqrt())
}

pub fn mesh_to_mesh_gap(a: &PolyMesh, b: &PolyMesh) -> Result<f64, String> {
    if a.verts.is_empty() || a.faces.is_empty() || b.verts.is_empty() || b.faces.is_empty() {
        return Err("cannot measure gap between empty meshes".into());
    }
    let bvh_b = MeshBvh::build(b);
    let mut best = f64::INFINITY;
    for &v in &a.verts {
        if let Some(cp) = bvh_b.nearest_point(v, best * best) {
            best = best.min(cp.dist_sq.max(0.0).sqrt());
        }
    }
    let bvh_a = MeshBvh::build(a);
    for &v in &b.verts {
        if let Some(cp) = bvh_a.nearest_point(v, best * best) {
            best = best.min(cp.dist_sq.max(0.0).sqrt());
        }
    }
    if !best.is_finite() {
        return Err("no valid triangles found for mesh gap query".into());
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn analytic_distances_match_exact_geometry_within_1e6() {
        let d = anchor_distance(Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 4.0, 12.0));
        assert!((d - 13.0).abs() <= 1e-6);
        assert!((anchor_axis_distance(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 5.0, 7.0), MeasureAxis::Z) - 4.0).abs() <= 1e-6);

        let bx = make_box(2.0, 2.0, 2.0, 1);
        let d_pt = point_to_mesh_distance(Vec3::new(1.35, 0.0, 0.0), &bx).unwrap();
        assert!((d_pt - 0.35).abs() <= 1e-6);

        let mut bx2 = make_box(2.0, 2.0, 2.0, 1);
        bx2.translate(Vec3::new(0.0, 0.0, 2.25));
        let gap = mesh_to_mesh_gap(&bx, &bx2).unwrap();
        assert!((gap - 0.25).abs() <= 1e-6);
    }
}
