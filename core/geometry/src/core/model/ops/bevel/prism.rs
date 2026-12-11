//! Z-prism footprint extraction and exact vertical/rim bevel strategies.
use super::super::*;

use super::poly2d::{
    inset_ccw_poly, loops_disjoint_and_contained, max_safe_poly_inset, min_poly_clearance_2d,
    poly_has_self_intersection_2d, simplify_collinear_2d,
};

pub(crate) struct ZPrismFootprint {
    pub(crate) z0: f64,
    pub(crate) z1: f64,
    pub(crate) outer: Vec<(f64, f64)>,
    pub(crate) holes: Vec<Vec<(f64, f64)>>,
}

/// Extract the 2D footprint if `mesh` is a watertight axis-aligned Z-prism
/// (possibly with triangulated caps and up to 32 inner through-holes).
pub(crate) fn extract_z_prism_footprint(mesh: &PolyMesh) -> Option<ZPrismFootprint> {
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return None;
    }
    let z0 = bb.min.z;
    let z1 = bb.max.z;
    let h = z1 - z0;
    if h < 1e-9 {
        return None;
    }
    let z_tol = (1e-4 * h).max(1e-9);

    let mut top_faces: Vec<usize> = Vec::new();
    let mut bot_count = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() < 3 {
            return None;
        }
        let all_top = f
            .verts
            .iter()
            .all(|&vi| (mesh.verts[vi].z - z1).abs() < z_tol);
        let all_bot = f
            .verts
            .iter()
            .all(|&vi| (mesh.verts[vi].z - z0).abs() < z_tol);
        let fnrm = mesh.face_normal(fi);
        if all_top && (fnrm.z > 0.99 || fnrm.len_sq() < 1e-12) {
            top_faces.push(fi);
        } else if all_bot && (fnrm.z < -0.99 || fnrm.len_sq() < 1e-12) {
            bot_count += 1;
        } else {
            let vertical_face = fnrm.z.abs() < 0.02 || fnrm.len_sq() < 1e-12;
            let verts_on_caps = f.verts.iter().all(|&vi| {
                (mesh.verts[vi].z - z0).abs() < z_tol || (mesh.verts[vi].z - z1).abs() < z_tol
            });
            if !vertical_face || !verts_on_caps {
                return None;
            }
        }
    }
    if top_faces.is_empty() || bot_count == 0 {
        return None;
    }

    let mut top_dir: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &top_faces {
        let fv = &mesh.faces[fi].verts;
        let k = fv.len();
        for i in 0..k {
            let u = fv[i];
            let v = fv[(i + 1) % k];
            if u != v {
                top_dir.insert((u, v));
            }
        }
    }

    let mut next_v: HashMap<usize, usize> = HashMap::new();
    for &(u, v) in &top_dir {
        if !top_dir.contains(&(v, u)) && next_v.insert(u, v).is_some() {
            return None; // non-manifold boundary pinch on top cap
        }
    }
    if next_v.is_empty() {
        return None;
    }

    let mut starts: Vec<usize> = next_v.keys().copied().collect();
    starts.sort_unstable();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut outer_ccw: Option<Vec<(f64, f64)>> = None;
    let mut holes_cw: Vec<Vec<(f64, f64)>> = Vec::new();
    let rel_eps = 1e-7;

    for s in starts {
        if visited.contains(&s) {
            continue;
        }
        let mut loop_v = Vec::new();
        let mut cur = s;
        while !visited.contains(&cur) {
            visited.insert(cur);
            loop_v.push((mesh.verts[cur].x, mesh.verts[cur].y));
            cur = *next_v.get(&cur)?;
        }
        if cur != s {
            return None;
        }
        let simp = simplify_collinear_2d(&loop_v, rel_eps);
        if simp.len() < 3 {
            return None;
        }
        let area = poly_area_2d(&simp);
        if area > 1e-12 {
            if outer_ccw.is_some() {
                return None; // multiple disconnected islands
            }
            outer_ccw = Some(simp);
        } else if area < -1e-12 {
            holes_cw.push(simp);
        } else {
            return None;
        }
    }

    if holes_cw.len() > 32 {
        return None;
    }
    let outer = outer_ccw?;
    Some(ZPrismFootprint {
        z0,
        z1,
        outer,
        holes: holes_cw,
    })
}

