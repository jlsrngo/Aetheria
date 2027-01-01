use crate::core::bvh::MeshBvh;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

use super::anchor::MeasureAxis;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MirrorSymmetryReport {
    pub axis: MeasureAxis,
    pub plane_coord: f64,
    pub mean_distance: f64,
    pub max_distance: f64,
    pub rms_distance: f64,
    pub sample_count: usize,
}

pub fn measure_mirror_distance(
    mesh: &PolyMesh,
    axis: MeasureAxis,
    plane_coord: f64,
) -> Result<MirrorSymmetryReport, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("cannot measure mirror distance on empty mesh".into());
    }
    if !plane_coord.is_finite() {
        return Err("mirror plane_coord must be finite".into());
    }
    let bvh = MeshBvh::build(mesh);
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut max_d = 0.0_f64;
    let mut count = 0usize;

    for &v in &mesh.verts {
        let mv = axis.mirror_point(v, plane_coord);
        let cp = bvh
            .nearest_point(mv, f64::INFINITY)
            .ok_or_else(|| "mesh has no triangles for mirror query".to_string())?;
        let d = cp.dist_sq.max(0.0).sqrt();
        sum += d;
        sum_sq += d * d;
        if d > max_d {
            max_d = d;
        }
        count += 1;
    }

    let n = count.max(1) as f64;
    Ok(MirrorSymmetryReport {
        axis,
        plane_coord,
        mean_distance: sum / n,
        max_distance: max_d,
        rms_distance: (sum_sq / n).sqrt(),
        sample_count: count,
    })
}

pub fn measure_pair_mirror_distance(
    left: &PolyMesh,
    right: &PolyMesh,
    axis: MeasureAxis,
    plane_coord: f64,
) -> Result<MirrorSymmetryReport, String> {
    if left.verts.is_empty()
        || left.faces.is_empty()
        || right.verts.is_empty()
        || right.faces.is_empty()
    {
        return Err("cannot measure pair mirror distance on empty mesh".into());
    }
    if !plane_coord.is_finite() {
        return Err("mirror plane_coord must be finite".into());
    }
    let bvh_r = MeshBvh::build(right);
    let bvh_l = MeshBvh::build(left);
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut max_d = 0.0_f64;
    let mut count = 0usize;

    for &v in &left.verts {
        let mv = axis.mirror_point(v, plane_coord);
        let cp = bvh_r
            .nearest_point(mv, f64::INFINITY)
            .ok_or_else(|| "right mesh has no triangles for mirror query".to_string())?;
        let d = cp.dist_sq.max(0.0).sqrt();
        sum += d;
        sum_sq += d * d;
        if d > max_d {
            max_d = d;
        }
        count += 1;
    }
    for &v in &right.verts {
        let mv = axis.mirror_point(v, plane_coord);
        let cp = bvh_l
            .nearest_point(mv, f64::INFINITY)
            .ok_or_else(|| "left mesh has no triangles for mirror query".to_string())?;
        let d = cp.dist_sq.max(0.0).sqrt();
        sum += d;
        sum_sq += d * d;
        if d > max_d {
            max_d = d;
        }
        count += 1;
    }

    let n = count.max(1) as f64;
    Ok(MirrorSymmetryReport {
        axis,
        plane_coord,
        mean_distance: sum / n,
        max_distance: max_d,
        rms_distance: (sum_sq / n).sqrt(),
        sample_count: count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_box, make_cylinder, make_sphere};
    use crate::math::Vec3;

    #[test]
    fn symmetric_analytic_shapes_have_zero_mirror_distance() {
        let bx = make_box(2.0, 3.0, 4.0, 1);
        let r_bx = measure_mirror_distance(&bx, MeasureAxis::X, 0.0).unwrap();
        assert!(r_bx.max_distance <= 1e-6);
        assert!(r_bx.mean_distance <= 1e-6);

        let sp = make_sphere(1.0, 32, 24, 1);
        let r_sp = measure_mirror_distance(&sp, MeasureAxis::X, 0.0).unwrap();
        assert!(r_sp.max_distance <= 1e-6);

        let cyl = make_cylinder(0.6, 2.0, 48, 1);
        let r_cyl = measure_mirror_distance(&cyl, MeasureAxis::Y, 0.0).unwrap();
        assert!(r_cyl.max_distance <= 1e-6);

        let mut left = make_box(0.5, 0.5, 1.0, 1);
        left.translate(Vec3::new(-1.2, 0.0, 0.5));
        let mut right = make_box(0.5, 0.5, 1.0, 1);
        right.translate(Vec3::new(1.2, 0.0, 0.5));
        let r_pair = measure_pair_mirror_distance(&left, &right, MeasureAxis::X, 0.0).unwrap();
        assert!(r_pair.max_distance <= 1e-6);
    }

    #[test]
    fn intentionally_corrupted_asymmetric_mesh_fails_mirror_distance_even_with_matching_bbox() {
        let mut sp = make_sphere(1.0, 24, 16, 1);
        let mut moved = false;
        for v in &mut sp.verts {
            if v.x > 0.35 && v.x < 0.65 && v.z.abs() < 0.25 && v.y < -0.5 {
                v.y -= 0.18;
                moved = true;
                break;
            }
        }
        assert!(moved);
        let rep = measure_mirror_distance(&sp, MeasureAxis::X, 0.0).unwrap();
        assert!(
            rep.max_distance > 0.10,
            "asymmetric displacement must be detected by mirror distance, got max={}",
            rep.max_distance
        );
        assert!(rep.mean_distance > 1e-4);
    }
}
