//! Multi-curve fill triangulation (kernel K-GP5): strokes sharing a
//! `fill_id` form one fill group of islands and holes. Loops are
//! projected onto their group's Newell plane (not an assumed XY plane),
//! nested by containment depth (even = island outer, odd = hole), and
//! triangulated with the shaping crate's polygon-with-holes ear
//! clipper. Deviasi v1: self-intersecting loops are not split at
//! intersection points (upstream `intersection_points`); the underlying
//! clipper's degenerate fallback applies.

use crate::core::math::Vec3;
use crate::core::shaping::curves::triangulate_polygon_with_holes_2d;

/// One closed curve participating in a fill group.
#[derive(Debug, Clone)]
pub struct GpFillCurveInput {
    pub points: Vec<Vec3>,
    /// Fill group identity; negative values mean "own group per curve".
    pub fill_id: i32,
}

/// Triangulated fill result for one `fill_id` group.
#[derive(Debug, Clone, PartialEq)]
pub struct GpFillMesh {
    pub fill_id: i32,
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

fn newell_normal(points: &[Vec3]) -> Vec3 {
    let mut n = Vec3::new(0.0, 0.0, 0.0);
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        n = n + a.cross(b);
    }
    n
}

fn signed_area_2d(pts: &[(f64, f64)]) -> f64 {
    let mut area = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area += a.0 * b.1 - b.0 * a.1;
    }
    area * 0.5
}

fn point_in_polygon_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

struct Loop2d {
    pts2: Vec<(f64, f64)>,
    idx: Vec<usize>,
    depth: usize,
}

