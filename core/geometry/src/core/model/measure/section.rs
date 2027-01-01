use crate::math::Vec3;
use crate::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

use super::anchor::{MeasureAxis, SectionStatKind};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SectionMeasure {
    pub axis: MeasureAxis,
    pub fraction: f64,
    pub plane_value: f64,
    pub point_count: usize,
    pub center: Vec3,
    pub min: Vec3,
    pub max: Vec3,
    pub perimeter: f64,
}

impl SectionMeasure {
    pub fn span(self, measure_axis: MeasureAxis) -> f64 {
        (measure_axis.coord(self.max) - measure_axis.coord(self.min)).max(0.0)
    }
}

fn push_unique_point(pts: &mut Vec<Vec3>, p: Vec3) {
    for &existing in pts.iter() {
        if (existing - p).len() <= 1e-9 {
            return;
        }
    }
    pts.push(p);
}

pub fn measure_section(
    mesh: &PolyMesh,
    axis: MeasureAxis,
    at: f64,
) -> Result<SectionMeasure, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("cannot slice section of empty mesh".into());
    }
    if !at.is_finite() {
        return Err("section fraction 'at' must be finite".into());
    }
    let frac = at.clamp(0.0, 1.0);
    let bb = mesh.aabb();
    let lo = axis.coord(bb.min);
    let hi = axis.coord(bb.max);
    let span = hi - lo;
    if span <= 1e-12 {
        return Err(format!("mesh has zero span along axis {}", axis.as_str()));
    }
    let plane_val = lo + frac * span;
    let eps = 1e-9_f64;

    let mut all_pts: Vec<Vec3> = Vec::new();
    let mut seg_perimeter = 0.0_f64;
    let mut weighted_center = Vec3::ZERO;
    let mut weight_sum = 0.0_f64;

    for f in &mesh.faces {
        if f.verts.len() < 3 {
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        for k in 1..(f.verts.len() - 1) {
            let tri = [a, mesh.verts[f.verts[k]], mesh.verts[f.verts[k + 1]]];
            let d = [
                axis.coord(tri[0]) - plane_val,
                axis.coord(tri[1]) - plane_val,
                axis.coord(tri[2]) - plane_val,
            ];
            let mut local: Vec<Vec3> = Vec::with_capacity(3);
            for e in 0..3 {
                let n = (e + 1) % 3;
                let de = d[e];
                let dn = d[n];
                if de.abs() <= eps {
                    push_unique_point(&mut local, axis.set_coord(tri[e], plane_val));
                }
                if (de > eps && dn < -eps) || (de < -eps && dn > eps) {
                    let t = de / (de - dn);
                    let p = tri[e] * (1.0 - t) + tri[n] * t;
                    push_unique_point(&mut local, axis.set_coord(p, plane_val));
                }
            }
            if local.len() == 2 {
                let seg_len = (local[1] - local[0]).len();
                if seg_len > 1e-12 {
                    let mid = (local[0] + local[1]) * 0.5;
                    weighted_center = weighted_center + mid * seg_len;
                    weight_sum += seg_len;
                    seg_perimeter += seg_len;
                }
            }
            for p in local {
                all_pts.push(p);
            }
        }
    }

    if all_pts.is_empty() {
        let tol = (span * 1e-5).max(1e-7);
        for &v in &mesh.verts {
            if (axis.coord(v) - plane_val).abs() <= tol {
                all_pts.push(axis.set_coord(v, plane_val));
            }
        }
    }
    if all_pts.is_empty() {
        return Err(format!(
            "no section intersection found at {}={frac:.4} (plane={plane_val:.6})",
            axis.as_str()
        ));
    }

    let mut min_v = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_v = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut avg = Vec3::ZERO;
    for &p in &all_pts {
        min_v = Vec3::new(min_v.x.min(p.x), min_v.y.min(p.y), min_v.z.min(p.z));
        max_v = Vec3::new(max_v.x.max(p.x), max_v.y.max(p.y), max_v.z.max(p.z));
        avg = avg + p;
    }
    let center = if weight_sum > 1e-12 {
        axis.set_coord(weighted_center * (1.0 / weight_sum), plane_val)
    } else {
        axis.set_coord(avg * (1.0 / all_pts.len() as f64), plane_val)
    };

    Ok(SectionMeasure {
        axis,
        fraction: frac,
        plane_value: plane_val,
        point_count: all_pts.len(),
        center,
        min: axis.set_coord(min_v, plane_val),
        max: axis.set_coord(max_v, plane_val),
        perimeter: seg_perimeter,
    })
}

