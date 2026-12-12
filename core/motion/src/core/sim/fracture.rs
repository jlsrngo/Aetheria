//! Voronoi 3D cell fracture (kernel K-SIM9): clips a mesh against Voronoi
//! bisector planes per site (Sutherland–Hodgman), caps the cut faces with
//! an inner material, and reports inter-fragment adjacency for glue
//! constraint networks. Mirrors Blender's Cell Fracture semantics at the
//! geometry level; rigid-body glue lives in `glue_fragments`.

use geometry::core::PolyMesh;
use glam::Vec3;
use std::collections::BTreeMap;

pub struct FractureResult {
    pub fragments: Vec<PolyMesh>,
    /// Pairs `(i, j)` of fragments sharing a cap face (glue candidates).
    pub adjacency: Vec<(usize, usize)>,
}

#[derive(Clone)]
struct Poly {
    pts: Vec<Vec3>,
    mat_id: u16,
}

fn clip_polygon(poly: &[Vec3], mid: Vec3, dir: Vec3) -> Vec<Vec3> {
    if poly.is_empty() || dir.length_squared() < 1e-18 {
        return poly.to_vec();
    }
    let mut out = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let cur = poly[i];
        let nxt = poly[(i + 1) % n];
        let dc = (cur - mid).dot(dir);
        let dn = (nxt - mid).dot(dir);
        let cur_in = dc <= 1e-9;
        let nxt_in = dn <= 1e-9;
        if cur_in {
            out.push(cur);
        }
        if cur_in != nxt_in {
            let denom = dc - dn;
            let t = if denom.abs() < 1e-18 { 0.5 } else { dc / denom };
            out.push(cur + (nxt - cur) * t);
        }
    }
    out
}

fn poly_area(poly: &[Vec3]) -> f32 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut a = Vec3::ZERO;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        a += p.cross(q);
    }
    a.length() * 0.5
}

