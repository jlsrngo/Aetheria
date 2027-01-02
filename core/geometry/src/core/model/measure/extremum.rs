use crate::math::Vec3;
use crate::mesh::PolyMesh;

use super::anchor::{MeasureAxis, MeasureDir};

pub fn evaluate_extremum(
    mesh: &PolyMesh,
    axis: MeasureAxis,
    dir: MeasureDir,
) -> Result<Vec3, String> {
    if mesh.verts.is_empty() {
        return Err("cannot evaluate extremum on empty mesh".into());
    }
    let mut best = match dir {
        MeasureDir::Min => f64::INFINITY,
        MeasureDir::Max => f64::NEG_INFINITY,
    };
    for &v in &mesh.verts {
        let c = axis.coord(v);
        match dir {
            MeasureDir::Min => {
                if c < best {
                    best = c;
                }
            }
            MeasureDir::Max => {
                if c > best {
                    best = c;
                }
            }
        }
    }
    if !best.is_finite() {
        return Err("mesh contains non-finite coordinates".into());
    }
    let eps = 1e-9_f64;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;
    for &v in &mesh.verts {
        if (axis.coord(v) - best).abs() <= eps {
            sum = sum + v;
            count += 1;
        }
    }
    if count == 0 {
        return Err("no extremum vertices matched".into());
    }
    Ok(axis.set_coord(sum * (1.0 / count as f64), best))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_box, make_cylinder, make_sphere};

    #[test]
    fn extremum_matches_exact_analytic_poles_and_faces() {
        let mut bx = make_box(2.0, 3.0, 5.0, 1);
        bx.translate(Vec3::new(0.5, -1.0, 2.5));
        let top = evaluate_extremum(&bx, MeasureAxis::Z, MeasureDir::Max).unwrap();
        let bot = evaluate_extremum(&bx, MeasureAxis::Z, MeasureDir::Min).unwrap();
        assert!((top - Vec3::new(0.5, -1.0, 5.0)).len() <= 1e-6);
        assert!((bot - Vec3::new(0.5, -1.0, 0.0)).len() <= 1e-6);

        let sp = make_sphere(2.0, 32, 24, 1);
        let sp_top = evaluate_extremum(&sp, MeasureAxis::Z, MeasureDir::Max).unwrap();
        let sp_bot = evaluate_extremum(&sp, MeasureAxis::Z, MeasureDir::Min).unwrap();
        assert!((sp_top - Vec3::new(0.0, 0.0, 2.0)).len() <= 1e-6);
        assert!((sp_bot - Vec3::new(0.0, 0.0, -2.0)).len() <= 1e-6);

        let cyl = make_cylinder(1.25, 4.0, 48, 1);
        let cyl_max_x = evaluate_extremum(&cyl, MeasureAxis::X, MeasureDir::Max).unwrap();
        assert!((cyl_max_x.x - 1.25).abs() <= 1e-6);
        assert!(cyl_max_x.y.abs() <= 1e-6);
    }
}