pub fn section_span(
    mesh: &PolyMesh,
    slice_axis: MeasureAxis,
    at: f64,
    measure_axis: MeasureAxis,
) -> Result<f64, String> {
    let sec = measure_section(mesh, slice_axis, at)?;
    Ok(sec.span(measure_axis))
}

pub fn evaluate_section_stat(
    mesh: &PolyMesh,
    axis: MeasureAxis,
    at: f64,
    stat_axis: Option<MeasureAxis>,
    stat: SectionStatKind,
) -> Result<Vec3, String> {
    let sec = measure_section(mesh, axis, at)?;
    let target_axis = stat_axis.unwrap_or_else(|| axis.default_transverse());
    match stat {
        SectionStatKind::Center => Ok(sec.center),
        SectionStatKind::Min => Ok(target_axis.set_coord(sec.center, target_axis.coord(sec.min))),
        SectionStatKind::Max => Ok(target_axis.set_coord(sec.center, target_axis.coord(sec.max))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::{make_box, make_cylinder, make_loft, make_sphere};
    use std::f64::consts::TAU;

    fn lofted_elliptical_frustum(rx0: f64, ry0: f64, rx1: f64, ry1: f64, h: f64, segs: usize) -> PolyMesh {
        let ring = |rx: f64, ry: f64| -> Vec<(f64, f64)> {
            (0..segs)
                .map(|i| {
                    let a = TAU * (i as f64) / (segs as f64);
                    (rx * a.cos(), ry * a.sin())
                })
                .collect()
        };
        let rings = vec![
            (0.0, ring(rx0, ry0)),
            (h, ring(rx1, ry1)),
        ];
        make_loft(&rings, segs, 1).expect("lofted elliptical frustum")
    }

    #[test]
    fn analytic_section_spans_match_box_cylinder_sphere_and_lofted_ellipse_within_1e6() {
        let bx = make_box(2.4, 1.6, 4.0, 1);
        let sx = section_span(&bx, MeasureAxis::Z, 0.8, MeasureAxis::X).unwrap();
        let sy = section_span(&bx, MeasureAxis::Z, 0.8, MeasureAxis::Y).unwrap();
        assert!((sx - 2.4).abs() <= 1e-6);
        assert!((sy - 1.6).abs() <= 1e-6);

        let cyl = make_cylinder(0.75, 3.0, 64, 1);
        let cx = section_span(&cyl, MeasureAxis::Z, 0.5, MeasureAxis::X).unwrap();
        let cy = section_span(&cyl, MeasureAxis::Z, 0.5, MeasureAxis::Y).unwrap();
        assert!((cx - 1.5).abs() <= 1e-6);
        assert!((cy - 1.5).abs() <= 1e-6);

        let sp = make_sphere(1.0, 64, 48, 1);
        let s_eq = section_span(&sp, MeasureAxis::Z, 0.5, MeasureAxis::X).unwrap();
        assert!((s_eq - 2.0).abs() <= 1e-6);

        let frustum = lofted_elliptical_frustum(1.0, 0.5, 0.4, 0.2, 2.0, 64);
        for &t in &[0.25_f64, 0.5, 0.8] {
            let expected_rx = 1.0 + (0.4 - 1.0) * t;
            let expected_ry = 0.5 + (0.2 - 0.5) * t;
            let got_x = section_span(&frustum, MeasureAxis::Z, t, MeasureAxis::X).unwrap();
            let got_y = section_span(&frustum, MeasureAxis::Z, t, MeasureAxis::Y).unwrap();
            assert!((got_x - 2.0 * expected_rx).abs() <= 1e-6, "t={t}: got_x={got_x}");
            assert!((got_y - 2.0 * expected_ry).abs() <= 1e-6, "t={t}: got_y={got_y}");
            let pt_max = evaluate_section_stat(
                &frustum,
                MeasureAxis::Z,
                t,
                Some(MeasureAxis::X),
                SectionStatKind::Max,
            )
            .unwrap();
            assert!((pt_max.x - expected_rx).abs() <= 1e-6);
            assert!((pt_max.z - 2.0 * t).abs() <= 1e-6);
        }
    }
}