/// Exact 2D corner-fillet + Z-extrusion for vertical edges of an axis-aligned Z-prism/box
/// (including triangulated prisms and prisms with inner through-holes).
/// Match faces of `dst` against candidate curved analytic surfaces (exact vertex distance +
/// normal agreement) and assign one deduplicated `SurfaceRef` per matching candidate.
pub(crate) fn tag_matching_curved_surfaces(
    dst: &mut PolyMesh,
    candidates: &[(AnalyticSurface, bool)],
) {
    if candidates.is_empty() || dst.faces.is_empty() {
        return;
    }
    let bb = dst.aabb();
    if !bb.is_valid() {
        return;
    }
    let tol = 1e-4 * bb.size().len().max(1.0);
    let mut assigned_ids: Vec<Option<u32>> = vec![None; candidates.len()];
    for fi in 0..dst.faces.len() {
        let fnrm = dst.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let c = dst.face_centroid(fi);
        for (ci, &(surf, same_sense)) in candidates.iter().enumerate() {
            if !surf.is_valid() {
                continue;
            }
            let n_surf = surf.oriented_normal(c, same_sense);
            if fnrm.dot(n_surf) < 0.85 {
                continue;
            }
            let all_on = dst.faces[fi]
                .verts
                .iter()
                .all(|&vi| surf.signed_distance(dst.verts[vi]).abs() <= tol);
            if all_on {
                let sid = match assigned_ids[ci] {
                    Some(id) => id,
                    None => {
                        let id = dst.add_surface(surf);
                        assigned_ids[ci] = Some(id);
                        id
                    }
                };
                dst.faces[fi].surface = Some(SurfaceRef::new(sid, same_sense));
                break;
            }
        }
    }
}