/// K-SIM9 Voronoi fracture: splits `mesh` into fragments per site by
/// clipping every triangle against all bisector planes, then capping each
/// shared interface with a fan at `inner_mat_id` (when provided).
pub fn voronoi_fracture(
    mesh: &PolyMesh,
    sites: &[[f32; 3]],
    inner_mat_id: Option<u16>,
) -> Result<FractureResult, String> {
    if sites.len() < 2 {
        return Err("[CHECK] voronoi_fracture needs >= 2 sites".into());
    }
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("[CHECK] voronoi_fracture: empty mesh".into());
    }
    let site_v: Vec<Vec3> = sites.iter().map(|s| Vec3::from_array(*s)).collect();
    // Source triangles with material ids.
    let mut src: Vec<Poly> = Vec::new();
    for fi in 0..mesh.faces.len() {
        let f = &mesh.faces[fi];
        for tri in mesh.triangulate_face(fi) {
            let pts: Vec<Vec3> = tri
                .iter()
                .map(|&vi| {
                    let v = mesh.verts[vi];
                    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
                })
                .collect();
            src.push(Poly { pts, mat_id: f.mat_id });
        }
    }
    let mut fragments: Vec<PolyMesh> = Vec::new();
    let mut frag_sites: Vec<usize> = Vec::new();
    // Cap boundary points per (i,j) pair collected from cell i polygons.
    let mut cap_points: BTreeMap<(usize, usize), Vec<Vec3>> = BTreeMap::new();
    for i in 0..site_v.len() {
        let mut polys: Vec<Poly> = Vec::new();
        for p0 in &src {
            let mut poly = p0.pts.clone();
            for j in 0..site_v.len() {
                if j == i {
                    continue;
                }
                let mid = (site_v[i] + site_v[j]) * 0.5;
                let dir = site_v[j] - site_v[i];
                poly = clip_polygon(&poly, mid, dir);
                if poly.is_empty() {
                    break;
                }
            }
            if poly.len() >= 3 && poly_area(&poly) > 1e-12 {
                polys.push(Poly { pts: poly, mat_id: p0.mat_id });
            }
        }
        if polys.is_empty() {
            continue;
        }
        // Collect cap boundary points: vertices lying on bisector planes.
        for p in &polys {
            for j in 0..site_v.len() {
                if j == i {
                    continue;
                }
                let mid = (site_v[i] + site_v[j]) * 0.5;
                let dir = site_v[j] - site_v[i];
                let dl = dir.length().max(1e-12);
                for &v in &p.pts {
                    if ((v - mid).dot(dir) / dl).abs() < 1e-4 {
                        cap_points.entry((i, j)).or_default().push(v);
                    }
                }
            }
        }
        fragments.push(build_fragment(&polys, mesh));
        frag_sites.push(i);
    }
    // Caps: fan triangulate ordered boundary points per shared pair.
    let mut adjacency: Vec<(usize, usize)> = Vec::new();
    if let Some(inner_id) = inner_mat_id {
        let site_to_frag: BTreeMap<usize, usize> = frag_sites
            .iter()
            .enumerate()
            .map(|(fi, &si)| (si, fi))
            .collect();
        let mut done_pairs: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
        for ((i, j), pts) in &cap_points {
            let key = (*i).min(*j);
            let key2 = (*i).max(*j);
            if !done_pairs.insert((key, key2)) {
                continue;
            }
            let (Some(&fi), Some(&fj)) = (site_to_frag.get(i), site_to_frag.get(j)) else {
                continue;
            };
            let mut uniq: Vec<Vec3> = Vec::new();
            for &p in pts {
                if !uniq.iter().any(|q| q.distance_squared(p) < 1e-10) {
                    uniq.push(p);
                }
            }
            if uniq.len() < 3 {
                continue;
            }
            // Order around centroid in the interface plane.
            let centroid: Vec3 = uniq.iter().sum::<Vec3>() / uniq.len() as f32;
            let n = (site_v[*j] - site_v[*i]).normalize_or_zero();
            let u = if n.y.abs() < 0.9 { Vec3::Y.cross(n).normalize_or_zero() } else { Vec3::X.cross(n).normalize_or_zero() };
            let w = n.cross(u).normalize_or_zero();
            uniq.sort_by(|a, b| {
                let aa = (a - centroid).dot(u).atan2((a - centroid).dot(w));
                let bb = (b - centroid).dot(u).atan2((b - centroid).dot(w));
                aa.total_cmp(&bb)
            });
            // Add centroid vertex + fan faces to both fragments.
            for &frag_idx in &[fi, fj] {
                let frag = &mut fragments[frag_idx];
                let ci = frag.verts.len();
                frag.verts.push(geometry::core::math::Vec3::new(
                    centroid.x as f64,
                    centroid.y as f64,
                    centroid.z as f64,
                ));
                let mut idx_map: std::collections::HashMap<(i64, i64, i64), usize> = std::collections::HashMap::new();
                for (vi, v) in frag.verts.iter().enumerate() {
                    idx_map.insert(
                        ((v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64),
                        vi,
                    );
                }
                let key3 = |p: Vec3| ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64, (p.z * 1e5).round() as i64);
                let ring: Vec<usize> = uniq
                    .iter()
                    .map(|&p| {
                        if let Some(&vi) = idx_map.get(&key3(p)) {
                            vi
                        } else {
                            let vi = frag.verts.len();
                            frag.verts.push(geometry::core::math::Vec3::new(p.x as f64, p.y as f64, p.z as f64));
                            idx_map.insert(key3(p), vi);
                            vi
                        }
                    })
                    .collect();
                for k in 0..ring.len() {
                    let a = ring[k];
                    let b = ring[(k + 1) % ring.len()];
                    frag.add_face([ci, a, b].as_slice(), 0, None);
                    if let Some(last) = frag.faces.last_mut() {
                        last.mat_id = inner_id;
                    }
                }
            }
            adjacency.push((fi, fj));
        }
    }
    Ok(FractureResult { fragments, adjacency })
}

