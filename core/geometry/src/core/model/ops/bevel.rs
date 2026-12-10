//! Mesh operator: bevel (`geometry::core::model::ops::bevel`, parity G41 split).

use super::*;

/// Exact polyhedral edge bevel supporting:
/// - Vertical edges on box/prismatic solids (exact circular corner fillet with `segments`)
/// - Top / bottom / outer rim edges on boxes, prisms, and cylinders (exact chamfer/fillet profile)
/// - General sharp-edge bevels on arbitrary convex/manifold polyhedra.
pub fn bevel_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    bevel_edges_with_warning(mesh, sel, width, segments, op_id).map(|(m, _)| m)
}

/// Bevel selected edges, optionally returning a non-fatal warning (e.g. when `segments > 1`
/// is requested on the general 1-segment chamfer fallback).
pub fn bevel_edges_with_warning(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    let (out, warning) = bevel_edges_unchecked(mesh, sel, width, segments, op_id)?;
    // Never trade a closed solid for an open or non-manifold one. When the edges leave
    // almost no room (the width collapses to ~0), the chamfer can tear the surface instead.
    let before = crate::invariants::MeshInvariants::compute(mesh);
    if before.watertight && before.non_manifold_edges == 0 {
        let after = crate::invariants::MeshInvariants::compute(&out);
        if !after.watertight || after.non_manifold_edges > 0 {
            let room = warning
                .as_deref()
                .filter(|w| w.contains("clamped to"))
                .map(|_| " (there is almost no room between these edges)")
                .unwrap_or("");
            return Err(format!(
                "bevel: width={width} would leave an open surface ({} boundary, {} non-manifold edges){room}; \
                 use a smaller width, select fewer edges, or bevel before adding fine detail",
                after.boundary_edges, after.non_manifold_edges
            ));
        }
        // A width squeezed by neighbouring edges can also fold faces through each other (#241).
        // Only then is the (costlier) self-intersection test run, and only a bevel that turns a
        // clean input into a self-intersecting one is rejected.
        if warning.as_deref().is_some_and(|w| w.contains("clamped to")) {
            use crate::boolean::{check_self_intersections_with_witness, OverlapCheck, SELF_INTERSECTION_BUDGET};
            if let (OverlapCheck::Overlap, at) = check_self_intersections_with_witness(&out, SELF_INTERSECTION_BUDGET) {
                if check_self_intersections_with_witness(mesh, SELF_INTERSECTION_BUDGET).0 == OverlapCheck::Clear {
                    let near = at
                        .filter(|p| p.is_finite())
                        .map(|p| format!(" near ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z))
                        .unwrap_or_default();
                    return Err(format!(
                        "bevel: width={width} folds faces through each other{near} (there is almost no room between \
                         these edges); use a smaller width, select fewer edges, or bevel before adding fine detail"
                    ));
                }
            }
        }
    }
    Ok((out, warning))
}

pub(super) fn bevel_edges_unchecked(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    width: f64,
    segments: usize,
    op_id: u32,
) -> Result<(PolyMesh, Option<String>), String> {
    if width <= 1e-7 {
        return Ok((mesh.clone(), None));
    }
    let mut warnings: Vec<String> = Vec::new();
    let clamped_segs = segments.clamp(1, 8);
    if segments != clamped_segs {
        warnings.push(format!(
            "bevel: segs={segments} clamped to {clamped_segs} (supported range 1..=8)"
        ));
    }
    let segments = clamped_segs;
    let edges = sel.select(mesh);
    if edges.is_empty() {
        return Err("bevel: edge selector matched 0 edges".into());
    }

    let join_warnings = |ws: Vec<String>| -> Option<String> {
        if ws.is_empty() {
            None
        } else {
            Some(ws.join("; "))
        }
    };

    // Specialized exact path 1: Vertical edges of a Z-prism/box (with or without holes)
    if matches!(sel, EdgeSelector::Vertical) {
        if let Some((filleted, clamped_w)) = try_bevel_vertical_prism(mesh, width, segments, op_id) {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            return Ok((filleted, join_warnings(warnings)));
        }
    }

    // Specialized exact path 2: TopRim / BottomRim / OuterRim on a Z-prism/box/cylinder
    if matches!(
        sel,
        EdgeSelector::TopRim | EdgeSelector::BottomRim | EdgeSelector::OuterRim
    ) {
        let do_top = matches!(sel, EdgeSelector::TopRim | EdgeSelector::OuterRim);
        let do_bot = matches!(sel, EdgeSelector::BottomRim | EdgeSelector::OuterRim);
        if let Some((mut beveled, clamped_w)) = try_bevel_z_rims(mesh, width, segments, do_top, do_bot, op_id) {
            if let Some(w_used) = clamped_w {
                warnings.push(format!(
                    "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
                ));
            }
            // Intersect with the original as the left operand to retain its faces
            // and material boundaries, including boundaries inside a planar cap.
            let base_material = mesh.faces[0].mat_id;
            if mesh.faces.iter().any(|face| face.mat_id != base_material) {
                beveled = boolean_op(mesh, &beveled, BoolOp::Intersect, None, op_id)?;
            } else if base_material != 0 {
                for face in &mut beveled.faces {
                    face.mat_id = base_material;
                }
            }
            return Ok((beveled, join_warnings(warnings)));
        }
    }

    // General path: chamfer/bevel arbitrary selected edges via vertex-split & corner bridging
    if segments > 1 {
        warnings.push(format!(
            "bevel: segs={segments} is only supported on prism/rim edges; fell back to 1-segment chamfer"
        ));
    }
    let (out, clamped_w) = bevel_general_polyhedron(mesh, &edges, width, op_id)?;
    if let Some(w_used) = clamped_w {
        warnings.push(format!(
            "bevel: width={width} clamped to {w_used:.4} to fit edge geometry"
        ));
    }
    Ok((out, join_warnings(warnings)))
}

pub(super) fn simplify_collinear_2d(pts: &[(f64, f64)], rel_eps: f64) -> Vec<(f64, f64)> {
    let mut cur: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if cur.last().is_none_or(|&q| (p.0 - q.0).hypot(p.1 - q.1) > 1e-12) {
            cur.push(p);
        }
    }
    if cur.len() > 1
        && cur
            .last()
            .is_some_and(|&last| (cur[0].0 - last.0).hypot(cur[0].1 - last.1) <= 1e-12)
    {
        cur.pop();
    }
    let mut changed = true;
    while changed && cur.len() >= 3 {
        changed = false;
        let n = cur.len();
        let mut next_pts = Vec::with_capacity(n);
        for i in 0..n {
            let a = cur[(i + n - 1) % n];
            let b = cur[i];
            let c = cur[(i + 1) % n];
            let dx1 = b.0 - a.0;
            let dy1 = b.1 - a.1;
            let dx2 = c.0 - b.0;
            let dy2 = c.1 - b.1;
            let l1 = dx1.hypot(dy1);
            let l2 = dx2.hypot(dy2);
            if l1 < 1e-12 || l2 < 1e-12 {
                changed = true;
                continue;
            }
            let cross = (dx1 * dy2 - dy1 * dx2).abs();
            let dot = dx1 * dx2 + dy1 * dy2;
            if cross <= rel_eps * l1 * l2 && dot > 0.0 {
                changed = true;
                continue;
            }
            next_pts.push(b);
        }
        cur = next_pts;
    }
    cur
}

pub(super) fn point_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > p.1) != (yj > p.1)) && (p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub(super) fn poly_has_self_intersection_2d(poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segs_properly_intersect(a, b, poly[j], poly[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

pub(super) fn loops_disjoint_and_contained(outer: &[(f64, f64)], hole: &[(f64, f64)]) -> bool {
    if hole.is_empty() || outer.len() < 3 {
        return false;
    }
    if !hole.iter().all(|&p| point_in_poly_2d(p, outer)) {
        return false;
    }
    let no = outer.len();
    let nh = hole.len();
    for i in 0..no {
        let a = outer[i];
        let b = outer[(i + 1) % no];
        for j in 0..nh {
            if segs_properly_intersect(a, b, hole[j], hole[(j + 1) % nh]) {
                return false;
            }
        }
    }
    true
}

pub(super) struct ZPrismFootprint {
    pub(super) z0: f64,
    pub(super) z1: f64,
    pub(super) outer: Vec<(f64, f64)>,
    pub(super) holes: Vec<Vec<(f64, f64)>>,
}

/// Extract the 2D footprint if `mesh` is a watertight axis-aligned Z-prism
/// (possibly with triangulated caps and up to 32 inner through-holes).
pub(super) fn extract_z_prism_footprint(mesh: &PolyMesh) -> Option<ZPrismFootprint> {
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
        let all_top = f.verts.iter().all(|&vi| (mesh.verts[vi].z - z1).abs() < z_tol);
        let all_bot = f.verts.iter().all(|&vi| (mesh.verts[vi].z - z0).abs() < z_tol);
        let fnrm = mesh.face_normal(fi);
        if all_top && (fnrm.z > 0.99 || fnrm.len_sq() < 1e-12) {
            top_faces.push(fi);
        } else if all_bot && (fnrm.z < -0.99 || fnrm.len_sq() < 1e-12) {
            bot_count += 1;
        } else {
            let vertical_face = fnrm.z.abs() < 0.02 || fnrm.len_sq() < 1e-12;
            let verts_on_caps = f
                .verts
                .iter()
                .all(|&vi| (mesh.verts[vi].z - z0).abs() < z_tol || (mesh.verts[vi].z - z1).abs() < z_tol);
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

/// Left-hand 2D polygon offset by `dist` (inward for CCW outer polygons, outward-into-solid for CW holes).
/// Trims locally inverted short edges (e.g. corner fillets with `radius <= dist`) cleanly.
pub(super) fn offset_polygon_2d(pts: &[(f64, f64)], dist: f64) -> Option<Vec<(f64, f64)>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    // Each active line: (origin on offset line, unit direction vector)
    let mut lines: Vec<((f64, f64), (f64, f64))> = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        if len < 1e-12 {
            continue;
        }
        let dir = (dx / len, dy / len);
        let left_n = (-dir.1, dir.0);
        lines.push(((a.0 + left_n.0 * dist, a.1 + left_n.1 * dist), dir));
    }
    let orig_area = poly_area_2d(pts);

    for _iter in 0..=n {
        let m = lines.len();
        if m < 3 {
            return None;
        }
        let mut merged_parallel = false;
        let mut q: Vec<(f64, f64)> = Vec::with_capacity(m);
        for i in 0..m {
            let j = (i + 1) % m;
            let (o1, d1) = lines[i];
            let (o2, d2) = lines[j];
            let det = d1.0 * d2.1 - d1.1 * d2.0;
            if det.abs() < 1e-9 {
                if d1.0 * d2.0 + d1.1 * d2.1 > 0.0 {
                    lines.remove(j);
                    merged_parallel = true;
                    break;
                } else {
                    return None;
                }
            }
            let diff = (o2.0 - o1.0, o2.1 - o1.1);
            let t = (diff.0 * d2.1 - diff.1 * d2.0) / det;
            q.push((o1.0 + t * d1.0, o1.1 + t * d1.1));
        }
        if merged_parallel {
            continue;
        }

        let mut drop_idx = None;
        for i in 0..m {
            let p_start = q[(i + m - 1) % m];
            let p_end = q[i];
            let dir = lines[i].1;
            let proj = (p_end.0 - p_start.0) * dir.0 + (p_end.1 - p_start.1) * dir.1;
            if proj <= 1e-9 {
                drop_idx = Some(i);
                break;
            }
        }
        if let Some(idx) = drop_idx {
            lines.remove(idx);
            continue;
        }

        let ordered: Vec<(f64, f64)> = (0..m).map(|i| q[(i + m - 1) % m]).collect();
        let simp = simplify_collinear_2d(&ordered, 1e-7);
        if simp.len() < 3 {
            return None;
        }
        let new_area = poly_area_2d(&simp);
        if (orig_area > 0.0 && new_area <= 1e-12) || (orig_area < 0.0 && new_area >= -1e-12) {
            return None;
        }
        if poly_has_self_intersection_2d(&simp) {
            return None;
        }
        return Some(simp);
    }
    None
}

/// Exact 2D corner-fillet + Z-extrusion for vertical edges of an axis-aligned Z-prism/box
/// (including triangulated prisms and prisms with inner through-holes).
/// Match faces of `dst` against candidate curved analytic surfaces (exact vertex distance +
/// normal agreement) and assign one deduplicated `SurfaceRef` per matching candidate.
pub(super) fn tag_matching_curved_surfaces(dst: &mut PolyMesh, candidates: &[(AnalyticSurface, bool)]) {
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
pub(super) fn tag_untagged_planar_faces(dst: &mut PolyMesh) {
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
pub(super) fn collect_z_cylinder_surfaces(mesh: &PolyMesh) -> Vec<(AnalyticSurface, bool)> {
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

pub(super) fn try_bevel_vertical_prism(
    mesh: &PolyMesh,
    radius: f64,
    segments: usize,
    op_id: u32,
) -> Option<(PolyMesh, Option<f64>)> {
    let ZPrismFootprint { z0, z1, outer: poly, holes } = extract_z_prism_footprint(mesh)?;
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
            let center = (curr.0 + (bis.0 / bl) * dist_c, curr.1 + (bis.1 / bl) * dist_c);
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
pub(super) fn transfer_face_materials(src: &PolyMesh, dst: &mut PolyMesh) {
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
pub(super) fn extract_z_prism_rings(mesh: &PolyMesh, bot_fi: usize, top_fi: usize, z_tol: f64) -> Option<Vec<ZPrismRing>> {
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

pub(super) fn inset_ccw_poly(poly: &[(f64, f64)], inset_d: f64) -> Vec<(f64, f64)> {
    if inset_d <= 1e-9 {
        return poly.to_vec();
    }
    let n = poly.len();
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        // Inward normals for CCW polygon: (-ey, ex)
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            let mx = (n1.0 + n2.0) / denom;
            let my = (n1.1 + n2.1) / denom;
            out.push((curr.0 + mx * inset_d, curr.1 + my * inset_d));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            out.push((curr.0 + dx / dl * inset_d, curr.1 + dy / dl * inset_d));
        }
    }
    out
}

/// Compute a conservative upper bound on inward 2D polygon inset distance so opposite edges
/// cannot cross and no edge can invert during `try_bevel_z_rims`.
pub(super) fn max_safe_poly_inset(poly: &[(f64, f64)]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    // Precompute miter directions matching `inset_ccw_poly`
    let mut cx = 0.0;
    let mut cy = 0.0;
    for &(x, y) in poly {
        cx += x;
        cy += y;
    }
    cx /= n as f64;
    cy /= n as f64;

    let mut miters = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let e1 = (curr.0 - prev.0, curr.1 - prev.1);
        let e2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = e1.0.hypot(e1.1).max(1e-9);
        let l2 = e2.0.hypot(e2.1).max(1e-9);
        let n1 = (-e1.1 / l1, e1.0 / l1);
        let n2 = (-e2.1 / l2, e2.0 / l2);
        let denom = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
        if denom > 0.1 {
            miters.push(((n1.0 + n2.0) / denom, (n1.1 + n2.1) / denom));
        } else {
            let dx = cx - curr.0;
            let dy = cy - curr.1;
            let dl = dx.hypot(dy).max(1e-9);
            miters.push((dx / dl, dy / dl));
        }
    }

    let mut max_d = f64::INFINITY;
    // 1. Edge-collapse bound: keep every edge >= 10% of its original length
    for i in 0..n {
        let j = (i + 1) % n;
        let ex = poly[j].0 - poly[i].0;
        let ey = poly[j].1 - poly[i].1;
        let elen = ex.hypot(ey);
        if elen < 1e-12 {
            continue;
        }
        let tx = ex / elen;
        let ty = ey / elen;
        let shrink_rate = (miters[i].0 * tx + miters[i].1 * ty) - (miters[j].0 * tx + miters[j].1 * ty);
        if shrink_rate > 1e-9 {
            max_d = max_d.min(0.9 * elen / shrink_rate);
        }
    }

    // 2. Opposite-edge clearance bound: prevent vertex/edge collisions across thin walls & rods
    let point_seg_dist = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - a.0).hypot(p.1 - a.1);
        }
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
        let qx = a.0 + dx * t;
        let qy = a.1 + dy * t;
        (p.0 - qx).hypot(p.1 - qy)
    };
    if n <= 128 {
        for i in 0..n {
            let p = poly[i];
            let mi = miters[i];
            let prev_edge = (i + n - 1) % n;
            for e in 0..n {
                if e == i || e == prev_edge {
                    continue;
                }
                let a = poly[e];
                let b = poly[(e + 1) % n];
                let ex = b.0 - a.0;
                let ey = b.1 - a.1;
                let el = ex.hypot(ey);
                if el < 1e-12 {
                    continue;
                }
                // Only check opposing walls (whose inward normal faces opposite to vertex miter)
                let ne = (-ey / el, ex / el);
                if mi.0 * ne.0 + mi.1 * ne.1 >= -0.1 {
                    continue;
                }
                let dist = point_seg_dist(p, a, b);
                // Two opposite walls approach each other at speed ~2*d, so clamp at 0.45 * clearance
                max_d = max_d.min(0.45 * dist);
            }
        }
    } else {
        // O(n) fallback for very dense polygons: distance from centroid to each edge
        for e in 0..n {
            let dist = point_seg_dist((cx, cy), poly[e], poly[(e + 1) % n]);
            max_d = max_d.min(0.9 * dist);
        }
    }

    if max_d.is_finite() {
        max_d.max(0.0)
    } else {
        0.0
    }
}

/// Exact top and/or bottom perimeter bevel on a Z-prism (box, hex prism, cylinder, etc.).
/// Preserves any existing bevel on the opposite rim so chained `bevel(top_rim) | bevel(bottom_rim)`
/// produces exact, non-shrinking geometry identical to `bevel(outer_rim)`.
pub(super) fn try_bevel_z_rims(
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
        .filter(|&fi| mesh.face_normal(fi).z > 0.99 && (mesh.face_centroid(fi).z - z1).abs() < z_tol)
        .collect();
    let bot_faces: Vec<usize> = (0..mesh.faces.len())
        .filter(|&fi| mesh.face_normal(fi).z < -0.99 && (mesh.face_centroid(fi).z - z0).abs() < z_tol)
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
        a.iter().zip(b.iter()).all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < xy_tol)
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

/// Minimum 2D Euclidean distance between two closed polygons `a` and `b`.
pub(super) fn min_poly_clearance_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let point_seg_dist = |p: (f64, f64), s0: (f64, f64), s1: (f64, f64)| -> f64 {
        let dx = s1.0 - s0.0;
        let dy = s1.1 - s0.1;
        let l2 = dx * dx + dy * dy;
        if l2 < 1e-18 {
            return (p.0 - s0.0).hypot(p.1 - s0.1);
        }
        let t = (((p.0 - s0.0) * dx + (p.1 - s0.1) * dy) / l2).clamp(0.0, 1.0);
        (p.0 - (s0.0 + dx * t)).hypot(p.1 - (s0.1 + dy * t))
    };
    let mut best = f64::INFINITY;
    for &p in a {
        for j in 0..b.len() {
            best = best.min(point_seg_dist(p, b[j], b[(j + 1) % b.len()]));
        }
    }
    for &p in b {
        for j in 0..a.len() {
            best = best.min(point_seg_dist(p, a[j], a[(j + 1) % a.len()]));
        }
    }
    best
}

/// Exact top and/or bottom outer-rim bevel on an axis-aligned Z-prism with triangulated caps
/// and/or inner through-holes (e.g. a holed disc or plate after `cut()`).
pub(super) fn try_bevel_z_rims_footprint(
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
            && holes.iter().all(|hole| loops_disjoint_and_contained(&inset_outer, hole))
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
        let top_tris = triangulate_polygon_with_holes_2d(
            &clean_rings.last()?.0,
            top_ring,
            &top_holes,
        );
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

/// Sector-based general polyhedral chamfer for arbitrary selected edges.
///
/// Around each vertex touched by `>= 2` selected edges, the cyclic fan of incident faces is
/// partitioned into contiguous sectors separated by selected edges. Faces sharing an *unselected*
/// edge stay welded on the same offset vertex (so triangulated flat caps never crack or self-intersect),
/// while each selected edge receives a clean bevel strip and `>= 3`-selected-edge corners receive
/// a topologically ordered corner polygon.
pub(super) fn bevel_general_polyhedron(
    mesh: &PolyMesh,
    selected_edges: &[(usize, usize)],
    width: f64,
    op_id: u32,
) -> Result<(PolyMesh, Option<f64>), String> {
    let sel_set: HashSet<(usize, usize)> = selected_edges.iter().copied().collect();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;

    let mut affected_verts: HashSet<usize> = HashSet::new();
    for &(u, v) in &sel_set {
        affected_verts.insert(u);
        affected_verts.insert(v);
    }

    let face_normals: Vec<Vec3> = (0..mesh.faces.len())
        .map(|fi| mesh.face_normal(fi))
        .collect();

    // Build per-vertex incident face records: (fi, prev_v, next_v)
    let mut v_inc: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        for i in 0..n {
            let v = f.verts[i];
            let prev = f.verts[(i + n - 1) % n];
            let next = f.verts[(i + 1) % n];
            v_inc[v].push((fi, prev, next));
        }
    }

    // Track output vertex list for every (fi, orig_v) (1 vertex normally; 2 vertices on cap faces
    // meeting an isolated beveled edge endpoint), plus tentative displacement from orig_v
    // so we can perform a global triangle-flip safety clamp before finalizing coordinates.
    let mut face_corner_map: HashMap<(usize, usize), SmallVec<[usize; 2]>> = HashMap::new();
    let mut out_orig_pos: Vec<Vec3> = Vec::new();
    let mut out_disp: Vec<Vec3> = Vec::new();
    let mut corner_polys: Vec<SmallVec<[usize; 4]>> = Vec::new();
    let mut min_clamped_w: Option<f64> = None;

    let mut add_out_vert = |orig: Vec3, disp: Vec3| -> usize {
        let idx = out.add_vert(orig + disp);
        out_orig_pos.push(orig);
        out_disp.push(disp);
        idx
    };

    for (vi, (&p, inc)) in mesh.verts.iter().zip(&v_inc).enumerate() {
        if !affected_verts.contains(&vi) {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if inc.is_empty() {
            continue;
        }

        // Walk the cyclic face fan around `vi` using half-edge pairing (next_v of F_k == prev_v of F_{k+1}).
        let mut by_prev: HashMap<usize, (usize, usize)> = HashMap::with_capacity(inc.len());
        let mut fan_valid = true;
        for &(fi, prev_v, next_v) in inc {
            if by_prev.insert(prev_v, (fi, next_v)).is_some() {
                fan_valid = false;
                break;
            }
        }

        let mut fan: Vec<(usize, usize, usize)> = Vec::with_capacity(inc.len()); // (fi, prev_v, next_v)
        if fan_valid {
            // Incident faces were inserted in face index order.
            let (start_fi, start_prev, start_next) = inc[0];
            let mut cur_fi = start_fi;
            let mut cur_prev = start_prev;
            let mut cur_next = start_next;
            for _ in 0..inc.len() {
                fan.push((cur_fi, cur_prev, cur_next));
                if let Some(&(nfi, nnext)) = by_prev.get(&cur_next) {
                    cur_prev = cur_next;
                    cur_fi = nfi;
                    cur_next = nnext;
                } else {
                    fan_valid = false;
                    break;
                }
            }
            if cur_fi != start_fi || fan.len() != inc.len() {
                fan_valid = false;
            }
        }

        if !fan_valid {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in inc {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        let d = fan.len();
        let sel_pos: Vec<usize> = (0..d)
            .filter(|&k| sel_set.contains(&edge_key(vi, fan[k].2)))
            .collect();

        if sel_pos.is_empty() {
            let nvi = add_out_vert(p, Vec3::ZERO);
            for &(fi, _, _) in &fan {
                face_corner_map.insert((fi, vi), smallvec![nvi]);
            }
            continue;
        }

        if sel_pos.len() == 1 {
            // Isolated selected edge endpoint (e.g. vertical edges on a boolean union where the
            // cap edges are not selected): split the corner along the two flanking non-selected
            // edges so the bevel strip ends cleanly in-plane on the cap face(s).
            let s = sel_pos[0];
            let rec_left = fan[s];
            let rec_right = fan[(s + 1) % d];
            let w_sel = rec_left.2;
            let w_left = rec_left.1;
            let w_right = rec_right.2;
            let v_sel = mesh.verts[w_sel] - p;
            let v_left = mesh.verts[w_left] - p;
            let v_right = mesh.verts[w_right] - p;
            let l_sel = v_sel.len();
            let l_left = v_left.len();
            let l_right = v_right.len();
            let u_sel = if l_sel > 1e-12 { v_sel / l_sel } else { Vec3::ZERO };
            let u_left = if l_left > 1e-12 { v_left / l_left } else { Vec3::ZERO };
            let u_right = if l_right > 1e-12 { v_right / l_right } else { Vec3::ZERO };
            let sin_left = u_left.cross(u_sel).len();
            let sin_right = u_right.cross(u_sel).len();
            let collinear_cap = d >= 4 && u_left.cross(u_right).len() <= 1e-3;
            if l_left <= 1e-12
                || l_right <= 1e-12
                || sin_left <= 1e-3
                || sin_right <= 1e-3
                || collinear_cap
            {
                // Degenerate or straight T-junction endpoint: keep welded so the bevel tapers.
                let nvi = add_out_vert(p, Vec3::ZERO);
                for &(fi, _, _) in &fan {
                    face_corner_map.insert((fi, vi), smallvec![nvi]);
                }
                continue;
            }
            let frac_left = if affected_verts.contains(&w_left) { 0.45 } else { 0.85 };
            let frac_right = if affected_verts.contains(&w_right) { 0.45 } else { 0.85 };
            let t_left = (width / sin_left.max(0.35)).min(frac_left * l_left);
            let t_right = (width / sin_right.max(0.35)).min(frac_right * l_right);
            if t_left * sin_left < width - 1e-9 {
                let eff = t_left * sin_left;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            if t_right * sin_right < width - 1e-9 {
                let eff = t_right * sin_right;
                min_clamped_w = Some(min_clamped_w.map_or(eff, |cur| cur.min(eff)));
            }
            let vl = add_out_vert(p, u_left * t_left);
            let vr = add_out_vert(p, u_right * t_right);
            face_corner_map.insert((rec_left.0, vi), smallvec![vl]);
            face_corner_map.insert((rec_right.0, vi), smallvec![vr]);
            if d == 3 {
                let f_cap = fan[(s + 2) % 3].0;
                face_corner_map.insert((f_cap, vi), smallvec![vr, vl]);
            } else {
                let vm = add_out_vert(p, Vec3::ZERO);
                let start_cap = (s + 2) % d;
                let end_cap = (s + d - 1) % d;
                face_corner_map.insert((fan[start_cap].0, vi), smallvec![vr, vm]);
                face_corner_map.insert((fan[end_cap].0, vi), smallvec![vm, vl]);
                let mut k = (start_cap + 1) % d;
                while k != end_cap {
                    face_corner_map.insert((fan[k].0, vi), smallvec![vm]);
                    k = (k + 1) % d;
                }
                corner_polys.push(smallvec![vl, vm, vr]);
            }
            continue;
        }

        let m = sel_pos.len();
        let mut sector_verts: Vec<usize> = Vec::with_capacity(m);
        for s in 0..m {
            let start_k = (sel_pos[s] + 1) % d;
            let end_k = sel_pos[(s + 1) % m];
            let mut sec_indices: Vec<usize> = Vec::new();
            let mut k = start_k;
            loop {
                sec_indices.push(k);
                if k == end_k {
                    break;
                }
                k = (k + 1) % d;
            }

            let first_rec = fan[start_k];
            let last_rec = fan[end_k];
            let w_in = first_rec.1; // selected spoke entering first face
            let w_out = last_rec.2; // selected spoke leaving last face
            let v_in = mesh.verts[w_in] - p;
            let v_out = mesh.verts[w_out] - p;
            let l_in = v_in.len().max(1e-12);
            let l_out = v_out.len().max(1e-12);
            let u_in = v_in / l_in;
            let u_out = v_out / l_out;

            let n_first = face_normals[first_rec.0];
            let n_last = face_normals[last_rec.0];
            let all_coplanar = sec_indices
                .iter()
                .all(|&idx| face_normals[fan[idx].0].dot(n_first) > 0.995);

            let dir_scale = if all_coplanar {
                let mut n_avg = Vec3::ZERO;
                for &idx in &sec_indices {
                    n_avg += face_normals[fan[idx].0];
                }
                let n_s = if n_avg.len_sq() > 1e-12 {
                    n_avg.normalized()
                } else {
                    n_first
                };
                let m_in = u_in.cross(n_s).normalized();
                let m_out = n_s.cross(u_out).normalized();
                let denom = 1.0 + m_in.dot(m_out);
                if denom > 0.15 {
                    let miter = (m_in + m_out) / denom;
                    let ml = miter.len();
                    if ml > 2.5 {
                        miter * (2.5 / ml)
                    } else {
                        miter
                    }
                } else {
                    let avg = m_in + m_out;
                    if avg.len_sq() > 1e-12 {
                        avg.normalized()
                    } else {
                        (u_in + u_out).normalized()
                    }
                }
            } else {
                // Non-coplanar sector (e.g. cylinder/box side wall): slide along plane-plane crease line
                let m_in = u_in.cross(n_first).normalized();
                let m_out = n_last.cross(u_out).normalized();
                let m_avg = m_in + m_out;
                let mut crease = n_first.cross(n_last);
                if crease.len_sq() > 1e-10 {
                    crease = crease.normalized();
                    if crease.dot(m_avg) < 0.0 {
                        crease = -crease;
                    }
                    let sin_in = crease.cross(u_in).len();
                    let sin_out = crease.cross(u_out).len();
                    let avg_sin = (0.5 * (sin_in + sin_out)).max(0.4);
                    let scale = (1.0 / avg_sin).min(2.5);
                    crease * scale
                } else if m_avg.len_sq() > 1e-12 {
                    m_avg.normalized()
                } else {
                    Vec3::ZERO
                }
            };

            // Clamp effective width so displacement never crosses adjacent edges in this sector
            let mut max_w = width;
            // Bounding selected edges (only when moving toward them, e.g. 3-edge corners)
            let p_in = dir_scale.dot(u_in);
            if p_in > 1e-6 {
                max_w = max_w.min(0.45 * l_in / p_in);
            }
            let p_out = dir_scale.dot(u_out);
            if p_out > 1e-6 {
                max_w = max_w.min(0.45 * l_out / p_out);
            }
            // Interior unselected spoke edges of the sector
            for &idx in &sec_indices[..sec_indices.len().saturating_sub(1)] {
                let wk = fan[idx].2;
                let vk = mesh.verts[wk] - p;
                let lk = vk.len();
                if lk > 1e-12 {
                    let uk = vk / lk;
                    let pk = dir_scale.dot(uk);
                    if pk > 1e-6 {
                        let frac = if affected_verts.contains(&wk) { 0.45 } else { 0.85 };
                        max_w = max_w.min(frac * lk / pk);
                    }
                }
            }
            if max_w < width - 1e-9 {
                min_clamped_w = Some(min_clamped_w.map_or(max_w, |cur| cur.min(max_w)));
            }

            let nvi = add_out_vert(p, dir_scale * max_w);
            sector_verts.push(nvi);
            for &idx in &sec_indices {
                face_corner_map.insert((fan[idx].0, vi), smallvec![nvi]);
            }
        }

        if m >= 3 {
            // Reverse fan sector order so every corner polygon edge opposes its incident bevel quad.
            let poly: SmallVec<[usize; 4]> = sector_verts.into_iter().rev().collect();
            corner_polys.push(poly);
        }
    }

    // Global face-orientation safety guard: ensure no original mesh triangle flips or collapses
    // (e.g. a narrow boolean triangulation sliver on a flat cap next to a hole).
    let mut global_scale = 1.0f64;
    for (fi, &n_orig) in face_normals.iter().enumerate() {
        if n_orig.len_sq() < 1e-12 {
            continue;
        }
        // Check each triangulated sub-triangle of the face using every mapped corner variant.
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let Some(mas) = face_corner_map.get(&(fi, ia)) else { continue };
            let Some(mbs) = face_corner_map.get(&(fi, ib)) else { continue };
            let Some(mcs) = face_corner_map.get(&(fi, ic)) else { continue };
            let orig_2a = (mesh.verts[ib] - mesh.verts[ia])
                .cross(mesh.verts[ic] - mesh.verts[ia])
                .dot(n_orig);
            if orig_2a <= 1e-12 {
                continue;
            }
            let min_2a = 0.05 * orig_2a;
            for &ma in mas {
                for &mb in mbs {
                    for &mc in mcs {
                        if out_disp[ma].len_sq() < 1e-24
                            && out_disp[mb].len_sq() < 1e-24
                            && out_disp[mc].len_sq() < 1e-24
                        {
                            continue;
                        }
                        let eval_2a = |t: f64| -> f64 {
                            let pa = out_orig_pos[ma] + out_disp[ma] * t;
                            let pb = out_orig_pos[mb] + out_disp[mb] * t;
                            let pc = out_orig_pos[mc] + out_disp[mc] * t;
                            (pb - pa).cross(pc - pa).dot(n_orig)
                        };
                        if eval_2a(global_scale) < min_2a {
                            let mut lo = 0.0f64;
                            let mut hi = global_scale;
                            for _ in 0..16 {
                                let mid = 0.5 * (lo + hi);
                                if eval_2a(mid) >= min_2a {
                                    lo = mid;
                                } else {
                                    hi = mid;
                                }
                            }
                            global_scale = lo;
                        }
                    }
                }
            }
        }
    }

    if global_scale < 1.0 - 1e-6 {
        let clamped = width * global_scale;
        min_clamped_w = Some(min_clamped_w.map_or(clamped, |cur| cur.min(clamped)));
        for vi in 0..out.verts.len() {
            out.verts[vi] = out_orig_pos[vi] + out_disp[vi] * global_scale;
        }
    }

    // 1. Emit original faces with their sector-mapped vertices
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut new_fv: SmallVec<[usize; 4]> = SmallVec::with_capacity(f.verts.len());
        for &v in &f.verts {
            if let Some(nvs) = face_corner_map.get(&(fi, v)) {
                for &nvi in nvs {
                    if new_fv.last().copied() != Some(nvi) {
                        new_fv.push(nvi);
                    }
                }
            }
        }
        if new_fv.len() > 1 && new_fv.first() == new_fv.last() {
            new_fv.pop();
        }
        if new_fv.len() >= 3 {
            let out_fi = out.add_face_with_tags(new_fv, op_id, Some(f.lineage), &f.tags);
            out.faces[out_fi].mat_id = f.mat_id;
            out.faces[out_fi].surface = f.surface;
        }
    }

    // 2. Emit bevel strips ONLY across selected edges (deterministic sorted order)
    let adj = mesh.build_adjacency();
    let mut sorted_sel: Vec<(usize, usize)> = sel_set.iter().copied().collect();
    sorted_sel.sort_unstable();
    let mut strips_emitted = 0usize;
    for (u, v) in sorted_sel {
        let Some(inc_faces) = adj.edge_faces.get(&(u, v)) else {
            continue;
        };
        if inc_faces.len() != 2 {
            continue;
        }
        let f0 = inc_faces[0];
        let f1 = inc_faces[1];
        let fv0 = &mesh.faces[f0].verts;
        let mut forward = false;
        for i in 0..fv0.len() {
            if fv0[i] == u && fv0[(i + 1) % fv0.len()] == v {
                forward = true;
                break;
            }
        }
        let (a, b) = if forward { (u, v) } else { (v, u) };
        // `f0` traverses `a -> b`: its corner at `a` leaves along `(a, b)` (last mapped vert),
        // and its corner at `b` enters along `(a, b)` (first mapped vert). Opposite for `f1`.
        let a0 = face_corner_map.get(&(f0, a)).and_then(|v| v.last().copied());
        let b0 = face_corner_map.get(&(f0, b)).and_then(|v| v.first().copied());
        let b1 = face_corner_map.get(&(f1, b)).and_then(|v| v.last().copied());
        let a1 = face_corner_map.get(&(f1, a)).and_then(|v| v.first().copied());
        if let (Some(a0), Some(b0), Some(b1), Some(a1)) = (a0, b0, b1, a1) {
            let mut quad: SmallVec<[usize; 4]> = SmallVec::new();
            for x in [a0, a1, b1, b0] {
                if quad.last().copied() != Some(x) {
                    quad.push(x);
                }
            }
            if quad.len() > 1 && quad.first() == quad.last() {
                quad.pop();
            }
            if quad.len() >= 3 {
                out.add_face(quad, op_id, Some("bevel"));
                strips_emitted += 1;
            }
        }
    }

    if strips_emitted == 0 {
        return Err("bevel: selected edges could not be beveled at this width (0 bevel strips emitted)".into());
    }

    // 3. Emit vertex corner polygons at >= 3-selected-edge junctions
    for poly in corner_polys {
        if poly.len() >= 3 {
            out.add_face(poly, op_id, Some("bevel_corner"));
        }
    }

    let weld_eps = (mesh.aabb().size().len() * 1e-8).clamp(1e-12, 1e-7);
    out.weld_and_clean(weld_eps);
    out.ensure_outward_winding();

    // Tag newly created planar chamfer & corner faces with exact `AnalyticSurface::Plane` so
    // general polyhedron chamfers (e.g. `box | bevel("all", w)`) lift cleanly to analytic STEP.
    let planarity_tol = (out.aabb().size().len() * 1e-5).max(1e-7);
    for fi in 0..out.faces.len() {
        if out.faces[fi].surface.is_some() || out.faces[fi].verts.len() < 3 {
            continue;
        }
        let fnrm = out.face_normal(fi);
        if fnrm.len_sq() < 0.5 {
            continue;
        }
        let p0 = out.verts[out.faces[fi].verts[0]];
        let is_planar = out.faces[fi]
            .verts
            .iter()
            .all(|&vi| (out.verts[vi] - p0).dot(fnrm).abs() <= planarity_tol);
        if is_planar {
            let sid = out.add_surface(AnalyticSurface::plane(p0, fnrm));
            out.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok((out, min_clamped_w))
}