/// Tag all remaining untagged planar faces of `dst` with exact [`AnalyticSurface::Plane`] entries.
pub(crate) fn tag_untagged_planar_faces(dst: &mut PolyMesh) {
    for fi in 0..dst.faces.len() {
        if dst.faces[fi].surface.is_some() {
            continue;
        }
        let n = dst.face_normal(fi);
        if n.len_sq() < 0.5 || dst.faces[fi].verts.len() < 3 {
            continue;
        }
        let p0 = dst.verts[dst.faces[fi].verts[0]];
        let max_dev = dst.faces[fi]
            .verts
            .iter()
            .map(|&vi| (dst.verts[vi] - p0).dot(n).abs())
            .fold(0.0_f64, f64::max);
        if max_dev <= 1e-6 {
            let sid = dst.add_surface(AnalyticSurface::plane(p0, n));
            dst.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
}

/// Collect unique `(Cylinder, same_sense)` pairs present on `mesh`'s faces for Z-aligned cylinders.
pub(crate) fn collect_z_cylinder_surfaces(mesh: &PolyMesh) -> Vec<(AnalyticSurface, bool)> {
    let mut out: Vec<(AnalyticSurface, bool)> = Vec::new();
    let mut seen: Vec<(u32, bool)> = Vec::new();
    for f in &mesh.faces {
        if let Some(sr) = f.surface {
            if seen.contains(&(sr.id, sr.same_sense)) {
                continue;
            }
            if let Some(&surf) = mesh.surfaces.get(sr.id as usize) {
                if let AnalyticSurface::Cylinder { axis, .. } = surf {
                    if axis.z.abs() > 1.0 - 1e-7 {
                        seen.push((sr.id, sr.same_sense));
                        out.push((surf, sr.same_sense));
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn try_bevel_vertical_prism(
    mesh: &PolyMesh,
    radius: f64,
    segments: usize,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let ZPrismFootprint {
        z0,
        z1,
        outer: poly,
        holes,
    } = extract_z_prism_footprint(mesh)?;
    let n = poly.len();
    let mut rounded: Vec<(f64, f64)> = Vec::with_capacity(n * (segments + 1));
    let mut fillet_cyls: Vec<(AnalyticSurface, bool)> = Vec::new();
    let z_mid = 0.5 * (z0 + z1);
    let cos_sharp_thresh = 20.0_f64.to_radians().cos();
    let mut beveled_any = false;
    let mut min_clamped_d: Option<f64> = None;

    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (prev.0 - curr.0, prev.1 - curr.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1);
        let l2 = e2.0.hypot(e2.1);
        if l1 < 1e-6 || l2 < 1e-6 {
            return None;
        }
        let u1 = (e1.0 / l1, e1.1 / l1);
        let u2 = (e2.0 / l2, e2.1 / l2);
        // Skip nearly straight / smooth-curve vertices (turning angle < 20 deg)
        let cos_turn = -(u1.0 * u2.0 + u1.1 * u2.1);
        if cos_turn > cos_sharp_thresh {
            rounded.push(curr);
            continue;
        }
        beveled_any = true;

        let d = radius.min(l1 * 0.45).min(l2 * 0.45);
        if d < radius - 1e-9 {
            min_clamped_d = Some(min_clamped_d.map_or(d, |m| m.min(d)));
        }
        let p_start = (curr.0 + u1.0 * d, curr.1 + u1.1 * d);
        let p_end = (curr.0 + u2.0 * d, curr.1 + u2.1 * d);

        if segments == 1 {
            rounded.push(p_start);
            rounded.push(p_end);
        } else {
            // Circular fillet tangent to both edges at p_start and p_end
            let dot = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-0.999, 0.999);
            let half_angle = dot.acos() * 0.5;
            let tan_half = half_angle.tan();
            let arc_r = d * tan_half;
            // Bisector direction pointing inward
            let bis = (u1.0 + u2.0, u1.1 + u2.1);
            let bl = bis.0.hypot(bis.1);
            if bl < 1e-6 {
                rounded.push(p_start);
                rounded.push(p_end);
                continue;
            }
            let dist_c = d / half_angle.cos();
            let center = (
                curr.0 + (bis.0 / bl) * dist_c,
                curr.1 + (bis.1 / bl) * dist_c,
            );
            if segments >= 3 && arc_r > 1e-7 {
                // CCW outer loop: convex corner turns left (`u2 × u1 > 0`), concave turns right.
                let cross_z = u2.0 * u1.1 - u2.1 * u1.0;
                let same_sense = cross_z >= 0.0;
                fillet_cyls.push((
                    AnalyticSurface::cylinder(Vec3::new(center.0, center.1, z_mid), Vec3::Z, arc_r),
                    same_sense,
                ));
            }
            let a0 = (p_start.1 - center.1).atan2(p_start.0 - center.0);
            let mut a1 = (p_end.1 - center.1).atan2(p_end.0 - center.0);
            let mut da = a1 - a0;
            while da > PI {
                da -= 2.0 * PI;
            }
            while da < -PI {
                da += 2.0 * PI;
            }
            a1 = a0 + da;
            for s in 0..=segments {
                let t = (s as f64) / (segments as f64);
                let a = a0 + (a1 - a0) * t;
                rounded.push((center.0 + arc_r * a.cos(), center.1 + arc_r * a.sin()));
            }
        }
    }
    if !beveled_any {
        return None;
    }
    let rounded = simplify_collinear_2d(&rounded, 1e-8);
    if rounded.len() < 3 || poly_has_self_intersection_2d(&rounded) {
        return None;
    }
    for hole in &holes {
        if !loops_disjoint_and_contained(&rounded, hole) {
            return None;
        }
    }
    let mut res = if holes.is_empty() {
        make_extrude_2d(&rounded, z0, z1, op_id).ok()?
    } else {
        make_extrude_2d_with_holes(&rounded, &holes, z0, z1, op_id).ok()?
    };
    // Preserve exact analytic cylinders on both newly filleted corners (segs >= 3) and inherited
    // vertical cylindrical walls/bores from the source mesh.
    fillet_cyls.extend(collect_z_cylinder_surfaces(mesh));
    tag_matching_curved_surfaces(&mut res, &fillet_cyls);
    res.tag_all_faces("bevel");
    if mesh.materials.len() == 1 {
        res.assign_material(mesh.materials[0].clone(), None);
    } else if mesh.materials.len() > 1 {
        transfer_face_materials(mesh, &mut res);
    }
    res.smooth_angle_deg = mesh.smooth_angle_deg;
    res.weighted_normals = mesh.weighted_normals;
    Some((res, min_clamped_d))
}

/// Give every face of `dst` (rebuilt from `src`, e.g. a re-extruded prism) the material of the
/// closest `src` face facing the same way (#173: vertical bevel dropped per-face materials).
pub(crate) fn transfer_face_materials(src: &PolyMesh, dst: &mut PolyMesh) {
    dst.materials = src.materials.clone();
    let info = |m: &PolyMesh, fi: usize| -> (Vec3, Vec3) {
        let f = &m.faces[fi];
        let mut c = Vec3::ZERO;
        for &v in &f.verts {
            c += m.verts[v];
        }
        (c / f.verts.len().max(1) as f64, m.face_normal(fi))
    };
    let src_info: Vec<(Vec3, Vec3, u16)> = (0..src.faces.len())
        .map(|fi| {
            let (c, n) = info(src, fi);
            (c, n, src.faces[fi].mat_id)
        })
        .collect();
    for fi in 0..dst.faces.len() {
        let (c, n) = info(dst, fi);
        let mut best: Option<(f64, u16)> = None;
        for &(sc, sn, mid) in &src_info {
            // Prefer faces facing the same way; break ties by distance.
            let facing = n.dot(sn);
            if facing < 0.5 {
                continue;
            }
            let d = (sc - c).len_sq() * (2.0 - facing);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, mid));
            }
        }
        if let Some((_, mid)) = best {
            dst.faces[fi].mat_id = mid;
        }
    }
}

type ZPrismRing = (Vec<(f64, f64)>, f64);
type TaggedZPrismRing<'a> = (Vec<(f64, f64)>, f64, &'a str);

/// Extract ordered horizontal rings `(poly_xy, z)` from bottom face to top face on a Z-prism
/// (including prisms that already have a top or bottom bevel!). Returns `None` if mesh is not a layered Z-prism.
pub(crate) fn extract_z_prism_rings(
    mesh: &PolyMesh,
    bot_fi: usize,
    top_fi: usize,
    z_tol: f64,
) -> Option<Vec<ZPrismRing>> {
    let bot_raw = &mesh.faces[bot_fi].verts;
    let top_raw = &mesh.faces[top_fi].verts;
    let n = bot_raw.len();
    if n < 3 || top_raw.len() != n {
        return None;
    }
    // Bottom face normal points -Z, so reversing gives CCW order looking from +Z
    let mut cur_ring: Vec<usize> = bot_raw.iter().rev().copied().collect();
    let mut visited_faces = vec![false; mesh.faces.len()];
    visited_faces[bot_fi] = true;
    visited_faces[top_fi] = true;

    // Build fast edge -> incident faces lookup
    let adj = mesh.build_adjacency();
    let mut rings: Vec<(Vec<(f64, f64)>, f64)> = Vec::new();
    let ring_to_xy_z = |ring: &[usize]| -> Option<(Vec<(f64, f64)>, f64)> {
        let z = mesh.verts[ring[0]].z;
        let mut pts = Vec::with_capacity(ring.len());
        for &vi in ring {
            let p = mesh.verts[vi];
            if (p.z - z).abs() > z_tol {
                return None;
            }
            pts.push((p.x, p.y));
        }
        Some((pts, z))
    };
    rings.push(ring_to_xy_z(&cur_ring)?);

    let top_set: HashSet<usize> = top_raw.iter().copied().collect();
    for _step in 0..64 {
        if cur_ring.iter().all(|v| top_set.contains(v)) {
            break;
        }
        let mut next_ring = vec![usize::MAX; n];
        for j in 0..n {
            let u = cur_ring[j];
            let v = cur_ring[(j + 1) % n];
            let inc = adj.edge_faces.get(&edge_key(u, v))?;
            let quad_fi = *inc.iter().find(|&&fi| !visited_faces[fi])?;
            let qv = &mesh.faces[quad_fi].verts;
            if qv.len() != 4 {
                return None;
            }
            // Find the edge opposite to (u, v) in quad `qv`
            let pos_u = qv.iter().position(|&x| x == u)?;
            let pos_v = qv.iter().position(|&x| x == v)?;
            let (u_up, v_up) = if (pos_u + 1) % 4 == pos_v {
                (qv[(pos_u + 3) % 4], qv[(pos_v + 1) % 4])
            } else if (pos_v + 1) % 4 == pos_u {
                (qv[(pos_u + 1) % 4], qv[(pos_v + 3) % 4])
            } else {
                return None;
            };
            if next_ring[j] != usize::MAX && next_ring[j] != u_up {
                return None;
            }
            next_ring[j] = u_up;
            let nj = (j + 1) % n;
            if next_ring[nj] != usize::MAX && next_ring[nj] != v_up {
                return None;
            }
            next_ring[nj] = v_up;
        }
        if next_ring.contains(&usize::MAX) {
            return None;
        }
        // Mark strip quads visited
        for j in 0..n {
            let u = cur_ring[j];
            let v = cur_ring[(j + 1) % n];
            if let Some(inc) = adj.edge_faces.get(&edge_key(u, v)) {
                for &fi in inc {
                    visited_faces[fi] = true;
                }
            }
        }
        rings.push(ring_to_xy_z(&next_ring)?);
        cur_ring = next_ring;
    }
    if rings.len() < 2 || !cur_ring.iter().all(|v| top_set.contains(v)) {
        return None;
    }
    Some(rings)
}

/// Exact top and/or bottom perimeter bevel on a Z-prism (box, hex prism, cylinder, etc.).
/// Preserves any existing bevel on the opposite rim so chained `bevel(top_rim) | bevel(bottom_rim)`
/// produces exact, non-shrinking geometry identical to `bevel(outer_rim)`.
pub(crate) fn try_bevel_z_rims(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    do_top: bool,
    do_bot: bool,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let bb = mesh.aabb();
    let z0 = bb.min.z;
    let z1 = bb.max.z;
    let h = z1 - z0;
    if h < 1e-9 {
        return None;
    }
    let z_tol = (1e-4 * h).max(1e-9);
    let xy_tol = (1e-5 * bb.size().x.max(bb.size().y)).max(1e-9);
    let top_faces: Vec<usize> = (0..mesh.faces.len())
        .filter(|&fi| {
            mesh.face_normal(fi).z > 0.99 && (mesh.face_centroid(fi).z - z1).abs() < z_tol
        })
        .collect();
    let bot_faces: Vec<usize> = (0..mesh.faces.len())
        .filter(|&fi| {
            mesh.face_normal(fi).z < -0.99 && (mesh.face_centroid(fi).z - z0).abs() < z_tol
        })
        .collect();
    if top_faces.len() != 1 || bot_faces.len() != 1 {
        return try_bevel_z_rims_footprint(mesh, width, segments, do_top, do_bot, op_id);
    }

    let Some(existing) = extract_z_prism_rings(mesh, bot_faces[0], top_faces[0], z_tol) else {
        return try_bevel_z_rims_footprint(mesh, width, segments, do_top, do_bot, op_id);
    };
    let n = existing[0].0.len();
    let k = existing.len();

    // Helper: check if two consecutive rings have identical XY (i.e. a vertical side wall)
    let is_same_xy = |a: &[(f64, f64)], b: &[(f64, f64)]| -> bool {
        a.iter()
            .zip(b.iter())
            .all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < xy_tol)
    };

    // Build final ring stack `(poly_xy, z, tag_from_prev)` preserving untouched ends!
    let mut final_rings: Vec<TaggedZPrismRing<'_>> = Vec::new();

    // Determine vertical span available at bottom & top, AND clamp against 2D cap XY inradius!
    let bot_avail = existing[1].1 - existing[0].1;
    let top_avail = existing[k - 1].1 - existing[k - 2].1;
    let bot_is_vert = is_same_xy(&existing[0].0, &existing[1].0);
    let top_is_vert = is_same_xy(&existing[k - 2].0, &existing[k - 1].0);
    let bot_xy_max = max_safe_poly_inset(&existing[0].0);
    let top_xy_max = max_safe_poly_inset(&existing[k - 1].0);

    // If k == 2 and both ends requested, share available height symmetrically
    let (w_bot, w_top) = if k == 2 && do_top && do_bot {
        let w = width.min(h * 0.45).min(bot_xy_max).min(top_xy_max);
        (w, w)
    } else {
        let wb = width.min(bot_avail * 0.9).min(bot_xy_max);
        let wt = width.min(top_avail * 0.9).min(top_xy_max);
        (wb, wt)
    };

    let mut clamped_w: Option<f64> = None;
    if do_bot && bot_is_vert && w_bot < width - 1e-9 {
        clamped_w = Some(clamped_w.map_or(w_bot, |m| m.min(w_bot)));
    }
    if do_top && top_is_vert && w_top < width - 1e-9 {
        clamped_w = Some(clamped_w.map_or(w_top, |m| m.min(w_top)));
    }

    // Bottom end
    if do_bot && bot_is_vert && w_bot > 1e-7 {
        let base_poly = &existing[0].0;
        for s in 0..=segments {
            let t = (s as f64) / (segments as f64); // 0 = bottom cap inner, 1 = side start
            let (ins, dz) = if segments == 1 {
                (w_bot * (1.0 - t), w_bot * t)
            } else {
                let a = t * PI * 0.5;
                (w_bot * (1.0 - a.sin()), w_bot * (1.0 - a.cos()))
            };
            final_rings.push((inset_ccw_poly(base_poly, ins), z0 + dz, "bevel"));
        }
    } else {
        final_rings.push((existing[0].0.clone(), existing[0].1, "side"));
    }

    // Middle untouched rings (preserving any existing bevel on top or bottom!)
    for idx in 1..(k - 1) {
        let tag = if is_same_xy(&existing[idx - 1].0, &existing[idx].0) {
            "side"
        } else {
            "bevel"
        };
        final_rings.push((existing[idx].0.clone(), existing[idx].1, tag));
    }

    // Top end
    if do_top && top_is_vert && w_top > 1e-7 {
        let top_poly = &existing[k - 1].0;
        for s in 0..=segments {
            let t = (s as f64) / (segments as f64); // 0 = side end, 1 = top cap inner
            let (ins, dz) = if segments == 1 {
                (w_top * t, w_top * (1.0 - t))
            } else {
                let a = t * PI * 0.5;
                (w_top * (1.0 - a.cos()), w_top * (1.0 - a.sin()))
            };
            let tag = if s == 0 { "side" } else { "bevel" };
            final_rings.push((inset_ccw_poly(top_poly, ins), z1 - dz, tag));
        }
    } else {
        let tag = if is_same_xy(&existing[k - 2].0, &existing[k - 1].0) {
            "side"
        } else {
            "bevel"
        };
        final_rings.push((existing[k - 1].0.clone(), existing[k - 1].1, tag));
    }

    // Deduplicate consecutive rings at virtually identical Z & XY
    let mut clean_rings: Vec<TaggedZPrismRing<'_>> = Vec::with_capacity(final_rings.len());
    for r in final_rings {
        if let Some(prev) = clean_rings.last() {
            if (prev.1 - r.1).abs() < 1e-7 && is_same_xy(&prev.0, &r.0) {
                continue;
            }
        }
        clean_rings.push(r);
    }

    let mut m = PolyMesh::new();
    m.materials = mesh.materials.clone();
    m.smooth_angle_deg = mesh.smooth_angle_deg;
    m.weighted_normals = mesh.weighted_normals;
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(clean_rings.len());
    for (p2, z, _) in &clean_rings {
        let mut ring = Vec::with_capacity(n);
        for &(x, y) in p2 {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }

    // Bottom cap
    let bot_rev: SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
    m.add_face(bot_rev, op_id, Some("bottom"));
    // Side & bevel quad strips
    for i in 0..(rings.len() - 1) {
        let tag = clean_rings[i + 1].2;
        for j in 0..n {
            let nj = (j + 1) % n;
            m.add_face(
                smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                op_id,
                Some(tag),
            );
        }
    }
    // Top cap
    let top_f: SmallVec<[usize; 4]> = rings
        .last()
        .expect("prism bevel produces at least two rings")
        .iter()
        .copied()
        .collect();
    m.add_face(top_f, op_id, Some("top"));
    m.ensure_outward_winding();
    let mut rim_cands = collect_z_cylinder_surfaces(mesh);
    if segments == 1 {
        let mut cones_to_snap: Vec<(Vec3, f64, f64)> = Vec::new();
        for &(surf, ss) in &rim_cands.clone() {
            if ss {
                if let AnalyticSurface::Cylinder { origin, radius, .. } = surf {
                    if do_top && top_is_vert && w_top > 1e-7 && radius > w_top + 1e-7 {
                        cones_to_snap.push((origin, z1, radius - w_top));
                        rim_cands.push((
                            AnalyticSurface::cone(
                                Vec3::new(origin.x, origin.y, z1),
                                -Vec3::Z,
                                radius - w_top,
                                std::f64::consts::FRAC_PI_4,
                            ),
                            true,
                        ));
                    }
                    if do_bot && bot_is_vert && w_bot > 1e-7 && radius > w_bot + 1e-7 {
                        cones_to_snap.push((origin, z0, radius - w_bot));
                        rim_cands.push((
                            AnalyticSurface::cone(
                                Vec3::new(origin.x, origin.y, z0),
                                Vec3::Z,
                                radius - w_bot,
                                std::f64::consts::FRAC_PI_4,
                            ),
                            true,
                        ));
                    }
                }
            }
        }
        // Snap miter-drifted circular chamfer rings (`r_miter = R - w*sec(pi/N)`) to exact `R - w`.
        for (origin, z_cap, r_target) in cones_to_snap {
            for v in &mut m.verts {
                if (v.z - z_cap).abs() < 1e-6 {
                    let dx = v.x - origin.x;
                    let dy = v.y - origin.y;
                    let r = dx.hypot(dy);
                    if r > 1e-9 && (r - r_target).abs() < 0.05 * r_target {
                        v.x = origin.x + dx * (r_target / r);
                        v.y = origin.y + dy * (r_target / r);
                    }
                }
            }
        }
    }
    tag_matching_curved_surfaces(&mut m, &rim_cands);
    tag_untagged_planar_faces(&mut m);
    Some((m, clamped_w))
}

/// Exact top and/or bottom outer-rim bevel on an axis-aligned Z-prism with triangulated caps
/// and/or inner through-holes (e.g. a holed disc or plate after `cut()`).
pub(crate) fn try_bevel_z_rims_footprint(
    mesh: &PolyMesh,
    width: f64,
    segments: usize,
    do_top: bool,
    do_bot: bool,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let ZPrismFootprint {
        z0,
        z1,
        outer,
        holes,
    } = extract_z_prism_footprint(mesh)?;
    let h = z1 - z0;
    if h < 1e-9 || outer.len() < 3 {
        return None;
    }

    let z_max = if do_top && do_bot { h * 0.45 } else { h * 0.9 };
    let mut xy_max = max_safe_poly_inset(&outer);
    for hole in &holes {
        let clr = min_poly_clearance_2d(&outer, hole);
        if clr.is_finite() {
            xy_max = xy_max.min(clr * 0.85);
        }
    }
    let mut w = width.min(z_max).min(xy_max);
    if w <= 1e-7 {
        return None;
    }

    // Ensure the inset outer loop stays simple and strictly encloses every through-hole.
    let mut inset_ok = false;
    for _ in 0..6 {
        let inset_outer = inset_ccw_poly(&outer, w);
        if !poly_has_self_intersection_2d(&inset_outer)
            && holes
                .iter()
                .all(|hole| loops_disjoint_and_contained(&inset_outer, hole))
        {
            inset_ok = true;
            break;
        }
        w *= 0.5;
        if w <= 1e-7 {
            break;
        }
    }
    if !inset_ok {
        return None;
    }

    let clamped_w = if w < width - 1e-9 { Some(w) } else { None };
    let xy_tol = (1e-5 * mesh.aabb().size().x.max(mesh.aabb().size().y)).max(1e-9);
    let is_same_xy = |a: &[(f64, f64)], b: &[(f64, f64)]| -> bool {
        a.iter()
            .zip(b.iter())
            .all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < xy_tol)
    };

    let mut final_rings: Vec<TaggedZPrismRing<'_>> = Vec::new();
    if do_bot {
        for s in 0..=segments {
            let t = (s as f64) / (segments as f64);
            let (ins, dz) = if segments == 1 {
                (w * (1.0 - t), w * t)
            } else {
                let a = t * PI * 0.5;
                (w * (1.0 - a.sin()), w * (1.0 - a.cos()))
            };
            final_rings.push((inset_ccw_poly(&outer, ins), z0 + dz, "bevel"));
        }
    } else {
        final_rings.push((outer.clone(), z0, "side"));
    }

    if do_top {
        for s in 0..=segments {
            let t = (s as f64) / (segments as f64);
            let (ins, dz) = if segments == 1 {
                (w * t, w * (1.0 - t))
            } else {
                let a = t * PI * 0.5;
                (w * (1.0 - a.cos()), w * (1.0 - a.sin()))
            };
            let tag = if s == 0 { "side" } else { "bevel" };
            final_rings.push((inset_ccw_poly(&outer, ins), z1 - dz, tag));
        }
    } else {
        final_rings.push((outer.clone(), z1, "side"));
    }

    let mut clean_rings: Vec<TaggedZPrismRing<'_>> = Vec::with_capacity(final_rings.len());
    for r in final_rings {
        if let Some(prev) = clean_rings.last() {
            if (prev.1 - r.1).abs() < 1e-7 && is_same_xy(&prev.0, &r.0) {
                continue;
            }
        }
        clean_rings.push(r);
    }
    if clean_rings.len() < 2 {
        return None;
    }

    let mut m = PolyMesh::new();
    m.materials = mesh.materials.clone();
    m.smooth_angle_deg = mesh.smooth_angle_deg;
    m.weighted_normals = mesh.weighted_normals;
    let n = outer.len();

    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(clean_rings.len());
    for (p2, z, _) in &clean_rings {
        let mut ring = Vec::with_capacity(n);
        for &(x, y) in p2 {
            ring.push(m.add_vert(Vec3::new(x, y, *z)));
        }
        rings.push(ring);
    }

    // Outer side & bevel quad strips
    for i in 0..(rings.len() - 1) {
        let tag = clean_rings[i + 1].2;
        for j in 0..n {
            let nj = (j + 1) % n;
            m.add_face(
                smallvec![rings[i][j], rings[i][nj], rings[i + 1][nj], rings[i + 1][j]],
                op_id,
                Some(tag),
            );
        }
    }

    // Inner through-hole vertical walls
    let mut bot_holes = Vec::with_capacity(holes.len());
    let mut top_holes = Vec::with_capacity(holes.len());
    for hole in &holes {
        let hn = hole.len();
        let mut h_bot = Vec::with_capacity(hn);
        let mut h_top = Vec::with_capacity(hn);
        for &(x, y) in hole {
            h_bot.push(m.add_vert(Vec3::new(x, y, z0)));
        }
        for &(x, y) in hole {
            h_top.push(m.add_vert(Vec3::new(x, y, z1)));
        }
        for j in 0..hn {
            let nj = (j + 1) % hn;
            m.add_face(
                smallvec![h_bot[j], h_bot[nj], h_top[nj], h_top[j]],
                op_id,
                Some("side"),
            );
        }
        bot_holes.push((hole.clone(), h_bot));
        top_holes.push((hole.clone(), h_top));
    }

    // Bottom & top caps (supporting both solid and holed footprints cleanly)
    let top_ring = rings.last()?;
    if holes.is_empty() {
        let bot_rev: SmallVec<[usize; 4]> = rings[0].iter().rev().copied().collect();
        m.add_face(bot_rev, op_id, Some("bottom"));
        let top_f: SmallVec<[usize; 4]> = top_ring.iter().copied().collect();
        m.add_face(top_f, op_id, Some("top"));
    } else {
        let bot_tris = triangulate_polygon_with_holes_2d(&clean_rings[0].0, &rings[0], &bot_holes);
        let top_tris =
            triangulate_polygon_with_holes_2d(&clean_rings.last()?.0, top_ring, &top_holes);
        if bot_tris.is_empty() || top_tris.is_empty() {
            return None;
        }
        for [a, b, c] in bot_tris {
            m.add_face(smallvec![a, c, b], op_id, Some("bottom"));
        }
        for [a, b, c] in top_tris {
            m.add_face(smallvec![a, b, c], op_id, Some("top"));
        }
    }

    m.ensure_outward_winding();
    let inv = MeshInvariants::compute(&m);
    if !inv.is_valid_solid() {
        return None;
    }
    Some((m, clamped_w))
}