/// Triangulates all fill groups. Curves with fewer than 3 distinct
/// points are ignored; groups whose loops are collinear produce no mesh.
pub fn triangulate_fill_groups(curves: &[GpFillCurveInput]) -> Vec<GpFillMesh> {
    // Group by fill_id (negative ids are singletons).
    let mut group_order: Vec<i32> = Vec::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, c) in curves.iter().enumerate() {
        let key = if c.fill_id >= 0 {
            c.fill_id
        } else {
            i32::MIN + i as i32
        };
        match group_order.iter().position(|k| *k == key) {
            Some(gi) => groups[gi].push(i),
            None => {
                group_order.push(key);
                groups.push(vec![i]);
            }
        }
    }

    let mut out = Vec::new();
    for (gi, curve_ids) in groups.iter().enumerate() {
        let mut mesh = GpFillMesh {
            fill_id: curves[curve_ids[0]].fill_id,
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        // Plane basis from the largest loop's Newell normal.
        let largest = curve_ids
            .iter()
            .max_by_key(|&&ci| curves[ci].points.len())
            .map(|&ci| &curves[ci].points);
        let Some(largest) = largest else { continue };
        let normal_raw = newell_normal(largest);
        let nlen = normal_raw.len();
        if nlen < 1e-12 {
            continue;
        }
        let normal = normal_raw / nlen;
        let seed = if normal.z.abs() < 0.9 {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let u = seed.cross(normal).normalized();
        let v = normal.cross(u);

        // Build projected loops sharing the group vertex list.
        let mut loops: Vec<Loop2d> = Vec::new();
        for &ci in curve_ids {
            let mut pts: Vec<Vec3> = Vec::new();
            for p in &curves[ci].points {
                if pts.last().is_some_and(|last: &Vec3| (*last - *p).len_sq() < 1e-18) {
                    continue;
                }
                pts.push(*p);
            }
            if pts.len() > 1 && (pts[0] - *pts.last().unwrap()).len_sq() < 1e-18 {
                pts.pop();
            }
            if pts.len() < 3 {
                continue;
            }
            let base = mesh.vertices.len();
            let mut pts2 = Vec::with_capacity(pts.len());
            let mut idx = Vec::with_capacity(pts.len());
            for (k, p) in pts.iter().enumerate() {
                pts2.push((p.dot(u), p.dot(v)));
                idx.push(base + k);
            }
            mesh.vertices.extend(pts.iter().copied());
            loops.push(Loop2d {
                pts2,
                idx,
                depth: 0,
            });
        }
        if loops.is_empty() {
            continue;
        }

        // Nesting depth via containment of each loop's first vertex.
        for i in 0..loops.len() {
            let probe = loops[i].pts2[0];
            let mut depth = 0usize;
            for j in 0..loops.len() {
                if i != j && point_in_polygon_2d(probe, &loops[j].pts2) {
                    depth += 1;
                }
            }
            loops[i].depth = depth;
        }

        for oi in 0..loops.len() {
            if loops[oi].depth % 2 != 0 {
                continue; // holes are consumed by their outer island
            }
            let outer = &loops[oi];
            let mut outer_pts = outer.pts2.clone();
            let mut outer_idx = outer.idx.clone();
            if signed_area_2d(&outer_pts) < 0.0 {
                outer_pts.reverse();
                outer_idx.reverse();
            }
            let mut holes: Vec<(Vec<(f64, f64)>, Vec<usize>)> = Vec::new();
            for hj in 0..loops.len() {
                if hj == oi || loops[hj].depth != loops[oi].depth + 1 {
                    continue;
                }
                if !point_in_polygon_2d(loops[hj].pts2[0], &outer.pts2) {
                    continue;
                }
                let mut h_pts = loops[hj].pts2.clone();
                let mut h_idx = loops[hj].idx.clone();
                if signed_area_2d(&h_pts) > 0.0 {
                    h_pts.reverse();
                    h_idx.reverse();
                }
                holes.push((h_pts, h_idx));
            }
            for tri in triangulate_polygon_with_holes_2d(&outer_pts, &outer_idx, &holes) {
                mesh.triangles.push([
                    tri[0] as u32,
                    tri[1] as u32,
                    tri[2] as u32,
                ]);
            }
        }
        let _ = gi;
        if !mesh.triangles.is_empty() {
            out.push(mesh);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn square(cx: f64, cy: f64, half: f64, ccw: bool) -> Vec<Vec3> {
        let mut pts = vec![
            v(cx - half, cy - half, 0.0),
            v(cx + half, cy - half, 0.0),
            v(cx + half, cy + half, 0.0),
            v(cx - half, cy + half, 0.0),
        ];
        if !ccw {
            pts.reverse();
        }
        pts
    }

    fn total_area(mesh: &GpFillMesh) -> f64 {
        mesh.triangles
            .iter()
            .map(|t| {
                let a = mesh.vertices[t[0] as usize];
                let b = mesh.vertices[t[1] as usize];
                let c = mesh.vertices[t[2] as usize];
                (b - a).cross(c - a).len() * 0.5
            })
            .sum()
    }

    #[test]
    fn fill_group_with_hole_area_is_outer_minus_hole() {
        // 4x4 outer (area 16) with a 2x2 hole (area 4), hole wound CCW
        // (wrong on purpose: must be re-oriented to CW).
        let meshes = triangulate_fill_groups(&[
            GpFillCurveInput {
                points: square(0.0, 0.0, 2.0, true),
                fill_id: 7,
            },
            GpFillCurveInput {
                points: square(0.0, 0.0, 1.0, true),
                fill_id: 7,
            },
        ]);
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].fill_id, 7);
        let area = total_area(&meshes[0]);
        assert!((area - 12.0).abs() < 1e-6, "annulus area={area}");
        assert!(
            meshes[0]
                .triangles
                .iter()
                .all(|t| t.iter().all(|&i| (i as usize) < meshes[0].vertices.len()))
        );
    }

    #[test]
    fn fill_groups_separate_ids_and_singleton_negative() {
        let meshes = triangulate_fill_groups(&[
            GpFillCurveInput {
                points: square(0.0, 0.0, 1.0, true),
                fill_id: 1,
            },
            GpFillCurveInput {
                points: square(5.0, 0.0, 1.0, true),
                fill_id: 2,
            },
            GpFillCurveInput {
                points: square(10.0, 0.0, 1.0, false),
                fill_id: -1,
            },
        ]);
        assert_eq!(meshes.len(), 3);
        for m in &meshes {
            assert!((total_area(m) - 4.0).abs() < 1e-6, "square area fill_id={}", m.fill_id);
        }
    }

    #[test]
    fn fill_tilted_plane_uses_newell_basis() {
        // Unit square on plane z = x: true area sqrt(2).
        let pts = vec![
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 1.0),
            v(1.0, 1.0, 1.0),
            v(0.0, 1.0, 0.0),
        ];
        let meshes = triangulate_fill_groups(&[GpFillCurveInput {
            points: pts,
            fill_id: 0,
        }]);
        assert_eq!(meshes.len(), 1);
        let area = total_area(&meshes[0]);
        assert!((area - std::f64::consts::SQRT_2).abs() < 1e-6, "tilted area={area}");
    }

    #[test]
    fn fill_degenerate_and_open_inputs_produce_nothing() {
        let collinear = vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0)];
        let meshes = triangulate_fill_groups(&[GpFillCurveInput {
            points: collinear,
            fill_id: 3,
        }]);
        assert!(meshes.is_empty());
        assert!(triangulate_fill_groups(&[]).is_empty());
    }
}