fn build_fragment(polys: &[Poly], template: &PolyMesh) -> PolyMesh {
    let mut out = template.clone();
    out.verts.clear();
    out.faces.clear();
    out.materials = template.materials.clone();
    let mut idx_map: std::collections::HashMap<(i64, i64, i64), usize> = std::collections::HashMap::new();
    let mut vert_idx = |out: &mut PolyMesh, p: Vec3, idx_map: &mut std::collections::HashMap<(i64, i64, i64), usize>| -> usize {
        let key = ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64, (p.z * 1e5).round() as i64);
        if let Some(&vi) = idx_map.get(&key) {
            return vi;
        }
        let vi = out.verts.len();
        out.verts.push(geometry::core::math::Vec3::new(p.x as f64, p.y as f64, p.z as f64));
        idx_map.insert(key, vi);
        vi
    };
    for p in polys {
        if p.pts.len() < 3 {
            continue;
        }
        let ring: Vec<usize> = p.pts.iter().map(|&pt| vert_idx(&mut out, pt, &mut idx_map)).collect();
        for k in 1..ring.len() - 1 {
            let fi = out.add_face([ring[0], ring[k], ring[k + 1]].as_slice(), 0, None);
            out.faces[fi].mat_id = p.mat_id;
        }
    }
    out
}

/// K-SIM9 glue network: Fixed constraints between adjacent fragments with
/// the given break threshold (impulse proxy units of the Jolt solver).
pub fn glue_fragments(
    world: &mut crate::core::sim::jolt_physics::JoltPhysicsSystem,
    bodies: &[crate::core::sim::jolt_physics::JoltBodyId],
    adjacency: &[(usize, usize)],
    break_threshold: f32,
) -> usize {
    let mut created = 0usize;
    for &(i, j) in adjacency {
        let (Some(&a), Some(&b)) = (bodies.get(i), bodies.get(j)) else {
            continue;
        };
        let (pa, ra) = world.body(a).map(|b| (b.position, b.rotation)).unwrap_or((glam::Vec3::ZERO, glam::Quat::IDENTITY));
        let (pb, rb) = world.body(b).map(|b| (b.position, b.rotation)).unwrap_or((glam::Vec3::ZERO, glam::Quat::IDENTITY));
        let mid = (pa + pb) * 0.5;
        world.add_constraint(crate::core::sim::jolt_physics::JoltConstraint::Fixed {
            body_a: a,
            body_b: b,
            anchor_a: ra.inverse() * (mid - pa),
            anchor_b: rb.inverse() * (mid - pb),
            rel_rot: ra.inverse() * rb,
            break_threshold,
            disable_linked_collisions: true,
            override_iterations: 0,
        });
        created += 1;
    }
    created
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_box;

    #[test]
    fn kmot_sim9_voronoi_fracture_splits_box_with_caps() {
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let sites = [[-0.5f32, 0.0, 0.0], [0.5, 0.0, 0.0]];
        let res = voronoi_fracture(&mesh, &sites, Some(7)).unwrap();
        assert_eq!(res.fragments.len(), 2, "two sites must yield two fragments");
        assert_eq!(res.adjacency.len(), 1, "fragments share one cap interface");
        for frag in &res.fragments {
            assert!(!frag.faces.is_empty());
            let has_inner = frag.faces.iter().any(|f| f.mat_id == 7);
            assert!(has_inner, "fragment must carry inner cap material faces");
            let _ = frag.verts.iter().map(|v| v.x.abs()).fold(0.0f64, f64::max);
            assert!(frag.verts.iter().all(|v| v.is_finite() && v.x.abs() <= 1.01));
        }
        // Left fragment stays on x<=0 side (bisector at x=0), right on x>=0.
        let lmax = res.fragments[0].verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        let rmin = res.fragments[1].verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!(lmax <= 1e-4 && rmin >= -1e-4, "bisector split at x=0: lmax={lmax} rmin={rmin}");
    }
}
