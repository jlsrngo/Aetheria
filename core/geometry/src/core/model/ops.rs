//! Watertight topological & geometric modeling operations operating via semantic selectors.
//! Includes: extrude, inset, bevel (exact circular/chamfer fillets + general polyhedral bevel),
//! Catmull-Clark subdivision, shell/hollow, mirror, linear/radial/grid arrays, and relational placement.

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::boolean::{boolean_op, BoolOp};
use crate::curves::{
    make_extrude_2d_with_holes, poly_area_2d, segs_properly_intersect,
    triangulate_polygon_with_holes_2d,
};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::{edge_key, Face, PolyMesh};
use crate::primitives::make_extrude_2d;
use crate::selector::{EdgeSelector, FaceSelector};
use smallvec::{smallvec, SmallVec};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::f64::consts::PI;

/// Extrude selected faces along their average normal (or explicit offset vector),
/// replacing the selected patch with clean side walls and an extruded cap.
pub fn extrude_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    dist: f64,
    dir: Option<Vec3>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sorted_selected: Vec<usize> = sel.select(mesh);
    sorted_selected.sort_unstable();
    sorted_selected.dedup();
    if sorted_selected.is_empty() {
        return Err("extrude: face selector matched 0 faces".into());
    }
    let selected: HashSet<usize> = sorted_selected.iter().copied().collect();
    let avg_normal = if let Some(d) = dir {
        d.normalized()
    } else {
        let mut s = Vec3::ZERO;
        for &fi in &sorted_selected {
            s += mesh.face_normal(fi);
        }
        s.normalized()
    };
    if avg_normal.len_sq() < 1e-12 {
        return Err("extrude: selected faces have zero average normal".into());
    }
    let offset = avg_normal * dist;
    if !offset.is_finite() {
        return Err(format!("extrude: distance must be finite (got {dist})"));
    }

    // Inward extrusion (offset against the selected faces' own normals) cannot be built by
    // stitching walls: they would fold back through the solid and the moved cap would pass
    // through it. It is a pocket: subtract the swept prism from the part instead.
    let mut own_normal = Vec3::ZERO;
    for &fi in &sorted_selected {
        own_normal += mesh.face_normal(fi) * mesh.face_area(fi);
    }
    if offset.dot(own_normal) < 0.0 {
        return extrude_inward_pocket(mesh, &selected, offset, dist, op_id);
    }

    let mut out = mesh.clone();
    // Collect boundary directed edges of the selected region
    let mut sel_dir_edges: HashSet<(usize, usize)> = HashSet::new();
    let mut sel_verts: HashSet<usize> = HashSet::new();
    for &fi in &selected {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            sel_verts.insert(fv[i]);
            sel_dir_edges.insert((fv[i], fv[(i + 1) % n]));
        }
    }

    // Duplicate vertices belonging to the selected patch
    let mut dup_map: HashMap<usize, usize> = HashMap::new();
    let mut sorted_verts: Vec<usize> = sel_verts.into_iter().collect();
    sorted_verts.sort_unstable();
    for v in sorted_verts {
        let nv = out.add_vert(mesh.verts[v] + offset);
        dup_map.insert(v, nv);
    }

    // Move selected faces onto duplicated vertices (preserving tags + adding "cap").
    // Iterate in sorted face-index order so newly allocated analytic surface IDs are deterministic.
    let mut shifted_surfs: HashMap<u32, u32> = HashMap::new();
    for &fi in &sorted_selected {
        for vi in &mut out.faces[fi].verts {
            *vi = dup_map[vi];
        }
        if let Some(sr) = out.faces[fi].surface {
            if let Some(base) = out.surfaces.get(sr.id as usize).copied() {
                let new_id = *shifted_surfs.entry(sr.id).or_insert_with(|| {
                    out.add_surface(base.translated(offset))
                });
                out.faces[fi].surface = Some(crate::analytic::SurfaceRef::new(new_id, sr.same_sense));
            } else {
                out.faces[fi].surface = None;
            }
        }
        out.faces[fi].add_tag("cap");
        out.faces[fi].op_id = op_id;
    }

    // Stitch boundary edges of the selected region with quad walls
    let mut wall_edges: Vec<(usize, usize)> = sel_dir_edges
        .iter()
        .copied()
        .filter(|&(u, v)| !sel_dir_edges.contains(&(v, u)))
        .collect();
    wall_edges.sort_unstable();
    for (u, v) in wall_edges {
        let nu = dup_map[&u];
        let nv = dup_map[&v];
        out.add_face(smallvec![u, v, nv, nu], op_id, Some("wall"));
    }

    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Inward `extrude`: removes the prism swept by the selected faces along `offset`.
fn extrude_inward_pocket(
    mesh: &PolyMesh,
    selected: &HashSet<usize>,
    offset: Vec3,
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sel_sorted: Vec<usize> = selected.iter().copied().collect();
    sel_sorted.sort_unstable();
    let mut tool = PolyMesh::new();
    let mut top: HashMap<usize, usize> = HashMap::new();
    let mut bot: HashMap<usize, usize> = HashMap::new();
    let mut dir_edges: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            let v = fv[i];
            top.entry(v).or_insert_with(|| {
                let t = tool.add_vert(mesh.verts[v]);
                let b = tool.add_vert(mesh.verts[v] + offset);
                bot.insert(v, b);
                t
            });
            dir_edges.insert((v, fv[(i + 1) % n]));
        }
    }
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let up: SmallVec<[usize; 4]> = fv.iter().map(|v| top[v]).collect();
        let down: SmallVec<[usize; 4]> = fv.iter().rev().map(|v| bot[v]).collect();
        tool.add_face(up, op_id, None);
        tool.add_face(down, op_id, None);
    }
    let mut walls: Vec<(usize, usize)> = dir_edges.iter().copied().filter(|&(u, v)| !dir_edges.contains(&(v, u))).collect();
    walls.sort_unstable();
    for (u, v) in walls {
        tool.add_face(smallvec![top[&v], top[&u], bot[&u], bot[&v]], op_id, None);
    }
    let tool_vol = tool.signed_volume();
    if !tool_vol.is_finite() || tool_vol.abs() < 1e-300 {
        return Err(format!("extrude: distance {dist} sweeps no volume (selected faces are parallel to the extrusion direction)"));
    }
    if tool_vol < 0.0 {
        tool.flip_winding();
    }
    let mut out = crate::boolean::boolean_op(mesh, &tool, crate::boolean::BoolOp::Difference, Some("extrude"), op_id)
        .map_err(|e| format!("extrude: inward distance {dist} could not be cut as a pocket ({e})"))?;
    if out.faces.is_empty() {
        return Err(format!("extrude: inward distance {dist} pushes the selected faces through the whole part (nothing would remain)"));
    }
    let dir = offset.normalized();
    for fi in 0..out.faces.len() {
        if out.faces[fi].has_tag("bool:extrude") {
            let tag = if out.face_normal(fi).dot(dir) < -0.5 { "cap" } else { "wall" };
            out.faces[fi].add_tag(tag);
        }
    }
    Ok(out)
}

/// Inset each selected face by a uniform border `amount` wide (every edge offset inward by
/// `amount` in the face plane), optionally offsetting the inner face along its normal by `depth`.
/// Errors when the amount is not positive or does not fit the face.
pub fn inset_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: Vec<usize> = sel.select(mesh);
    if selected.is_empty() {
        return Err("inset: face selector matched 0 faces".into());
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(format!("inset: amount must be a finite distance > 0 (got {amount})"));
    }
    if !depth.is_finite() {
        return Err(format!("inset: depth must be finite (got {depth})"));
    }
    let sel_set: HashSet<usize> = selected.iter().copied().collect();
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.surfaces = mesh.surfaces.clone();

    for (fi, f) in mesh.faces.iter().enumerate() {
        if !sel_set.contains(&fi) {
            out.faces.push(f.clone());
            continue;
        }
        let nrm = mesh.face_normal(fi);
        let n = f.verts.len();
        // True polygon offset: every edge moves inward by `amount` in the face plane, so the
        // border is `amount` wide on every side (mitered corners).
        let mut edge_dir: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        let mut edge_len: SmallVec<[f64; 4]> = SmallVec::with_capacity(n);
        for i in 0..n {
            let e = mesh.verts[f.verts[(i + 1) % n]] - mesh.verts[f.verts[i]];
            // Keep the direction in the face plane (faces may be slightly non-planar).
            let e = e - nrm * e.dot(nrm);
            let l = e.len();
            if n < 3 || !l.is_finite() || l < 1e-12 || nrm.len_sq() < 0.5 {
                return Err(format!("inset: face {fi} is degenerate (zero-length edge or zero area)"));
            }
            edge_dir.push(e / l);
            edge_len.push(l);
        }
        // Per-unit-amount displacement of each corner (miter of its two edge offsets).
        let mut corner: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        for i in 0..n {
            let n_prev = nrm.cross(edge_dir[(i + n - 1) % n]);
            let n_next = nrm.cross(edge_dir[i]);
            let denom = 1.0 + n_prev.dot(n_next);
            if denom < 1e-6 {
                return Err(format!("inset: face {fi} has a corner that folds back on itself; it cannot be offset"));
            }
            corner.push((n_prev + n_next) / denom);
        }
        // Each edge shrinks linearly with the amount; the first edge to reach zero sets the limit.
        let mut max_amount = f64::INFINITY;
        for i in 0..n {
            let rate = (corner[(i + 1) % n] - corner[i]).dot(edge_dir[i]);
            if rate < -1e-12 {
                max_amount = max_amount.min(edge_len[i] / -rate);
            }
        }
        if amount >= max_amount * (1.0 - 1e-9) {
            return Err(format!(
                "inset: amount {amount} does not fit face {fi} (a uniform border on it must be narrower than {max_amount:.6})"
            ));
        }

        let mut inner_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(n);
        for (i, &vi) in f.verts.iter().enumerate() {
            let p = mesh.verts[vi];
            let np = p + corner[i] * amount + nrm * depth;
            inner_verts.push(out.add_vert(np));
        }
        // Rim quads
        for i in 0..n {
            let j = (i + 1) % n;
            let rim_fi = out.add_face(
                smallvec![f.verts[i], f.verts[j], inner_verts[j], inner_verts[i]],
                op_id,
                Some("rim"),
            );
            out.faces[rim_fi].mat_id = f.mat_id;
        }
        // Inner face
        let mut inner_tags = f.tags.clone();
        if !inner_tags.iter().any(|t| t == "inner") {
            inner_tags.push("inner".into());
        }
        let inner_fi = out.add_face_with_tags(inner_verts, op_id, Some(f.lineage), &inner_tags);
        out.faces[inner_fi].mat_id = f.mat_id;
    }
    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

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

fn bevel_edges_unchecked(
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

fn simplify_collinear_2d(pts: &[(f64, f64)], rel_eps: f64) -> Vec<(f64, f64)> {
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

fn point_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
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

fn poly_has_self_intersection_2d(poly: &[(f64, f64)]) -> bool {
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

fn loops_disjoint_and_contained(outer: &[(f64, f64)], hole: &[(f64, f64)]) -> bool {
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

struct ZPrismFootprint {
    z0: f64,
    z1: f64,
    outer: Vec<(f64, f64)>,
    holes: Vec<Vec<(f64, f64)>>,
}

/// Extract the 2D footprint if `mesh` is a watertight axis-aligned Z-prism
/// (possibly with triangulated caps and up to 32 inner through-holes).
fn extract_z_prism_footprint(mesh: &PolyMesh) -> Option<ZPrismFootprint> {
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
fn offset_polygon_2d(pts: &[(f64, f64)], dist: f64) -> Option<Vec<(f64, f64)>> {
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
fn tag_matching_curved_surfaces(dst: &mut PolyMesh, candidates: &[(AnalyticSurface, bool)]) {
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
fn tag_untagged_planar_faces(dst: &mut PolyMesh) {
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
fn collect_z_cylinder_surfaces(mesh: &PolyMesh) -> Vec<(AnalyticSurface, bool)> {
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

fn try_bevel_vertical_prism(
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
fn transfer_face_materials(src: &PolyMesh, dst: &mut PolyMesh) {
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
fn extract_z_prism_rings(mesh: &PolyMesh, bot_fi: usize, top_fi: usize, z_tol: f64) -> Option<Vec<ZPrismRing>> {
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

fn inset_ccw_poly(poly: &[(f64, f64)], inset_d: f64) -> Vec<(f64, f64)> {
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
fn max_safe_poly_inset(poly: &[(f64, f64)]) -> f64 {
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
fn try_bevel_z_rims(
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
fn min_poly_clearance_2d(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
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
fn try_bevel_z_rims_footprint(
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
fn bevel_general_polyhedron(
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

/// Exact Catmull-Clark subdivision (`levels` iterations) on closed manifold polyhedral meshes.
pub fn subsurf_catmull_clark(mesh: &PolyMesh, levels: usize, op_id: u32) -> PolyMesh {
    subsurf_catmull_clark_creased(mesh, levels, None, op_id)
}

/// Crease-aware Catmull-Clark subdivision: when `crease_deg` is `Some(deg)` (e.g. `Some(55.0)`),
/// edges with dihedral angle >= `deg` act as sharp Hoppe/DeRose semi-sharp creases (preventing
/// rim/dimension shrinkage on bowls, housings, and mechanical solids).
pub fn subsurf_catmull_clark_creased(
    mesh: &PolyMesh,
    levels: usize,
    crease_deg: Option<f64>,
    op_id: u32,
) -> PolyMesh {
    let cos_thresh = crease_deg.map(|d| d.to_radians().cos());
    let mut curr = mesh.clone();
    for _ in 0..levels.min(4) {
        curr = catmull_clark_step(&curr, cos_thresh, op_id);
    }
    curr
}

/// Zero-HashMap, sort-based Catmull-Clark subdivision step (with optional sharp-crease preservation).
fn catmull_clark_step(mesh: &PolyMesh, crease_cos: Option<f64>, op_id: u32) -> PolyMesh {
    let n_verts = mesh.verts.len();
    let n_faces = mesh.faces.len();

    let face_normals: Vec<Vec3> = if crease_cos.is_some() {
        (0..n_faces).map(|fi| mesh.face_normal(fi)).collect()
    } else {
        Vec::new()
    };

    // 1. Face points & vertex-face accumulation in a single pass
    let mut face_pts: Vec<Vec3> = Vec::with_capacity(n_faces);
    let mut v_face_sum = vec![Vec3::ZERO; n_verts];
    let mut v_face_cnt = vec![0u32; n_verts];
    let mut half_edges: Vec<(u64, u32)> = Vec::with_capacity(n_faces * 4);

    for (fi, f) in mesh.faces.iter().enumerate() {
        let k = f.verts.len();
        let mut sum = Vec3::ZERO;
        for &vi in &f.verts {
            sum += mesh.verts[vi];
        }
        let fp = if k > 0 { sum / (k as f64) } else { Vec3::ZERO };
        face_pts.push(fp);
        for i in 0..k {
            let vi = f.verts[i];
            let vj = f.verts[(i + 1) % k];
            v_face_sum[vi] += fp;
            v_face_cnt[vi] += 1;
            if vi != vj {
                let (u, v) = if vi < vj { (vi, vj) } else { (vj, vi) };
                half_edges.push((((u as u64) << 32) | (v as u64), fi as u32));
            }
        }
    }

    // 2. Sort half-edges to find unique edges, edge points, and vertex-edge averages (zero HashMaps!)
    half_edges.sort_unstable_by_key(|&(k, _)| k);

    let mut v_edge_sum = vec![Vec3::ZERO; n_verts];
    let mut v_edge_cnt = vec![0u32; n_verts];
    let mut v_bnd_sum = vec![Vec3::ZERO; n_verts];
    let mut v_bnd_cnt = vec![0u32; n_verts];

    let mut edge_keys: Vec<u64> = Vec::with_capacity(half_edges.len() / 2 + 1);
    let mut edge_pts: Vec<Vec3> = Vec::with_capacity(half_edges.len() / 2 + 1);

    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let key = half_edges[i].0;
        let u = (key >> 32) as usize;
        let v = (key & 0xFFFF_FFFF) as usize;
        let mut j = i + 1;
        while j < m && half_edges[j].0 == key {
            j += 1;
        }
        let run = j - i;
        let mid = (mesh.verts[u] + mesh.verts[v]) * 0.5;
        let is_sharp_crease = if run == 2 {
            if let Some(ct) = crease_cos {
                let f0 = half_edges[i].1 as usize;
                let f1 = half_edges[i + 1].1 as usize;
                face_normals[f0].dot(face_normals[f1]) < ct
            } else {
                false
            }
        } else {
            true
        };
        let ep = if run == 2 && !is_sharp_crease {
            (mesh.verts[u] + mesh.verts[v] + face_pts[half_edges[i].1 as usize] + face_pts[half_edges[i + 1].1 as usize]) * 0.25
        } else {
            mid
        };
        edge_keys.push(key);
        edge_pts.push(ep);

        v_edge_sum[u] += mid;
        v_edge_cnt[u] += 1;
        v_edge_sum[v] += mid;
        v_edge_cnt[v] += 1;
        if run == 1 || is_sharp_crease {
            v_bnd_sum[u] += mid;
            v_bnd_cnt[u] += 1;
            v_bnd_sum[v] += mid;
            v_bnd_cnt[v] += 1;
        }
        i = j;
    }

    let n_edges = edge_keys.len();
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.verts.reserve(n_verts + n_faces + n_edges);
    out.faces.reserve(n_faces * 4);

    // 3. Updated original vertices at indices 0..n_verts (DeRose crease/corner rules!)
    for vi in 0..n_verts {
        let p = mesh.verts[vi];
        let np = if v_bnd_cnt[vi] >= 3 {
            // Sharp corner (3+ crease edges meet): pin exact vertex position!
            p
        } else if v_bnd_cnt[vi] == 2 {
            // Smooth crease curve: (6*P + v_prev + v_next)/8 = 0.5*P + 0.25*(mid0 + mid1)
            v_bnd_sum[vi] * 0.25 + p * 0.5
        } else if v_bnd_cnt[vi] == 1 {
            (v_bnd_sum[vi] + p) * 0.5
        } else if v_face_cnt[vi] > 0 && v_edge_cnt[vi] == v_face_cnt[vi] {
            let n = v_face_cnt[vi] as f64;
            let inv_n = 1.0 / n;
            let inv_n2 = inv_n * inv_n;
            (v_face_sum[vi] + v_edge_sum[vi] * 2.0) * inv_n2 + p * ((n - 3.0) * inv_n)
        } else {
            p
        };
        out.verts.push(np);
    }

    // 4. Face points at n_verts..n_verts+n_faces
    let face_pt_base = out.verts.len();
    out.verts.extend_from_slice(&face_pts);

    // 5. Edge points at edge_pt_base..edge_pt_base+n_edges (already sorted by edge_key!)
    let edge_pt_base = out.verts.len();
    out.verts.extend_from_slice(&edge_pts);

    // 6. Emit one quad per face corner using O(log E) binary search in sorted `edge_keys`
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fp_idx = face_pt_base + fi;
        let k = f.verts.len();
        for ci in 0..k {
            let v_curr = f.verts[ci];
            let v_next = f.verts[(ci + 1) % k];
            let v_prev = f.verts[(ci + k - 1) % k];
            let k_next = if v_curr < v_next {
                ((v_curr as u64) << 32) | (v_next as u64)
            } else {
                ((v_next as u64) << 32) | (v_curr as u64)
            };
            let k_prev = if v_prev < v_curr {
                ((v_prev as u64) << 32) | (v_curr as u64)
            } else {
                ((v_curr as u64) << 32) | (v_prev as u64)
            };
            if v_curr == v_next || v_prev == v_curr {
                continue;
            }
            let Ok(idx_next) = edge_keys.binary_search(&k_next) else { continue };
            let Ok(idx_prev) = edge_keys.binary_search(&k_prev) else { continue };
            let e_next = edge_pt_base + idx_next;
            let e_prev = edge_pt_base + idx_prev;
            let mut nf = Face::new(smallvec![v_curr, e_next, fp_idx, e_prev], f.lineage, op_id);
            nf.tags = f.tags.clone();
            nf.mat_id = f.mat_id;
            out.faces.push(nf);
        }
    }
    out
}

/// Hollow a closed solid with wall thickness `t`, optionally opening the top face
/// (ideal for enclosures, cups, housings).
pub fn shell_solid(
    mesh: &PolyMesh,
    thickness: f64,
    open_top: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !thickness.is_finite() || thickness <= 1e-9 {
        return Err("shell thickness must be positive".into());
    }
    let bb = mesh.aabb();
    let sz = bb.size();
    let sx = (sz.x - 2.0 * thickness) / sz.x.max(1e-9);
    let sy = (sz.y - 2.0 * thickness) / sz.y.max(1e-9);
    if sx <= 0.01 || sy <= 0.01 {
        return Err("shell thickness exceeds part dimensions".into());
    }
    if open_top {
        if thickness >= sz.z * 0.99 {
            return Err("shell thickness exceeds part height".into());
        }
    } else {
        let sz_s = (sz.z - 2.0 * thickness) / sz.z.max(1e-9);
        if sz_s <= 0.01 {
            return Err("shell thickness exceeds part height".into());
        }
    }

    if let Some(ZPrismFootprint { z0, z1, outer, holes }) = extract_z_prism_footprint(mesh) {
        let inner_outer = offset_polygon_2d(&outer, thickness)
            .ok_or_else(|| "shell thickness exceeds wall or notch width".to_string())?;
        let mut inner_holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes.len());
        for hole in &holes {
            let ih = offset_polygon_2d(hole, thickness)
                .ok_or_else(|| "shell thickness exceeds hole offset clearance".to_string())?;
            if !loops_disjoint_and_contained(&inner_outer, &ih) {
                return Err("shell thickness exceeds wall clearance around hole".into());
            }
            for prev in &inner_holes {
                let overlap = prev.iter().any(|&p| point_in_poly_2d(p, &ih))
                    || ih.iter().any(|&p| point_in_poly_2d(p, prev))
                    || (0..prev.len()).any(|i| {
                        let a = prev[i];
                        let b = prev[(i + 1) % prev.len()];
                        (0..ih.len()).any(|j| segs_properly_intersect(a, b, ih[j], ih[(j + 1) % ih.len()]))
                    });
                if overlap {
                    return Err("shell thickness exceeds clearance between adjacent holes".into());
                }
            }
            inner_holes.push(ih);
        }
        let z_floor = z0 + thickness;
        let z_top_ext = if open_top {
            z1 + thickness.max(0.05 * sz.z.max(1e-6))
        } else {
            z1 - thickness
        };
        let mut cavity = if inner_holes.is_empty() {
            make_extrude_2d(&inner_outer, z_floor, z_top_ext, op_id)?
        } else {
            make_extrude_2d_with_holes(&inner_outer, &inner_holes, z_floor, z_top_ext, op_id)?
        };
        // Offset vertical analytic cylinders (outer curved walls, vertical corner fillets, and
        // through-hole bosses) inward by `thickness`. Snap polygon-mitered arc vertices onto the
        // exact analytic offset radius `R ± thickness` (eliminating `t * (sec(theta/2) - 1)` chord
        // miter drift) so shelled enclosures and cups export as 100% exact analytic B-Reps.
        let offset_cyls: Vec<(AnalyticSurface, bool, f64)> = collect_z_cylinder_surfaces(mesh)
            .into_iter()
            .filter_map(|(surf, ss)| {
                let r_orig = match surf {
                    AnalyticSurface::Cylinder { radius, .. } => radius,
                    _ => return None,
                };
                let d = if ss { -thickness } else { thickness };
                surf.offset(d).map(|off| (off, ss, r_orig))
            })
            .collect();
        if !offset_cyls.is_empty() {
            // Collect per-vertex incident vertical side-face normals on `cavity`.
            let nv = cavity.verts.len();
            let mut v_side_normals: Vec<SmallVec<[Vec3; 2]>> = vec![SmallVec::new(); nv];
            for fi in 0..cavity.faces.len() {
                let n = cavity.face_normal(fi);
                if n.len_sq() > 0.5 && n.z.abs() < 0.25 {
                    for &vi in &cavity.faces[fi].verts {
                        v_side_normals[vi].push(n);
                    }
                }
            }
            for (vi, side_normals) in v_side_normals.iter().enumerate() {
                if side_normals.is_empty() {
                    continue;
                }
                let p = cavity.verts[vi];
                for &(surf, ss, r_orig) in &offset_cyls {
                    let AnalyticSurface::Cylinder { origin, radius: r_off, .. } = surf else {
                        continue;
                    };
                    let dx = p.x - origin.x;
                    let dy = p.y - origin.y;
                    let r = dx.hypot(dy);
                    if r < 1e-9 {
                        continue;
                    }
                    // Polygon-edge mitering shifts inscribed arc vertices strictly inward (`r < r_off`
                    // for convex `ss=true`, `r > r_off` for concave `ss=false`). At a flat-wall
                    // tangent point (`r > r_off` for convex), project along the flat wall to the exact
                    // tangent point (`r == r_off`) instead of pulling it off the flat wall!
                    let max_miter = (0.12 * thickness).min(0.25 * r_orig).max(1e-4);
                    if (r - r_off).abs() > max_miter || (r - r_off).abs() < 1e-12 {
                        continue;
                    }
                    let radial = Vec3::new(dx / r, dy / r, 0.0);
                    let expected_n = if ss { radial } else { -radial };
                    let inward_sag = if ss { r < r_off } else { r > r_off };
                    if inward_sag && side_normals.iter().all(|&fnrm| fnrm.dot(expected_n) > 0.85) {
                        cavity.verts[vi].x = origin.x + radial.x * r_off;
                        cavity.verts[vi].y = origin.y + radial.y * r_off;
                        break;
                    } else if !inward_sag && side_normals.len() == 2 {
                        // Tangent transition between a flat wall (normal `n_flat` exact at distance
                        // `r_off` from `origin`) and the first fillet chord: snap strictly along
                        // the flat wall so the flat wall stays planar AND the fillet touches at `r_off`.
                        let mut snapped = false;
                        for &n_flat in side_normals {
                            let d_flat = (p - origin).dot(n_flat);
                            if (d_flat.abs() - r_off).abs() < 1e-6 {
                                let sign = if d_flat >= 0.0 { 1.0 } else { -1.0 };
                                cavity.verts[vi].x = origin.x + n_flat.x * (sign * r_off);
                                cavity.verts[vi].y = origin.y + n_flat.y * (sign * r_off);
                                snapped = true;
                                break;
                            }
                        }
                        if snapped {
                            break;
                        }
                    }
                }
            }
            let cands: Vec<(AnalyticSurface, bool)> =
                offset_cyls.iter().map(|&(s, ss, _)| (s, ss)).collect();
            tag_matching_curved_surfaces(&mut cavity, &cands);
        }
        return boolean_op(mesh, &cavity, BoolOp::Difference, Some("cavity"), op_id);
    }

    crate::deform::solidify_mesh(mesh, thickness, -1.0, open_top, op_id)
}

/// Mirror a mesh across the X=0, Y=0, or Z=0 plane, optionally unioning with the original.
pub fn mirror_mesh(mesh: &PolyMesh, axis: char, union_with_orig: bool, op_id: u32) -> Result<PolyMesh, String> {
    let mut m = mesh.clone();
    match axis.to_ascii_lowercase() {
        'x' => m.scale(Vec3::new(-1.0, 1.0, 1.0)),
        'y' => m.scale(Vec3::new(1.0, -1.0, 1.0)),
        'z' => m.scale(Vec3::new(1.0, 1.0, -1.0)),
        _ => return Err(format!("invalid mirror axis '{axis}' (use x, y, z)")),
    }
    if union_with_orig {
        boolean_op(mesh, &m, BoolOp::Union, Some("mirror"), op_id)
    } else {
        Ok(m)
    }
}

/// Repeat a mesh linearly (defaulting to union for overlapping instances; pairwise-disjoint
/// instances use an O(1) AABB fast-path with zero CSG overhead).
/// Allows up to 256 total instances while bounding overlapping CSG unions at 64.
pub fn array_linear(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_linear_bounded(mesh, count, step, union_all, 0, op_id)
}

pub fn array_linear_bounded(
    mesh: &PolyMesh,
    count: usize,
    step: Vec3,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("array count must be >= 1".into());
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut acc = mesh.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(mesh.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = mesh.clone();
        inst.translate(step * (i as f64));
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping array CSG unions exceed limit ({MAX_CSG_UNIONS}); separate instances or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

/// Repeat a mesh radially around the specified axis (`'x'`, `'y'`, or `'z'`), optionally
/// offset radially by `radius` before rotating.
/// Pairwise-disjoint instances use an O(1) AABB fast-path with zero CSG overhead (up to 256
/// total instances; overlapping CSG unions bounded at 64).
pub fn array_radial_ex(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex_bounded(mesh, count, radius, axis, union_all, 0, op_id)
}

pub fn array_radial_ex_bounded(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    axis: char,
    union_all: bool,
    max_faces: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if count == 0 {
        return Err("radial array count must be >= 1".into());
    }
    if !radius.is_finite() {
        return Err("radial array radius must be finite".into());
    }
    let ax = axis.to_ascii_lowercase();
    if !matches!(ax, 'x' | 'y' | 'z') {
        return Err(format!("invalid radial array axis '{axis}' (use x, y, or z)"));
    }
    const MAX_TOTAL: usize = 256;
    const MAX_CSG_UNIONS: usize = 64;
    if count > MAX_TOTAL {
        return Err(format!("radial array count {count} exceeds limit ({MAX_TOTAL})"));
    }
    let mut base = mesh.clone();
    if radius.abs() > 1e-12 {
        let offset = match ax {
            'x' => Vec3::new(0.0, radius, 0.0),
            'y' => Vec3::new(radius, 0.0, 0.0),
            _ => Vec3::new(radius, 0.0, 0.0),
        };
        base.translate(offset);
    }
    let mut acc = base.clone();
    let mut inst_bbs: Vec<crate::math::Aabb> = Vec::with_capacity(count);
    inst_bbs.push(base.aabb());
    let mut csg_unions = 0usize;
    for i in 1..count {
        let mut inst = base.clone();
        let ang = 360.0 * (i as f64) / (count as f64);
        match ax {
            'x' => inst.rotate_deg(ang, 0.0, 0.0),
            'y' => inst.rotate_deg(0.0, ang, 0.0),
            _ => inst.rotate_deg(0.0, 0.0, ang),
        }
        let ibb = inst.aabb();
        if union_all && inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
            csg_unions += 1;
            if csg_unions > MAX_CSG_UNIONS {
                return Err(format!(
                    "overlapping radial array CSG unions exceed limit ({MAX_CSG_UNIONS}); increase r or reduce count"
                ));
            }
            acc = boolean_op(&acc, &inst, BoolOp::Union, None, op_id)?;
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array union exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        } else {
            acc.append_mesh(&inst);
            if max_faces > 0 && acc.faces.len() > max_faces {
                return Err(format!(
                    "radial array exceeded face limit ({} > {max_faces}); reduce count or simplify input",
                    acc.faces.len()
                ));
            }
        }
        inst_bbs.push(ibb);
    }
    Ok(acc)
}

/// Repeat a mesh radially around the Z axis, optionally offset radially by `radius` along +X before rotating.
pub fn array_radial_with_radius(
    mesh: &PolyMesh,
    count: usize,
    radius: f64,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, radius, 'z', union_all, op_id)
}

/// Repeat a mesh radially around the Z axis (zero radial offset).
pub fn array_radial(
    mesh: &PolyMesh,
    count: usize,
    union_all: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    array_radial_ex(mesh, count, 0.0, 'z', union_all, op_id)
}

/// Topology-preserving Quadric Error Metric (QEM) mesh decimation with Edelsbrunner Link-Condition.
/// Reduces face count toward `target_ratio` (in `(0.05..=1.0]`) or `target_faces` while keeping
/// watertight manifold solids watertight (`NM=0`) and preventing normal flips.
pub fn decimate_mesh(
    mesh: &PolyMesh,
    target_ratio: f64,
    target_faces: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    use std::cmp::Ordering;
    use std::collections::{BinaryHeap, HashSet};

    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("decimate: empty mesh".into());
    }
    if !target_ratio.is_finite() || target_ratio <= 0.0 {
        return Err(format!("decimate: ratio must be finite and > 0 (got {target_ratio})"));
    }
    let ratio = target_ratio.clamp(0.05, 1.0);
    // Triangulate into working mesh
    let mut verts: Vec<Vec3> = mesh.verts.clone();
    let mut tris: Vec<([usize; 3], u16, SmallVec<[String; 2]>)> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for tri in mesh.triangulate_face(fi) {
            if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                tris.push((tri, f.mat_id, f.tags.clone()));
            }
        }
    }
    let orig_tris = tris.len();
    let goal = target_faces
        .map(|tf| tf.max(4))
        .unwrap_or_else(|| ((orig_tris as f64) * ratio).round().max(4.0) as usize);
    if orig_tris <= goal {
        return Ok(mesh.clone());
    }

    // Per-vertex 4x4 symmetric Quadric Error Matrix stored as 10 upper-triangular floats
    #[derive(Clone, Copy, Default)]
    struct Quadric([f64; 10]);
    impl Quadric {
        #[inline]
        fn from_plane(a: f64, b: f64, c: f64, d: f64) -> Self {
            Self([
                a * a, a * b, a * c, a * d,
                b * b, b * c, b * d,
                c * c, c * d,
                d * d,
            ])
        }
        #[inline]
        fn add_assign(&mut self, o: &Quadric) {
            for i in 0..10 { self.0[i] += o.0[i]; }
        }
        #[inline]
        fn add(&self, o: &Quadric) -> Quadric {
            let mut r = Quadric::default();
            for i in 0..10 { r.0[i] = self.0[i] + o.0[i]; }
            r
        }
        #[inline]
        fn eval(&self, p: Vec3) -> f64 {
            let (x, y, z) = (p.x, p.y, p.z);
            let q = &self.0;
            (x * (q[0] * x + 2.0 * (q[1] * y + q[2] * z + q[3]))
                + y * (q[4] * y + 2.0 * (q[5] * z + q[6]))
                + z * (q[7] * z + 2.0 * q[8])
                + q[9])
            .max(0.0)
        }
    }

    let mut quadrics = vec![Quadric::default(); verts.len()];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut alive_tri = vec![true; tris.len()];
    let mut alive_vert = vec![true; verts.len()];

    for (ti, (t, _, _)) in tris.iter().enumerate() {
        let p0 = verts[t[0]];
        let p1 = verts[t[1]];
        let p2 = verts[t[2]];
        let cr = (p1 - p0).cross(p2 - p0);
        let area2 = cr.len();
        if area2 > 1e-12 {
            let scale = (area2 * 0.5).sqrt().max(1e-4) / area2;
            let nw = cr * scale;
            let dw = -nw.dot(p0);
            let pq = Quadric::from_plane(nw.x, nw.y, nw.z, dw);
            for &vi in t {
                quadrics[vi].add_assign(&pq);
            }
        }
        for &vi in t {
            v_tris[vi].push(ti);
        }
    }

    #[derive(Clone, Copy)]
    struct EdgeItem {
        cost: f64,
        u: usize,
        v: usize,
        ver_u: u32,
        ver_v: u32,
        best_pt: Vec3,
    }
    impl PartialEq for EdgeItem {
        fn eq(&self, other: &Self) -> bool {
            self.cost.total_cmp(&other.cost) == Ordering::Equal
                && self.u == other.u
                && self.v == other.v
        }
    }
    impl Eq for EdgeItem {}
    impl PartialOrd for EdgeItem {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
    }
    impl Ord for EdgeItem {
        fn cmp(&self, other: &Self) -> Ordering {
            other.cost.total_cmp(&self.cost).then_with(|| self.u.cmp(&other.u)).then_with(|| self.v.cmp(&other.v))
        }
    }

    let qem_aabb_pad: f64 = 0.25;
    let qem_det_eps: f64 = 1e-8;
    let eval_edge = |u: usize, v: usize, verts: &[Vec3], quadrics: &[Quadric]| -> (f64, Vec3) {
        let q = quadrics[u].add(&quadrics[v]);
        let pu = verts[u];
        let pv = verts[v];
        let pm = (pu + pv) * 0.5;
        let mut best = (q.eval(pm), pm);
        let eu = q.eval(pu);
        if eu < best.0 { best = (eu, pu); }
        let ev = q.eval(pv);
        if ev < best.0 { best = (ev, pv); }

        // Exact Garland-Heckbert 3x3 symmetric QEM optimal point: A * x = -b
        let a00 = q.0[0]; let a01 = q.0[1]; let a02 = q.0[2]; let b0 = -q.0[3];
        let a11 = q.0[4]; let a12 = q.0[5]; let b1 = -q.0[6];
        let a22 = q.0[7]; let b2 = -q.0[8];
        let c00 = a11 * a22 - a12 * a12;
        let c01 = a02 * a12 - a01 * a22;
        let c02 = a01 * a12 - a02 * a11;
        let det = a00 * c00 + a01 * c01 + a02 * c02;
        if det.abs() > qem_det_eps {
            let inv_d = 1.0 / det;
            let c11 = a00 * a22 - a02 * a02;
            let c12 = a01 * a02 - a00 * a12;
            let c22 = a00 * a11 - a01 * a01;
            let opt = Vec3::new(
                (c00 * b0 + c01 * b1 + c02 * b2) * inv_d,
                (c01 * b0 + c11 * b1 + c12 * b2) * inv_d,
                (c02 * b0 + c12 * b1 + c22 * b2) * inv_d,
            );
            let elen = (pu - pv).len() * qem_aabb_pad;
            let mn = Vec3::new(pu.x.min(pv.x) - elen, pu.y.min(pv.y) - elen, pu.z.min(pv.z) - elen);
            let mx = Vec3::new(pu.x.max(pv.x) + elen, pu.y.max(pv.y) + elen, pu.z.max(pv.z) + elen);
            if opt.x.is_finite() && opt.y.is_finite() && opt.z.is_finite()
                && opt.x >= mn.x && opt.x <= mx.x
                && opt.y >= mn.y && opt.y <= mx.y
                && opt.z >= mn.z && opt.z <= mx.z
            {
                let eo = q.eval(opt);
                if eo < best.0 {
                    best = (eo, opt);
                }
            }
        }
        let len_pen = (pu - pv).len_sq() * 1e-10;
        (best.0 + len_pen, best.1)
    };

    let mut vert_ver = vec![0u32; verts.len()];
    let mut seen_edges: HashSet<(usize, usize)> = HashSet::with_capacity(tris.len() * 2);
    let mut heap: BinaryHeap<EdgeItem> = BinaryHeap::with_capacity(tris.len() * 2);

    for (t, _, _) in &tris {
        for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = if a < b { (a, b) } else { (b, a) };
            if seen_edges.insert(e) {
                let (cost, best_pt) = eval_edge(e.0, e.1, &verts, &quadrics);
                heap.push(EdgeItem { cost, u: e.0, v: e.1, ver_u: 0, ver_v: 0, best_pt });
            }
        }
    }

    let mut live_count = orig_tris;
    let mut nbrs_u: Vec<usize> = Vec::with_capacity(16);
    let mut nbrs_v: Vec<usize> = Vec::with_capacity(16);

    while live_count > goal {
        let Some(item) = heap.pop() else { break };
        let (u, v) = (item.u, item.v);
        if !alive_vert[u] || !alive_vert[v] || vert_ver[u] != item.ver_u || vert_ver[v] != item.ver_v {
            continue;
        }

        // Gather neighbors of u and v across live incident triangles
        nbrs_u.clear();
        nbrs_v.clear();
        let mut shared_tris = 0usize;
        for &ti in &v_tris[u] {
            if !alive_tri[ti] { continue; }
            let t = tris[ti].0;
            let has_v = t[0] == v || t[1] == v || t[2] == v;
            if has_v { shared_tris += 1; }
            for &w in &t {
                if w != u && !nbrs_u.contains(&w) { nbrs_u.push(w); }
            }
        }
        if shared_tris != 2 {
            // Skip boundary or non-2-manifold edges to guarantee closed manifold preservation
            continue;
        }
        for &ti in &v_tris[v] {
            if !alive_tri[ti] { continue; }
            for &w in &tris[ti].0 {
                if w != v && !nbrs_v.contains(&w) { nbrs_v.push(w); }
            }
        }

        // Full Edelsbrunner Link-Condition:
        // 0-simplex: lk(u) ∩ lk(v) must equal the 2 opposite vertices (c0, c1) of the shared tris.
        // 1-simplex: (c0, c1) cannot simultaneously form surviving triangles with both u and v
        // (which collapses a 4-tri tetrahedron component into two zero-volume opposing triangles).
        let mut common_verts = [0usize; 2];
        let mut common = 0usize;
        for &w in &nbrs_u {
            if w != v && nbrs_v.contains(&w) {
                if common < 2 {
                    common_verts[common] = w;
                }
                common += 1;
            }
        }
        if common != 2 {
            continue;
        }
        let (c0, c1) = (common_verts[0], common_verts[1]);
        let u_has_c0c1 = v_tris[u].iter().any(|&ti| {
            alive_tri[ti] && {
                let t = tris[ti].0;
                t.contains(&c0) && t.contains(&c1)
            }
        });
        let v_has_c0c1 = v_tris[v].iter().any(|&ti| {
            alive_tri[ti] && {
                let t = tris[ti].0;
                t.contains(&c0) && t.contains(&c1)
            }
        });
        if u_has_c0c1 && v_has_c0c1 {
            continue;
        }

        // Normal-flip & degeneracy check on all surviving incident triangles
        let new_p = item.best_pt;
        if !new_p.is_finite() {
            continue;
        }
        let mut bad = false;
        for &ti in v_tris[u].iter().chain(v_tris[v].iter()) {
            if !alive_tri[ti] { continue; }
            let t = tris[ti].0;
            if (t[0] == u || t[1] == u || t[2] == u) && (t[0] == v || t[1] == v || t[2] == v) {
                continue; // collapsed triangle
            }
            let old_n = (verts[t[1]] - verts[t[0]]).cross(verts[t[2]] - verts[t[0]]);
            let old_l = old_n.len();
            if old_l < 1e-12 { continue; }
            let p0 = if t[0] == u || t[0] == v { new_p } else { verts[t[0]] };
            let p1 = if t[1] == u || t[1] == v { new_p } else { verts[t[1]] };
            let p2 = if t[2] == u || t[2] == v { new_p } else { verts[t[2]] };
            let new_n = (p1 - p0).cross(p2 - p0);
            let new_l = new_n.len();
            if new_l < 1e-12 || (old_n.dot(new_n) / (old_l * new_l)) < 0.25 {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }

        // Perform collapse: merge v into u at new_p
        verts[u] = new_p;
        quadrics[u] = quadrics[u].add(&quadrics[v]);
        alive_vert[v] = false;
        vert_ver[u] = vert_ver[u].wrapping_add(1);

        let moved = std::mem::take(&mut v_tris[v]);
        for ti in moved {
            if !alive_tri[ti] { continue; }
            let t = &mut tris[ti].0;
            if t[0] == u || t[1] == u || t[2] == u {
                alive_tri[ti] = false;
                live_count = live_count.saturating_sub(1);
            } else {
                for slot in t.iter_mut() {
                    if *slot == v { *slot = u; }
                }
                v_tris[u].push(ti);
            }
        }
        v_tris[u].retain(|&ti| alive_tri[ti]);

        // Re-score incident edges of u
        let mut uniq_n: Vec<usize> = Vec::with_capacity(16);
        for &ti in &v_tris[u] {
            for &w in &tris[ti].0 {
                if w != u && alive_vert[w] && !uniq_n.contains(&w) {
                    uniq_n.push(w);
                }
            }
        }
        for w in uniq_n {
            let (a, b) = if u < w { (u, w) } else { (w, u) };
            let (cost, best_pt) = eval_edge(a, b, &verts, &quadrics);
            heap.push(EdgeItem { cost, u: a, v: b, ver_u: vert_ver[a], ver_v: vert_ver[b], best_pt });
        }
    }

    // Compact live vertices and triangles into output PolyMesh
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    let mut remap: Vec<Option<usize>> = vec![None; verts.len()];
    for (ti, (t, mat_id, tags)) in tris.into_iter().enumerate() {
        if !alive_tri[ti] { continue; }
        let mut nv = SmallVec::<[usize; 4]>::new();
        for vi in t {
            let mapped = match remap[vi] {
                Some(id) => id,
                None => {
                    let id = out.add_vert(verts[vi]);
                    remap[vi] = Some(id);
                    id
                }
            };
            nv.push(mapped);
        }
        let fi = out.add_face(nv, op_id, None);
        out.faces[fi].mat_id = mat_id;
        out.faces[fi].tags = tags;
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Volume-preserving Taubin (lambda/mu) surface smoothing in place.
/// Pins boundary vertices on open shells so rims and holes never shrink.
pub fn taubin_smooth_in_place(mesh: &mut PolyMesh, iters: usize, lambda: f64, mu: f64) {
    if iters == 0 || mesh.verts.is_empty() || mesh.faces.is_empty() {
        return;
    }
    let nv = mesh.verts.len();
    let mut edge_counts: HashMap<(usize, usize), usize> = HashMap::new();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &mesh.faces {
        let m = f.verts.len();
        if m < 3 {
            continue;
        }
        for i in 0..m {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % m];
            if a >= nv || b >= nv || a == b {
                continue;
            }
            *edge_counts.entry(edge_key(a, b)).or_insert(0) += 1;
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    for nbrs in &mut adj {
        nbrs.sort_unstable();
        nbrs.dedup();
    }
    let mut is_boundary = vec![false; nv];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt < 2 {
            is_boundary[a] = true;
            is_boundary[b] = true;
        }
    }
    let mut buf = vec![Vec3::ZERO; nv];
    for _ in 0..iters {
        for &factor in &[lambda, mu] {
            for i in 0..nv {
                if is_boundary[i] || adj[i].is_empty() {
                    buf[i] = mesh.verts[i];
                    continue;
                }
                let mut avg = Vec3::ZERO;
                for &nb in &adj[i] {
                    avg = avg + mesh.verts[nb];
                }
                avg = avg * (1.0 / adj[i].len() as f64);
                buf[i] = mesh.verts[i] + (avg - mesh.verts[i]) * factor;
            }
            mesh.verts.copy_from_slice(&buf);
        }
    }
}

/// Repairs mesh topology via [`crate::repair::repair_topology`] (welding, duplicate/degenerate
/// removal, non-manifold fin pruning, pinch-vertex splitting, BFS winding harmonization, open-hole
/// capping, and outward winding) plus optional cotangent-Laplacian fairing (`smooth_iters`).
pub fn repair_mesh(
    mesh: &PolyMesh,
    weld_tol: f64,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("repair: empty mesh".into());
    }
    if !weld_tol.is_finite() || weld_tol < 0.0 {
        return Err(format!("repair: weld tolerance must be finite and >= 0 (got {weld_tol})"));
    }
    let diag = mesh.aabb().size().len().max(1e-6);
    let tol = if weld_tol > 0.0 { weld_tol } else { diag * 1e-6 };
    let (mut repaired, _stats) = crate::repair::repair_topology(mesh, tol, 0.0, true, op_id);
    if repaired.faces.is_empty() {
        return Err("repair: all faces were degenerate".into());
    }
    if smooth_iters > 0 {
        let tau = (smooth_iters as f64 * 0.0025).clamp(0.001, 0.05);
        repaired = crate::repair::fair_mesh_cotangent(&repaired, tau, 40.0, true);
    }
    Ok(repaired)
}

/// Bridges two disjoint selected faces/regions with a smooth multi-segment watertight tube,
/// removing the interior cap faces and stitching intermediate rings with optional radial bulge (`profile`).
pub fn bridge_face_loops(
    mesh: &PolyMesh,
    sel_a: &FaceSelector,
    sel_b: &FaceSelector,
    segs: usize,
    profile: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !profile.is_finite() {
        return Err(format!("bridge: profile must be finite (got {profile})"));
    }
    let faces_a = sel_a.select(mesh);
    let faces_b = sel_b.select(mesh);
    if faces_a.is_empty() || faces_b.is_empty() {
        return Err("bridge: both face selectors must match at least one face".into());
    }
    let set_a: HashSet<usize> = faces_a.iter().copied().collect();
    let set_b: HashSet<usize> = faces_b.iter().copied().collect();
    if set_a.iter().any(|f| set_b.contains(f)) {
        return Err("bridge: selected face sets A and B must be disjoint".into());
    }

    let extract_boundary_loop = |face_ids: &[usize]| -> Result<(Vec<usize>, Vec3, Vec3), String> {
        let mut dir_edges: HashMap<(usize, usize), usize> = HashMap::new();
        let mut n_sum = Vec3::ZERO;
        let mut c_sum = Vec3::ZERO;
        let mut area_sum = 0.0;
        for &fi in face_ids {
            let area = mesh.face_area(fi).max(1e-12);
            n_sum = n_sum + mesh.face_normal(fi) * area;
            c_sum = c_sum + mesh.face_centroid(fi) * area;
            area_sum += area;
            let vs = &mesh.faces[fi].verts;
            for i in 0..vs.len() {
                let u = vs[i];
                let v = vs[(i + 1) % vs.len()];
                if let Some(rev) = dir_edges.get_mut(&(v, u)) {
                    if *rev > 0 {
                        *rev -= 1;
                        if *rev == 0 {
                            dir_edges.remove(&(v, u));
                        }
                        continue;
                    }
                }
                *dir_edges.entry((u, v)).or_insert(0) += 1;
            }
        }
        let mut next_map: HashMap<usize, usize> = HashMap::new();
        for (&(u, v), &cnt) in &dir_edges {
            if cnt > 0 {
                next_map.insert(u, v);
            }
        }
        if next_map.len() < 3 {
            return Err("bridge: selected region has no valid boundary loop".into());
        }
        let start = *next_map.keys().min().ok_or("bridge: empty boundary")?;
        let mut lp = Vec::with_capacity(next_map.len());
        let mut cur = start;
        for _ in 0..next_map.len() {
            lp.push(cur);
            cur = *next_map.get(&cur).ok_or("bridge: disconnected boundary loop")?;
        }
        if cur != start {
            return Err("bridge: selected region must have a single closed boundary loop".into());
        }
        let normal = n_sum.normalized();
        let centroid = c_sum * (1.0 / area_sum.max(1e-12));
        Ok((lp, normal, centroid))
    };

    let (loop_a, norm_a, cen_a) = extract_boundary_loop(&faces_a)?;
    let (mut loop_b, norm_b, cen_b) = extract_boundary_loop(&faces_b)?;
    if loop_a.len() != loop_b.len() {
        return Err(format!(
            "bridge: boundary loops must have equal vertex counts (got {} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }

    loop_b.reverse();
    let n = loop_a.len();
    let mut best_shift = 0usize;
    let mut best_cost = f64::INFINITY;
    for shift in 0..n {
        let mut cost = 0.0;
        for i in 0..n {
            let pa = mesh.verts[loop_a[i]];
            let pb = mesh.verts[loop_b[(i + shift) % n]];
            cost += (pb - pa).len_sq();
        }
        if cost < best_cost {
            best_cost = cost;
            best_shift = shift;
        }
    }
    loop_b.rotate_left(best_shift);

    let mut out = mesh.clone();
    let mut kept_faces = Vec::with_capacity(out.faces.len());
    for (fi, f) in out.faces.into_iter().enumerate() {
        if !set_a.contains(&fi) && !set_b.contains(&fi) {
            kept_faces.push(f);
        }
    }
    out.faces = kept_faces;

    let segs = segs.clamp(1, 32);
    let dist = (cen_b - cen_a).len().max(1e-6);
    let tang_scale = dist * 0.45;
    let ta = norm_a * tang_scale;
    let tb = (norm_b * -1.0) * tang_scale;

    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(segs + 1);
    rings.push(loop_a.clone());
    for s in 1..segs {
        let t = s as f64 / segs as f64;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let bulge = (std::f64::consts::PI * t).sin() * profile;
        let ring_center = cen_a * h00 + ta * h10 + cen_b * h01 + tb * h11;
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let pa = mesh.verts[loop_a[i]];
            let pb = mesh.verts[loop_b[i]];
            let base = pa * h00 + ta * h10 + pb * h01 + tb * h11;
            let radial = base - ring_center;
            let p = base + radial * bulge;
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }
    rings.push(loop_b);

    for s in 0..segs {
        let r0 = &rings[s];
        let r1 = &rings[s + 1];
        for i in 0..n {
            let j = (i + 1) % n;
            out.add_face(smallvec![r0[i], r0[j], r1[j], r1[i]], op_id, Some("bridge"));
        }
    }
    out.ensure_outward_winding();
    Ok(out)
}

/// Parameters for painting or baking per-face-corner vertex colors (`COLOR_0` in glTF 2.0).
#[derive(Debug, Clone)]
pub struct VColorParams {
    /// Optional face selector (`None` = all faces).
    pub selector: Option<FaceSelector>,
    /// Solid base color in display sRGB + alpha (used when `low`/`high` are not set).
    pub color: Option<[f32; 4]>,
    /// Optional gradient low-end color (display sRGB + alpha) along `axis`.
    pub low: Option<[f32; 4]>,
    /// Optional gradient high-end color (display sRGB + alpha) along `axis`.
    pub high: Option<[f32; 4]>,
    /// Gradient axis: `0` = X, `1` = Y, `2` = Z (default `2`).
    pub axis: usize,
    /// Optional directional light vector for baked shading (normalized internally).
    pub sun: Option<Vec3>,
    /// Optional shadow tint color (display sRGB + alpha); when `None`, blends toward `base * ambient`.
    pub shadow: Option<[f32; 4]>,
    /// Ambient floor in `[0, 1]` when baking directional shading without explicit `shadow` (default `0.35`).
    pub ambient: f32,
    /// Stepped toon ramp count (`0` = smooth half-Lambert, `>= 2` = discrete toon bands, e.g. `3`).
    pub steps: u32,
    /// Underside / ground-base ambient occlusion strength in `[0, 1]` (default `0.0`).
    pub ao: f32,
    /// When `true`, multiplies into existing corner colors instead of replacing them.
    pub multiply: bool,
}

impl Default for VColorParams {
    fn default() -> Self {
        Self {
            selector: None,
            color: None,
            low: None,
            high: None,
            axis: 2,
            sun: None,
            shadow: None,
            ambient: 0.35,
            steps: 0,
            ao: 0.0,
            multiply: false,
        }
    }
}

/// Paint or bake per-face-corner vertex colors (`Face::colors`, display sRGB RGBA) for
/// glTF 2.0 `COLOR_0` export: solid face painting, axis gradients, directional/toon shading,
/// and underside/base ambient occlusion darkening.
pub fn op_vcolor(mesh: &PolyMesh, params: &VColorParams) -> Result<PolyMesh, String> {
    if params.axis > 2 {
        return Err(format!("vcolor: axis must be 0 (x), 1 (y), or 2 (z) (got {})", params.axis));
    }
    if !params.ambient.is_finite() || !(0.0..=1.0).contains(&params.ambient) {
        return Err(format!("vcolor: ambient must be in [0, 1] (got {})", params.ambient));
    }
    if !params.ao.is_finite() || !(0.0..=1.0).contains(&params.ao) {
        return Err(format!("vcolor: ao must be in [0, 1] (got {})", params.ao));
    }
    if params.steps == 1 {
        return Err("vcolor: steps must be 0 (smooth) or >= 2 (toon bands)".into());
    }

    let do_shade = params.sun.is_some() || params.steps >= 2 || params.shadow.is_some();
    let sun_dir = if do_shade {
        let raw = params.sun.unwrap_or(Vec3::new(0.4, -0.4, 0.8));
        if raw.len_sq() <= 1e-12 || !raw.x.is_finite() || !raw.y.is_finite() || !raw.z.is_finite() {
            return Err("vcolor: sun direction must be a finite non-zero vector".into());
        }
        raw.normalized()
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };

    let mut out = mesh.clone();
    let bb = out.aabb();
    let (ax_min, ax_span) = if bb.is_valid() {
        let (lo, hi) = match params.axis {
            0 => (bb.min.x, bb.max.x),
            1 => (bb.min.y, bb.max.y),
            _ => (bb.min.z, bb.max.z),
        };
        (lo, (hi - lo).max(1e-9))
    } else {
        (0.0, 1.0)
    };
    let (z_min, z_span) = if bb.is_valid() {
        (bb.min.z, (bb.max.z - bb.min.z).max(1e-9))
    } else {
        (0.0, 1.0)
    };

    let selected: Vec<bool> = match &params.selector {
        Some(sel) => {
            let mut flags = vec![false; out.faces.len()];
            for fi in sel.select(&out) {
                if fi < flags.len() {
                    flags[fi] = true;
                }
            }
            flags
        }
        None => vec![true; out.faces.len()],
    };

    let corner_normals = if out.smooth_angle_deg.is_some() {
        Some(out.compute_corner_normals())
    } else {
        None
    };

    for (fi, &is_sel) in selected.iter().enumerate() {
        if !is_sel {
            continue;
        }
        let face_n = out.face_normal(fi);
        let n_verts = out.faces[fi].verts.len();
        let has_prev = out.faces[fi].colors.len() == n_verts;
        let prev_colors = if has_prev {
            out.faces[fi].colors.clone()
        } else {
            Vec::new()
        };

        let mut new_colors = Vec::with_capacity(n_verts);
        for (ci, &vi) in out.faces[fi].verts.iter().enumerate() {
            let p = out.verts[vi];
            let n = corner_normals
                .as_ref()
                .and_then(|cn| cn.get(fi))
                .and_then(|fnv| fnv.get(ci))
                .copied()
                .unwrap_or(face_n);

            // 1. Base color: gradient (low..high) > explicit color > existing corner color > white
            let mut rgba = if let (Some(lo_c), Some(hi_c)) = (params.low, params.high) {
                let coord = match params.axis {
                    0 => p.x,
                    1 => p.y,
                    _ => p.z,
                };
                let t = ((coord - ax_min) / ax_span).clamp(0.0, 1.0) as f32;
                [
                    lo_c[0] + (hi_c[0] - lo_c[0]) * t,
                    lo_c[1] + (hi_c[1] - lo_c[1]) * t,
                    lo_c[2] + (hi_c[2] - lo_c[2]) * t,
                    lo_c[3] + (hi_c[3] - lo_c[3]) * t,
                ]
            } else if let Some(c) = params.color {
                c
            } else if has_prev && !params.multiply {
                prev_colors[ci]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };

            // 2. Directional / stepped toon shading
            if do_shade {
                let ndl = n.dot(sun_dir).clamp(-1.0, 1.0) as f32;
                let half_lambert = (0.5 * ndl + 0.5).clamp(0.0, 1.0);
                let factor = if params.steps >= 2 {
                    let s = params.steps as f32;
                    ((half_lambert * s).floor().min(s - 1.0)) / (s - 1.0)
                } else {
                    half_lambert
                };
                if let Some(sh) = params.shadow {
                    for (ch, &sh_c) in rgba.iter_mut().zip(&sh).take(3) {
                        *ch = sh_c + (*ch - sh_c) * factor;
                    }
                } else {
                    let shade = params.ambient + (1.0 - params.ambient) * factor;
                    for ch in rgba.iter_mut().take(3) {
                        *ch *= shade;
                    }
                }
            }

            // 3. Underside & ground-base ambient occlusion darkening
            if params.ao > 1e-6 {
                let underside = (0.5 * (1.0 - n.z as f32)).clamp(0.0, 1.0);
                let z_norm = ((p.z - z_min) / z_span).clamp(0.0, 1.0) as f32;
                let base_occ = 1.0 - z_norm.powf(0.6);
                let occ = (0.55 * underside + 0.45 * base_occ).clamp(0.0, 1.0);
                let ao_mul = (1.0 - params.ao * occ).clamp(0.0, 1.0);
                for ch in rgba.iter_mut().take(3) {
                    *ch *= ao_mul;
                }
            }

            // 4. Optional multiply mode for layering passes
            if params.multiply && has_prev {
                let pc = prev_colors[ci];
                for (ch, &p_c) in rgba.iter_mut().zip(&pc) {
                    *ch *= p_c;
                }
            }

            for ch in &mut rgba {
                *ch = ch.clamp(0.0, 1.0);
            }
            new_colors.push(rgba);
        }
        out.faces[fi].colors = new_colors;
    }

    Ok(out)
}

/// Pokes selected faces around a new center vertex (Blender BMesh `poke` operator).
pub fn poke_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let selected: std::collections::BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !selected.contains(&fi) {
            new_faces.push(face.clone());
            continue;
        }
        if face.verts.len() < 3 {
            new_faces.push(face.clone());
            continue;
        }
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len() as f64);
        let center_idx = out.verts.len();
        out.verts.push(centroid);
        let center_uv = if face.uvs.len() == face.verts.len() && !face.uvs.is_empty() {
            let mut sum = [0.0f32; 2];
            for uv in &face.uvs {
                sum[0] += uv[0];
                sum[1] += uv[1];
            }
            [sum[0] / face.uvs.len() as f32, sum[1] / face.uvs.len() as f32]
        } else {
            [0.0, 0.0]
        };
        let n = face.verts.len();
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            let mut tri = face.clone();
            tri.verts = smallvec![center_idx, a, b];
            tri.op_id = op_id;
            if face.uvs.len() == n {
                tri.uvs = vec![center_uv, face.uvs[i], face.uvs[(i + 1) % n]];
            }
            new_faces.push(tri);
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Dissolves vertices by merging each into its first neighbor (Blender BMesh `dissolve_verts`,
/// valence-agnostic merge form); degenerate faces are dropped and verts compacted.
pub fn dissolve_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut adjacency: Vec<std::collections::BTreeSet<usize>> =
        vec![std::collections::BTreeSet::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < adjacency.len() && b < adjacency.len() {
                adjacency[a].insert(b);
                adjacency[b].insert(a);
            }
        }
    }
    let mut remap: Vec<usize> = (0..mesh.verts.len()).collect();
    for &vi in vert_indices {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] dissolve_verts index {vi} out of range"));
        }
        if let Some(&first) = adjacency[vi].iter().next() {
            remap[vi] = first;
        }
    }
    // Resolve chains (a dissolved vert may point at another dissolved vert).
    for i in 0..remap.len() {
        let mut cur = i;
        while remap[cur] != cur {
            cur = remap[cur];
        }
        remap[i] = cur;
    }
    let mut compact: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut new_index = |old: usize, verts: &mut Vec<Vec3>| -> usize {
        *compact.entry(old).or_insert_with(|| {
            verts.push(mesh.verts[old]);
            verts.len() - 1
        })
    };
    let mut out = mesh.clone();
    out.verts.clear();
    out.faces.clear();
    for face in &mesh.faces {
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ni = new_index(remap[vi], &mut verts);
            if mapped.last() != Some(&ni) {
                mapped.push(ni);
            }
        }
        if mapped.len() >= 3 && mapped.first() == mapped.last() {
            mapped.pop();
        }
        if mapped.len() < 3 {
            continue;
        }
        let mut nf = face.clone();
        nf.verts = mapped.into_iter().collect();
        nf.op_id = op_id;
        out.faces.push(nf);
    }
    out.verts = verts;
    Ok(out)
}

/// Spins selected vertices around an axis through `center` (Blender BMesh `spin` operator),
/// emitting quad strips between successive rotation steps along `axis` by `screw_offset`.
pub fn spin_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    angle_deg: f64,
    steps: usize,
    screw_offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.is_empty() {
        return Err("[CHECK] spin_verts needs at least one vertex".into());
    }
    if axis.len() <= 1e-12 || !angle_deg.is_finite() || !screw_offset.is_finite() {
        return Err("[CHECK] spin_verts axis/angle/offset must be finite with non-zero axis".into());
    }
    let axis_u = axis.normalized();
    let steps = steps.clamp(1, 256);
    let selected: std::collections::BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] spin_verts index {vi} out of range"));
        }
    }
    let mut out = mesh.clone();
    // step_copies[s] maps original vert -> new vert index at step s (step 0 = original).
    let mut step_copies: Vec<std::collections::BTreeMap<usize, usize>> = Vec::with_capacity(steps);
    for s in 1..=steps {
        let frac = s as f64 / steps as f64;
        let angle = angle_deg.to_radians() * frac;
        let (sin_a, cos_a) = angle.sin_cos();
        let mut map = std::collections::BTreeMap::new();
        for &vi in &selected {
            let rel = mesh.verts[vi] - center;
            let rotated = rel * cos_a + axis_u.cross(rel) * sin_a + axis_u * (rel.dot(axis_u) * (1.0 - cos_a));
            let moved = center + rotated + axis_u * (screw_offset * frac);
            map.insert(vi, out.verts.len());
            out.verts.push(moved);
        }
        step_copies.push(map);
    }
    for step in 0..steps {
        for face in &mesh.faces {
            let m = face.verts.len();
            if m < 2 {
                continue;
            }
            for i in 0..m {
                let a = face.verts[i];
                let b = face.verts[(i + 1) % m];
                if !selected.contains(&a) && !selected.contains(&b) {
                    continue;
                }
                let resolve = |step: usize, vi: usize| -> usize {
                    if step == 0 || !selected.contains(&vi) {
                        vi
                    } else {
                        step_copies[step - 1][&vi]
                    }
                };
                let quad = [resolve(step, a), resolve(step + 1, a), resolve(step + 1, b), resolve(step, b)];
                if quad.windows(2).all(|w| w[0] != w[1]) && quad[0] != quad[3] {
                    let mut nf = face.clone();
                    nf.verts = smallvec![quad[0], quad[1], quad[2], quad[3]];
                    nf.op_id = op_id;
                    out.faces.push(nf);
                }
            }
        }
    }
    Ok(out)
}

fn rotate_loop_to(loop_verts: &[usize], start: usize) -> Option<Vec<usize>> {
    let pos = loop_verts.iter().position(|&v| v == start)?;
    let mut out: Vec<usize> = loop_verts[pos..].to_vec();
    out.extend_from_slice(&loop_verts[..pos]);
    Some(out)
}

fn merge_face_pair(a: &[usize], b: &[usize], edge: (usize, usize)) -> Option<Vec<usize>> {
    let (ea, eb) = edge;
    let a_rot = rotate_loop_to(a, eb)?;
    let b_rot = rotate_loop_to(b, ea)?;
    // a_rot: [eb, ..., ea], b_rot: [ea, ..., eb]; merged drops b_rot's first (ea dup)
    // and last (eb dup of merged start).
    if a_rot.len() < 2 || b_rot.len() < 2 {
        return None;
    }
    let mut merged = a_rot;
    merged.extend_from_slice(&b_rot[1..b_rot.len() - 1]);
    if merged.len() < 3 {
        None
    } else {
        Some(merged)
    }
}

fn edge_face_map(mesh: &PolyMesh) -> BTreeMap<(usize, usize), Vec<usize>> {
    let mut map: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b {
                let key = if a < b { (a, b) } else { (b, a) };
                map.entry(key).or_default().push(fi);
            }
        }
    }
    map
}

/// Dissolves selected edges shared by exactly two faces, merging each pair into one
/// polygon (Blender BMesh `dissolve_edges`).
pub fn dissolve_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    use crate::core::selector::EdgeSelector;
    let _ = sel;
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        let mut merged_face = out.faces[f1].clone();
        merged_face.verts = merged.into_iter().collect();
        merged_face.op_id = op_id;
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
    }
    Ok(out)
}

/// Dissolves selected faces, fan-filling the resulting holes (Blender BMesh `dissolve_faces`).
pub fn dissolve_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let removed: std::collections::BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if removed.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.verts = mesh.verts.clone();
    out.faces = mesh
        .faces
        .iter()
        .enumerate()
        .filter(|(fi, _)| !removed.contains(fi))
        .map(|(_, f)| f.clone())
        .collect();
    // Boundary edges of the remaining mesh (single-face edges) form hole loops.
    let map = edge_face_map(&out);
    let mut adjacency: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for ((a, b), faces) in &map {
        if faces.len() == 1 {
            adjacency.entry(*a).or_default().push(*b);
            adjacency.entry(*b).or_default().push(*a);
        }
    }
    for v in adjacency.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let template_face = mesh.faces[removed.iter().next().copied().unwrap_or(0)].clone();
    for &start in adjacency.keys() {
        if visited.contains(&start) {
            continue;
        }
        // Walk the loop.
        let mut loop_verts: Vec<usize> = Vec::new();
        let mut current = start;
        loop {
            loop_verts.push(current);
            visited.insert(current);
            let next = adjacency
                .get(&current)
                .and_then(|ns| ns.iter().copied().find(|n| !visited.contains(n)));
            match next {
                Some(n) if n != start => current = n,
                _ => break,
            }
        }
        if loop_verts.len() < 3 {
            continue;
        }
        let centroid = loop_verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
            * (1.0 / loop_verts.len() as f64);
        let center_idx = out.verts.len();
        out.verts.push(centroid);
        for i in 0..loop_verts.len() {
            let a = loop_verts[i];
            let b = loop_verts[(i + 1) % loop_verts.len()];
            let mut tri = template_face.clone();
            tri.verts = smallvec![center_idx, a, b];
            tri.op_id = op_id;
            tri.uvs = Vec::new();
            tri.colors = Vec::new();
            out.faces.push(tri);
        }
    }
    Ok(out)
}

/// Joins triangle pairs sharing selected edges into quads (Blender BMesh `join_triangles`).
pub fn join_triangles(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
            continue;
        }
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        let mut merged_face = out.faces[f1].clone();
        merged_face.verts = merged.into_iter().collect();
        merged_face.op_id = op_id;
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Additional BMesh-style operators (parity G37, Tables 3-4 completion).
// Conventions follow the existing ops above: clone base mesh, rebuild faces,
// stamp op_id on produced faces, `[CHECK]` errors on invalid input. UVs are
// remapped per-vertex when the source face carries them; colors clear when
// their length no longer matches the rebuilt face.

fn op_uv_map(face: &Face) -> BTreeMap<usize, [f32; 2]> {
    let mut map = BTreeMap::new();
    if face.uvs.len() == face.verts.len() {
        for (i, &vi) in face.verts.iter().enumerate() {
            map.entry(vi).or_insert(face.uvs[i]);
        }
    }
    map
}

fn op_make_face(
    template: &Face,
    verts: SmallVec<[usize; 4]>,
    op_id: u32,
    uv_map: &BTreeMap<usize, [f32; 2]>,
) -> Face {
    let mut f = template.clone();
    let had_uvs = f.uvs.len() == f.verts.len() && !f.uvs.is_empty();
    f.verts = verts;
    f.op_id = op_id;
    if had_uvs {
        f.uvs = f
            .verts
            .iter()
            .map(|v| uv_map.get(v).copied().unwrap_or([0.0, 0.0]))
            .collect();
    } else {
        f.uvs.clear();
    }
    if f.colors.len() != f.verts.len() {
        f.colors.clear();
    }
    f
}

fn op_clean_loop(verts: Vec<usize>) -> Option<SmallVec<[usize; 4]>> {
    let mut out: Vec<usize> = Vec::new();
    for v in verts {
        if out.last() != Some(&v) {
            out.push(v);
        }
    }
    if out.len() >= 2 && out.first() == out.last() {
        out.pop();
    }
    if out.len() < 3 {
        return None;
    }
    let mut sorted = out.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != out.len() {
        return None;
    }
    Some(out.into_iter().collect())
}

fn op_adjacency(mesh: &PolyMesh) -> Vec<BTreeSet<usize>> {
    let mut adjacency: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b && a < adjacency.len() && b < adjacency.len() {
                adjacency[a].insert(b);
                adjacency[b].insert(a);
            }
        }
    }
    adjacency
}

fn op_face_normal(mesh: &PolyMesh, face: &Face) -> Vec3 {
    if face.verts.len() < 3 {
        return Vec3::Z;
    }
    let a = mesh.verts[face.verts[0]];
    let n = (mesh.verts[face.verts[1]] - a).cross(mesh.verts[face.verts[2]] - a);
    if n.len() > 1e-15 {
        n.normalized()
    } else {
        Vec3::Z
    }
}

/// Ear-clips a face in its local 2D plane (shared by triangulate/connect ops).
fn op_triangulate_face(mesh: &PolyMesh, face: &Face) -> Vec<SmallVec<[usize; 4]>> {
    let n = face.verts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![face.verts.clone()];
    }
    let origin = mesh.verts[face.verts[0]];
    let normal = op_face_normal(mesh, face);
    let mut u = mesh.verts[face.verts[1]] - origin;
    if u.len() <= 1e-15 {
        u = Vec3::X;
    }
    let u = u.normalized();
    let w = normal.cross(u);
    let pts2d: Vec<Vec3> = face
        .verts
        .iter()
        .map(|&vi| {
            let rel = mesh.verts[vi] - origin;
            Vec3::new(rel.dot(u), rel.dot(w), 0.0)
        })
        .collect();
    let tris = crate::grease_pencil::triangulate_fill(&pts2d);
    if tris.is_empty() {
        // Fan fallback for degenerate projections.
        return (1..n - 1)
            .map(|i| smallvec![face.verts[0], face.verts[i], face.verts[i + 1]])
            .collect();
    }
    tris.iter()
        .map(|t| smallvec![face.verts[t[0]], face.verts[t[1]], face.verts[t[2]]])
        .collect()
}

fn op_is_planar(mesh: &PolyMesh, face: &Face, tol: f64) -> bool {
    if face.verts.len() < 3 {
        return true;
    }
    let centroid = face
        .verts
        .iter()
        .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
        * (1.0 / face.verts.len() as f64);
    let n = op_face_normal(mesh, face);
    face.verts
        .iter()
        .all(|&vi| (mesh.verts[vi] - centroid).dot(n).abs() <= tol)
}

fn op_concave_corners(mesh: &PolyMesh, face: &Face) -> Vec<usize> {
    // Interior angle > 180 degrees in the face plane, via signed 2D cross.
    let m = face.verts.len();
    if m < 4 {
        return Vec::new();
    }
    let normal = op_face_normal(mesh, face);
    let mut out = Vec::new();
    for i in 0..m {
        let prev = mesh.verts[face.verts[(i + m - 1) % m]];
        let curr = mesh.verts[face.verts[i]];
        let next = mesh.verts[face.verts[(i + 1) % m]];
        let e1 = curr - prev;
        let e2 = next - curr;
        if e1.cross(e2).dot(normal) < -1e-12 {
            out.push(i);
        }
    }
    out
}

/// Splits the polygon loop along diagonal (a, b) (both vertices of the loop);
/// returns the two sub-polygons. Used by connect-style operators.
fn op_split_loop(loop_verts: &[usize], a: usize, b: usize) -> Option<(Vec<usize>, Vec<usize>)> {
    let ia = loop_verts.iter().position(|&v| v == a)?;
    let ib = loop_verts.iter().position(|&v| v == b)?;
    if ia == ib {
        return None;
    }
    let (lo, hi) = if ia < ib { (ia, ib) } else { (ib, ia) };
    let first: Vec<usize> = loop_verts[lo..=hi].to_vec();
    let mut second: Vec<usize> = loop_verts[hi..].to_vec();
    second.extend_from_slice(&loop_verts[..=lo]);
    if first.len() < 3 || second.len() < 3 {
        return None;
    }
    Some((first, second))
}

/// Flips one interior edge when the shared quad is convex; returns true if flipped.
/// Shared core of rotate-edges and beautify.
fn op_try_flip_edge(out: &mut PolyMesh, edge: (usize, usize), op_id: u32) -> bool {
    let map = edge_face_map(out);
    let Some(faces) = map.get(&edge) else {
        return false;
    };
    if faces.len() != 2 {
        return false;
    }
    let (f1, f2) = (faces[0], faces[1]);
    if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
        return false;
    }
    let Some(quad) = merge_face_pair(
        &out.faces[f1].verts.clone(),
        &out.faces[f2].verts.clone(),
        edge,
    ) else {
        return false;
    };
    if quad.len() != 4 {
        return false;
    }
    // Both replacement triangles must be non-degenerate (convex quad diagonal).
    let tri_area = |a: usize, b: usize, c: usize, mesh: &PolyMesh| {
        (mesh.verts[b] - mesh.verts[a])
            .cross(mesh.verts[c] - mesh.verts[a])
            .len()
            * 0.5
    };
    if tri_area(quad[0], quad[1], quad[2], out) <= 1e-12
        || tri_area(quad[0], quad[2], quad[3], out) <= 1e-12
    {
        return false;
    }
    let mut uv_map = op_uv_map(&out.faces[f1].clone());
    uv_map.extend(op_uv_map(&out.faces[f2].clone()));
    let template1 = out.faces[f1].clone();
    let template2 = out.faces[f2].clone();
    let t1 = op_make_face(
        &template1,
        smallvec![quad[0], quad[1], quad[2]],
        op_id,
        &uv_map,
    );
    let t2 = op_make_face(
        &template2,
        smallvec![quad[0], quad[2], quad[3]],
        op_id,
        &uv_map,
    );
    let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
    out.faces.remove(hi);
    out.faces[lo] = t1;
    out.faces.push(t2);
    true
}

/// Rotates (flips) selected interior edges to the other diagonal of their quad
/// (Blender BMesh `rotate_edges`).
pub fn rotate_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        op_try_flip_edge(&mut out, edge, op_id);
    }
    Ok(out)
}

/// Flips selected interior edges when the flip improves triangle quality
/// (opposite-angle sum > 180°, the Delaunay criterion; Blender `beautify`).
pub fn beautify_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for _pass in 0..10 {
        let mut flipped_any = false;
        let edges: Vec<(usize, usize)> = crate::core::attributes::mesh_edge_list(&out);
        for edge in edges {
            let map = edge_face_map(&out);
            let Some(faces) = map.get(&edge) else { continue };
            if faces.len() != 2 || !faces.iter().all(|f| selected.contains(f)) {
                continue;
            }
            let (f1, f2) = (faces[0], faces[1]);
            if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
                continue;
            }
            let opp = |fi: usize, skip: (usize, usize)| {
                out.faces[fi]
                    .verts
                    .iter()
                    .copied()
                    .find(|v| *v != skip.0 && *v != skip.1)
            };
            let (Some(c), Some(d)) = (opp(f1, edge), opp(f2, edge)) else {
                continue;
            };
            let angle_at = |p: Vec3, a: Vec3, b: Vec3| {
                let u = (a - p).normalized();
                let v = (b - p).normalized();
                if u.len() <= 1e-15 || v.len() <= 1e-15 {
                    0.0
                } else {
                    u.dot(v).clamp(-1.0, 1.0).acos()
                }
            };
            let sum = angle_at(out.verts[c], out.verts[edge.0], out.verts[edge.1])
                + angle_at(out.verts[d], out.verts[edge.0], out.verts[edge.1]);
            if sum > PI && op_try_flip_edge(&mut out, edge, op_id) {
                flipped_any = true;
            }
        }
        if !flipped_any {
            break;
        }
    }
    Ok(out)
}

/// Moves vertices onto a circle of `radius` around `center` in the plane
/// perpendicular to `axis`, preserving their axial coordinate
/// (Blender BMesh `circularize`).
pub fn circularize_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    center: Vec3,
    axis: Vec3,
    radius: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(radius.is_finite() && radius >= 0.0) {
        return Err("[CHECK] circularize radius must be finite and >= 0".into());
    }
    let axis_u = if axis.len() > 1e-15 {
        axis.normalized()
    } else {
        return Err("[CHECK] circularize axis cannot be zero".into());
    };
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] circularize_verts index {vi} out of range"));
        }
        let rel = out.verts[vi] - center;
        let axial = rel.dot(axis_u);
        let radial = rel - axis_u * axial;
        if radial.len() > 1e-15 {
            out.verts[vi] = center + axis_u * axial + radial.normalized() * radius;
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Connects vertex pairs by splitting every face that contains both endpoints
/// along the new diagonal (Blender BMesh `connect` / `connect_pair` core;
/// pairs not sharing a face are an error).
pub fn connect_verts(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    for &(a, b) in pairs {
        if a >= out.verts.len() || b >= out.verts.len() || a == b {
            return Err(format!("[CHECK] connect_verts pair ({a}, {b}) invalid"));
        }
        let mut connected = false;
        let mut new_faces: Vec<Face> = Vec::new();
        for face in &out.faces.clone() {
            if face.verts.contains(&a) && face.verts.contains(&b) {
                if let Some((p1, p2)) = op_split_loop(&face.verts, a, b) {
                    if let (Some(s1), Some(s2)) = (op_clean_loop(p1), op_clean_loop(p2)) {
                        let uv_map = op_uv_map(face);
                        new_faces.push(op_make_face(face, s1, op_id, &uv_map));
                        new_faces.push(op_make_face(face, s2, op_id, &uv_map));
                        connected = true;
                        continue;
                    }
                }
            }
            new_faces.push(face.clone());
        }
        if !connected {
            return Err(format!(
                "[CHECK] connect_verts pair ({a}, {b}) share no face to split"
            ));
        }
        out.faces = new_faces;
    }
    Ok(out)
}

/// Alias entry point for connecting explicit vertex pairs (Blender BMesh
/// `connect_pair`); semantics documented on [`connect_verts`].
pub fn connect_pair(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    connect_verts(mesh, pairs, op_id)
}

/// Connects concave corners within selected faces by triangulating faces that
/// have at least two concave corners (Blender BMesh `connect_concave`).
pub fn connect_concave(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && op_concave_corners(mesh, face).len() >= 2 {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face(mesh, face) {
                new_faces.push(op_make_face(face, tri, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Triangulates selected non-planar faces through their local plane
/// (Blender BMesh `connect_nonplanar` connectivity equivalent).
pub fn connect_nonplanar(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi)
            && face.verts.len() > 3
            && !op_is_planar(mesh, face, 1e-6)
        {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face(mesh, face) {
                new_faces.push(op_make_face(face, tri, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Appends new vertices and faces built from them (Blender BMesh `create`).
/// Face indices refer to the `verts` slice; faces need ≥3 distinct indices.
pub fn create_geometry(
    mesh: &PolyMesh,
    verts: &[Vec3],
    faces: &[Vec<usize>],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let base = mesh.verts.len();
    let mut out = mesh.clone();
    for v in verts {
        out.verts.push(*v);
    }
    for (fi, f) in faces.iter().enumerate() {
        if f.len() < 3 {
            return Err(format!("[CHECK] create_geometry face {fi} has fewer than 3 verts"));
        }
        let mut mapped: Vec<usize> = Vec::new();
        for &vi in f {
            if vi >= verts.len() {
                return Err(format!(
                    "[CHECK] create_geometry face {fi} index {vi} out of range ({} new verts)",
                    verts.len()
                ));
            }
            mapped.push(base + vi);
        }
        let Some(clean) = op_clean_loop(mapped) else {
            return Err(format!("[CHECK] create_geometry face {fi} is degenerate"));
        };
        out.add_face(clean, op_id, None);
    }
    Ok(out)
}

/// Connects an ordered chain of vertices with face splits along consecutive
/// pairs (Blender BMesh flow `curve_edge_loops_between_selected`: the ordered
/// vertex sequence is the curve; each consecutive pair must share a face).
pub fn curve_edge_loops_between_selected(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.len() < 2 {
        return Err("[CHECK] curve_edge_loops_between_selected needs at least 2 verts".into());
    }
    let pairs: Vec<(usize, usize)> = vert_indices.windows(2).map(|w| (w[0], w[1])).collect();
    connect_verts(mesh, &pairs, op_id)
}

/// Duplicates selected faces translated by `offset` (Blender BMesh `dupe`).
pub fn dupe_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    offset: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for &fi in &selected {
        let face = mesh.faces[fi].clone();
        let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
        let mut new_verts: Vec<usize> = Vec::new();
        for &vi in &face.verts {
            let ni = *remap.entry(vi).or_insert_with(|| {
                out.verts.push(mesh.verts[vi] + offset);
                out.verts.len() - 1
            });
            new_verts.push(ni);
        }
        let uv_map = op_uv_map(&face);
        // New verts inherit source UVs through the map keyed by old indices:
        // rebuild map by position instead.
        let mut nf = face.clone();
        nf.verts = new_verts.into_iter().collect();
        nf.op_id = op_id;
        if face.uvs.len() == face.verts.len() {
            nf.uvs = face.uvs.clone();
        }
        out.faces.push(nf);
        let _ = uv_map;
    }
    Ok(out)
}

/// Creates quad faces from 4-cycles in the selected edge graph (Blender
/// BMesh `edgenet`): every pair of vertices with two distinct common
/// neighbors that are not already face-mates yields one quad.
pub fn edgenet_faces(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let edges: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    let mut adjacency: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for &(a, b) in &edges {
        if a < adjacency.len() && b < adjacency.len() {
            adjacency[a].insert(b);
            adjacency[b].insert(a);
        }
    }
    let existing: BTreeSet<BTreeSet<usize>> = mesh
        .faces
        .iter()
        .map(|f| f.verts.iter().copied().collect())
        .collect();
    let mut out = mesh.clone();
    let mut added: BTreeSet<BTreeSet<usize>> = BTreeSet::new();
    for a in 0..mesh.verts.len() {
        for c in (a + 1)..mesh.verts.len() {
            let common: Vec<usize> = adjacency[a].intersection(&adjacency[c]).copied().collect();
            if common.len() < 2 {
                continue;
            }
            for i in 0..common.len() {
                for j in (i + 1)..common.len() {
                    // Only emit cycles whose four edges are all selected (common neighbors guarantee a-b, a-d, c-b, c-d).
                    let quad = [a, common[i], c, common[j]];
                    let key: BTreeSet<usize> = quad.iter().copied().collect();
                    if key.len() != 4 || existing.contains(&key) || !added.insert(key) {
                        continue;
                    }
                    out.add_face(smallvec![quad[0], quad[1], quad[2], quad[3]], op_id, None);
                }
            }
        }
    }
    Ok(out)
}

/// Fills the face color alpha of selected faces with `alpha` (Blender BMesh
/// `fill_attribute` color-channel equivalent for this mesh model: per-face
/// color alpha is the fillable scalar channel; RGB is preserved/white-init).
pub fn fill_attribute_alpha(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    alpha: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let a = alpha.clamp(0.0, 1.0) as f32;
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            if face.colors.len() != face.verts.len() {
                face.colors = vec![[1.0, 1.0, 1.0, a]; face.verts.len()];
            } else {
                for c in &mut face.colors {
                    c[3] = a;
                }
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}

/// Bridges two equal-length vertex loops with a quad strip (Blender BMesh
/// `fill_edgeloop`); the second loop is reversed when that is shorter overall.
pub fn fill_edgeloop(
    mesh: &PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if loop_a.is_empty() || loop_a.len() != loop_b.len() {
        return Err(format!(
            "[CHECK] fill_edgeloop loops must be non-empty and equal length ({} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }
    let mut out = mesh.clone();
    let n = loop_a.len();
    let forward: f64 = (0..n)
        .map(|i| {
            (out.verts[loop_a[i]] - out.verts[loop_b[i]])
                .len()
        })
        .sum();
    let reversed: f64 = (0..n)
        .map(|i| (out.verts[loop_a[i]] - out.verts[loop_b[n - 1 - i]]).len())
        .sum();
    let flipped = reversed < forward;
    for i in 0..n {
        let a0 = loop_a[i];
        let a1 = loop_a[(i + 1) % n];
        let b0 = if flipped { loop_b[n - 1 - i] } else { loop_b[i] };
        let b1 = if flipped {
            loop_b[n - 1 - ((i + 1) % n)]
        } else {
            loop_b[(i + 1) % n]
        };
        if let Some(loop4) = op_clean_loop(vec![a0, a1, b1, b0]) {
            out.add_face(loop4, op_id, None);
        }
    }
    Ok(out)
}

/// Appends a regular grid surface spanning `origin`, `origin + u_span`,
/// `origin + v_span` (Blender BMesh `fill_grid` region equivalent).
pub fn fill_grid(
    mesh: &PolyMesh,
    origin: Vec3,
    u_span: Vec3,
    v_span: Vec3,
    res_x: usize,
    res_y: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let rx = res_x.clamp(1, 256);
    let ry = res_y.clamp(1, 256);
    let mut out = mesh.clone();
    let base = out.verts.len();
    for iy in 0..=ry {
        for ix in 0..=rx {
            let p = origin
                + u_span * (ix as f64 / rx as f64)
                + v_span * (iy as f64 / ry as f64);
            out.verts.push(p);
        }
    }
    let idx = |ix: usize, iy: usize| base + iy * (rx + 1) + ix;
    for iy in 0..ry {
        for ix in 0..rx {
            out.add_face(
                smallvec![idx(ix, iy), idx(ix + 1, iy), idx(ix + 1, iy + 1), idx(ix, iy + 1)],
                op_id,
                None,
            );
        }
    }
    Ok(out)
}

/// Snaps ordered vertices onto the nearest points of an annotation polyline
/// (Blender BMesh `fit_edge_loops_to_annotation`; annotation strokes are
/// passed as plain points in this headless model — there is no annotation
/// datablock).
pub fn fit_edge_loops_to_annotation(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    annotation: &[Vec3],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if annotation.len() < 2 {
        return Err("[CHECK] fit_edge_loops_to_annotation needs at least 2 annotation points".into());
    }
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] fit_edge_loops_to_annotation index {vi} out of range"));
        }
        let p = out.verts[vi];
        let mut best: Option<(f64, Vec3)> = None;
        for seg in annotation.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let ab = b - a;
            let len2 = ab.len_sq();
            let t = if len2 > 1e-24 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cp = a + ab * t;
            let d = (p - cp).len();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, cp));
            }
        }
        if let Some((_, cp)) = best {
            out.verts[vi] = cp;
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Projects vertices onto the plane `normal · x = offset`
/// (Blender BMesh `flatten` along an axis).
pub fn flatten_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    normal: Vec3,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if normal.len() <= 1e-15 {
        return Err("[CHECK] flatten_verts normal cannot be zero".into());
    }
    let n = normal.normalized();
    let mut out = mesh.clone();
    for &vi in vert_indices {
        if vi >= out.verts.len() {
            return Err(format!("[CHECK] flatten_verts index {vi} out of range"));
        }
        let signed = out.verts[vi].dot(n) - offset;
        out.verts[vi] = out.verts[vi] - n * signed;
    }
    let _ = op_id;
    Ok(out)
}

/// Builds the convex hull of the given vertices as a new appended shell
/// (Blender BMesh `hull`): extremal triangles whose plane keeps every
/// selected point on the inner side. Selected set is capped for the
/// O(n⁴) extremal test.
pub fn hull_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.len() < 4 {
        return Err("[CHECK] hull_verts needs at least 4 vertices".into());
    }
    if vert_indices.len() > 200 {
        return Err("[CHECK] hull_verts selection exceeds 200 verts (extremal hull cap)".into());
    }
    let mut verts: Vec<usize> = vert_indices.to_vec();
    verts.sort_unstable();
    verts.dedup();
    for &vi in &verts {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] hull_verts index {vi} out of range"));
        }
    }
    let mut out = mesh.clone();
    let mut added: BTreeSet<[usize; 3]> = BTreeSet::new();
    let n = verts.len();
    for i in 0..n {
        for j in (i + 1)..n {
            for k in (j + 1)..n {
                let (a, b, c) = (verts[i], verts[j], verts[k]);
                let pa = mesh.verts[a];
                let pb = mesh.verts[b];
                let pc = mesh.verts[c];
                let n_raw = (pb - pa).cross(pc - pa);
                if n_raw.len() <= 1e-15 {
                    continue;
                }
                let mut all_inner = true;
                let mut all_outer = true;
                for &vi in &verts {
                    if vi == a || vi == b || vi == c {
                        continue;
                    }
                    let d = (mesh.verts[vi] - pa).dot(n_raw);
                    if d > 1e-9 {
                        all_inner = false;
                    }
                    if d < -1e-9 {
                        all_outer = false;
                    }
                }
                if all_inner || all_outer {
                    let mut tri = [a, b, c];
                    if all_outer {
                        tri.swap(1, 2);
                    }
                    let mut sorted = tri;
                    sorted.sort_unstable();
                    if added.insert(sorted) {
                        out.add_face(smallvec![tri[0], tri[1], tri[2]], op_id, None);
                    }
                }
            }
        }
    }
    if added.is_empty() {
        return Err("[CHECK] hull_verts found no extremal faces (degenerate selection)".into());
    }
    Ok(out)
}

/// Converts face tessellation (Blender BMesh `mesh_convert` equivalent subset):
/// `"triangles"` fan-triangulates every face; `"quads"` greedily joins
/// coplanar adjacent triangle pairs into quads.
pub fn mesh_convert(
    mesh: &PolyMesh,
    target: &str,
    op_id: u32,
) -> Result<PolyMesh, String> {
    match target.trim().to_ascii_lowercase().as_str() {
        "triangles" | "triangle" | "tris" => {
            let mut out = mesh.clone();
            let mut new_faces: Vec<Face> = Vec::new();
            for face in &mesh.faces {
                let uv_map = op_uv_map(face);
                for tri in op_triangulate_face(mesh, face) {
                    new_faces.push(op_make_face(face, tri, op_id, &uv_map));
                }
            }
            out.faces = new_faces;
            Ok(out)
        }
        "quads" | "quad" => {
            // Join selected coplanar triangle pairs via the existing join core:
            // first triangulate, then join edges whose two faces are coplanar.
            let tris = mesh_convert(mesh, "triangles", op_id)?;
            let mut out = tris;
            let all_edges = EdgeSelector::All.select(&out);
            for edge in all_edges {
                let map = edge_face_map(&out);
                let Some(faces) = map.get(&edge) else { continue };
                if faces.len() != 2 {
                    continue;
                }
                let (f1, f2) = (faces[0], faces[1]);
                if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
                    continue;
                }
                let n1 = op_face_normal(&out, &out.faces[f1].clone());
                let n2 = op_face_normal(&out, &out.faces[f2].clone());
                if n1.dot(n2) < 0.999 {
                    continue;
                }
                let Some(merged) = merge_face_pair(
                    &out.faces[f1].verts.clone(),
                    &out.faces[f2].verts.clone(),
                    edge,
                ) else {
                    continue;
                };
                if merged.len() != 4 {
                    continue;
                }
                let uv_map = {
                    let mut m = op_uv_map(&out.faces[f1].clone());
                    m.extend(op_uv_map(&out.faces[f2].clone()));
                    m
                };
                let merged_face = op_make_face(
                    &out.faces[f1].clone(),
                    merged.into_iter().collect(),
                    op_id,
                    &uv_map,
                );
                let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
                out.faces.remove(hi);
                out.faces[lo] = merged_face;
            }
            Ok(out)
        }
        other => Err(format!(
            "[CHECK] mesh_convert target '{other}' unsupported (expected triangles or quads)"
        )),
    }
}

/// Offsets edge loops outward in their face planes by `dist` from the loop
/// centroid (Blender BMesh `offset_edgeloops`; approximation: radial offset
/// in the average face plane of each vertex).
pub fn offset_edgeloops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let normals = mesh.compute_corner_normals();
    let mut out = mesh.clone();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] offset_edgeloops loop needs at least 3 verts".into());
        }
        let centroid = loop_verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + out.verts[vi])
            * (1.0 / loop_verts.len() as f64);
        // Average vertex normal over faces touching each loop vertex.
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] offset_edgeloops index {vi} out of range"));
            }
            let mut sum = Vec3::ZERO;
            for (fi, face) in out.faces.iter().enumerate() {
                if face.verts.contains(&vi) {
                    for (ci, &v) in face.verts.iter().enumerate() {
                        if v == vi {
                            sum = sum + normals[fi][ci];
                        }
                    }
                }
            }
            let n = if sum.len() > 1e-15 {
                sum.normalized()
            } else {
                Vec3::Z
            };
            let radial = out.verts[vi] - centroid;
            let in_plane = radial - n * radial.dot(n);
            if in_plane.len() > 1e-15 {
                out.verts[vi] = out.verts[vi] + in_plane.normalized() * dist;
            }
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Makes selected faces planar by projecting their vertices onto the face's
/// best-fit (centroid + Newell normal) plane (Blender BMesh `planar_faces`).
pub fn planar_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for &fi in &selected {
        let face = mesh.faces[fi].clone();
        if face.verts.len() < 3 {
            continue;
        }
        let centroid = face
            .verts
            .iter()
            .fold(Vec3::ZERO, |acc, &vi| acc + mesh.verts[vi])
            * (1.0 / face.verts.len() as f64);
        let n = op_face_normal(mesh, &face);
        for &vi in &face.verts {
            let signed = (out.verts[vi] - centroid).dot(n);
            out.verts[vi] = out.verts[vi] - n * signed;
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Creates a primitive mesh (Blender BMesh `primitive`): "cube", "uv_sphere",
/// "ico_sphere" (low-seg UV sphere equivalent in this model), "cylinder",
/// "cone", "torus", "plane" (grid), "circle" (fan disc). `size` is the
/// overall size/diameter scale; `segments` is the radial/grid resolution.
pub fn primitive_mesh(
    kind: &str,
    size: f64,
    segments: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    use crate::core::model::primitives::{
        make_box, make_cone, make_cylinder, make_sphere, make_torus,
    };
    let size = if size.is_finite() && size > 0.0 { size } else { 1.0 };
    let segs = segments.clamp(3, 256);
    match kind.trim().to_ascii_lowercase().as_str() {
        "cube" | "box" => Ok(make_box(size, size, size, op_id)),
        "uv_sphere" | "uvsphere" | "sphere" => {
            Ok(make_sphere(size * 0.5, segs, (segs / 2).max(2), op_id))
        }
        "ico_sphere" | "icosphere" => Ok(make_sphere(size * 0.5, 12, 8, op_id)),
        "cylinder" => Ok(make_cylinder(size * 0.5, size, segs, op_id)),
        "cone" => Ok(make_cone(size * 0.5, 0.0, size, segs, op_id)),
        "torus" => Ok(make_torus(size * 0.35, size * 0.15, segs, (segs / 2).max(3), op_id)),
        "plane" => {
            let mut out = PolyMesh::new();
            let base = 0usize;
            for iy in 0..=segs {
                for ix in 0..=segs {
                    let u = ix as f64 / segs as f64 - 0.5;
                    let v = iy as f64 / segs as f64 - 0.5;
                    out.verts.push(Vec3::new(u * size, v * size, 0.0));
                }
            }
            let idx = |ix: usize, iy: usize| base + iy * (segs + 1) + ix;
            for iy in 0..segs {
                for ix in 0..segs {
                    out.add_face(
                        smallvec![idx(ix, iy), idx(ix + 1, iy), idx(ix + 1, iy + 1), idx(ix, iy + 1)],
                        op_id,
                        None,
                    );
                }
            }
            Ok(out)
        }
        "circle" | "disc" => {
            let mut out = PolyMesh::new();
            out.verts.push(Vec3::ZERO);
            for i in 0..segs {
                let a = std::f64::consts::TAU * i as f64 / segs as f64;
                out.verts
                    .push(Vec3::new(size * 0.5 * a.cos(), size * 0.5 * a.sin(), 0.0));
            }
            for i in 0..segs {
                let a = 1 + i;
                let b = 1 + (i + 1) % segs;
                out.add_face(smallvec![0, a, b], op_id, None);
            }
            Ok(out)
        }
        other => Err(format!("[CHECK] primitive_mesh kind '{other}' unsupported")),
    }
}

/// Laplacian-relaxes loop vertices toward their loop-edge midpoints
/// (Blender BMesh `relax_edge_loops`).
pub fn relax_edge_loops(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    let iters = iterations.clamp(1, 64);
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] relax_edge_loops loop needs at least 3 verts".into());
        }
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] relax_edge_loops index {vi} out of range"));
            }
        }
        for _ in 0..iters {
            let orig: Vec<Vec3> = loop_verts.iter().map(|&vi| out.verts[vi]).collect();
            let n = orig.len();
            for (i, &vi) in loop_verts.iter().enumerate() {
                let prev = orig[(i + n - 1) % n];
                let next = orig[(i + 1) % n];
                let mid = (prev + next) * 0.5;
                out.verts[vi] = mid;
            }
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Redistributes loop vertices evenly along the closed loop polyline by
/// arc length, preserving order (Blender BMesh `space_edge_loops_evenly`).
pub fn space_edge_loops_evenly(
    mesh: &PolyMesh,
    loops: &[Vec<usize>],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    for loop_verts in loops {
        if loop_verts.len() < 3 {
            return Err("[CHECK] space_edge_loops_evenly loop needs at least 3 verts".into());
        }
        for &vi in loop_verts {
            if vi >= out.verts.len() {
                return Err(format!("[CHECK] space_edge_loops_evenly index {vi} out of range"));
            }
        }
        let pts: Vec<Vec3> = loop_verts.iter().map(|&vi| out.verts[vi]).collect();
        let n = pts.len();
        let seg_lens: Vec<f64> = (0..n).map(|i| (pts[(i + 1) % n] - pts[i]).len()).collect();
        let total: f64 = seg_lens.iter().sum();
        if total <= 1e-15 {
            continue;
        }
        let step = total / n as f64;
        let mut targets: Vec<Vec3> = Vec::with_capacity(n);
        let mut seg = 0usize;
        let mut seg_start = 0.0f64;
        for k in 0..n {
            let target = k as f64 * step;
            while seg < n - 1 && seg_start + seg_lens[seg] < target {
                seg_start += seg_lens[seg];
                seg += 1;
            }
            let seg_len = seg_lens[seg].max(1e-15);
            let t = ((target - seg_start) / seg_len).clamp(0.0, 1.0);
            targets.push(pts[seg] + (pts[(seg + 1) % n] - pts[seg]) * t);
        }
        for (i, &vi) in loop_verts.iter().enumerate() {
            out.verts[vi] = targets[i];
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Splits selected edges at their midpoints, inserting the new vertex into
/// every incident face (Blender BMesh `split_edges`).
pub fn split_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    subdivide_edgering(mesh, sel, 2, op_id)
}

/// Subdivides selected edges into `cuts` segments (Blender BMesh
/// `subdivide_edgering`): intermediate points are inserted into incident
/// faces in edge order.
pub fn subdivide_edgering(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    cuts: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let cuts = cuts.clamp(1, 64);
    let selected: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    if cuts <= 1 || selected.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
    // chain[edge] = intermediate vert indices between edge.0 -> edge.1 in order.
    let mut chain: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &(a, b) in &selected {
        if a >= mesh.verts.len() || b >= mesh.verts.len() {
            continue;
        }
        let mut mids: Vec<usize> = Vec::new();
        for i in 1..cuts {
            let t = i as f64 / cuts as f64;
            let p = mesh.verts[a] + (mesh.verts[b] - mesh.verts[a]) * t;
            mids.push(out.verts.len());
            out.verts.push(p);
        }
        chain.insert((a, b), mids);
    }
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let uv_map = op_uv_map(face);
        let m = face.verts.len();
        let mut loop_verts: Vec<usize> = Vec::new();
        let mut changed = false;
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            loop_verts.push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(mids) = chain.get(&key) {
                changed = true;
                if a == key.0 {
                    loop_verts.extend(mids.iter().copied());
                } else {
                    loop_verts.extend(mids.iter().rev().copied());
                }
            }
        }
        if changed {
            if let Some(clean) = op_clean_loop(loop_verts) {
                new_faces.push(op_make_face(face, clean, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Triangulates selected faces in their local plane (Blender BMesh
/// `triangulate`, selector-scoped).
pub fn triangulate_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && face.verts.len() > 3 {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face(mesh, face) {
                new_faces.push(op_make_face(face, tri, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Merges selected coplanar triangle pairs back into quads — the inverse of
/// fan triangulation for simple cases (Blender BMesh `unsubdivide` subset:
/// greedy convex-quad pair merging over selected faces).
pub fn unsubdivide_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let edges: Vec<(usize, usize)> = crate::core::attributes::mesh_edge_list(&out);
    for edge in edges {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 || !faces.iter().all(|f| selected.contains(f)) {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
            continue;
        }
        let n1 = op_face_normal(&out, &out.faces[f1].clone());
        let n2 = op_face_normal(&out, &out.faces[f2].clone());
        if n1.dot(n2) < 0.999 {
            continue;
        }
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        if merged.len() != 4 {
            continue;
        }
        let uv_map = {
            let mut m = op_uv_map(&out.faces[f1].clone());
            m.extend(op_uv_map(&out.faces[f2].clone()));
            m
        };
        let merged_face = op_make_face(
            &out.faces[f1].clone(),
            merged.into_iter().collect(),
            op_id,
            &uv_map,
        );
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
        // Selected indices shift after removal; refresh by rebuilding selection
        // is intentionally simple: subsequent merges use current positions.
    }
    Ok(out)
}

/// Beams the edges of selected faces into a wireframe shell
/// (Blender BMesh `wireframe`, selector-scoped).
pub fn wireframe_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err("[CHECK] wireframe_faces thickness must be positive/finite and offset finite".into());
    }
    use crate::core::model::primitives::make_box;
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &fi in &selected {
        let face = &mesh.faces[fi];
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b {
                edge_set.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for &(a, b) in &edge_set {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u = diru.cross(reference).normalized();
        let v = diru.cross(u);
        let center = (pa + pb) * 0.5;
        let mut beam = make_box(len, thickness, thickness, op_id);
        for vert in beam.verts.iter_mut() {
            *vert = center + diru * vert.x + u * vert.y + v * vert.z
                + Vec3::new(0.0, 0.0, offset * thickness * 0.5);
        }
        out.append_mesh(&beam);
    }
    Ok(out)
}

/// Merges vertices closer than `dist` (first occurrence wins), dropping
/// degenerate faces (Blender BMesh `remove_doubles`).
pub fn remove_doubles(mesh: &PolyMesh, dist: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(dist.is_finite() && dist >= 0.0) {
        return Err("[CHECK] remove_doubles dist must be finite and >= 0".into());
    }
    // Spatial hash by cell size = dist (fallback: exact duplicates at dist 0).
    let cell = if dist > 0.0 { dist } else { 1e-12 };
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    let mut remap: Vec<usize> = vec![usize::MAX; mesh.verts.len()];
    let mut kept: Vec<usize> = Vec::new();
    for (i, p) in mesh.verts.iter().enumerate() {
        let key = (
            (p.x / cell).floor() as i64,
            (p.y / cell).floor() as i64,
            (p.z / cell).floor() as i64,
        );
        let mut found: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cands) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &c in cands {
                            if (mesh.verts[c] - *p).len() <= dist {
                                found = Some(c);
                                break;
                            }
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some(c) => remap[i] = c,
            None => {
                remap[i] = i;
                kept.push(i);
                grid.entry(key).or_default().push(i);
            }
        }
    }
    let mut compact: BTreeMap<usize, usize> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for &old in &kept {
        compact.insert(old, verts.len());
        verts.push(mesh.verts[old]);
    }
    let mut out = mesh.clone();
    out.verts = verts;
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let mapped: Vec<usize> = face
            .verts
            .iter()
            .map(|&vi| compact[&remap[vi]])
            .collect();
        if let Some(clean) = op_clean_loop(mapped) {
            let uv_map = op_uv_map(face);
            new_faces.push(op_make_face(face, clean, op_id, &uv_map));
        }
    }
    out.faces = new_faces;
    Ok(out)
}

/// Laplacian-smooths the given vertices toward their neighbor average
/// (Blender BMesh `smooth_laplacian`); other vertices stay fixed.
pub fn smooth_laplacian_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    factor: f64,
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] smooth_laplacian_verts index {vi} out of range"));
        }
    }
    let adjacency = op_adjacency(mesh);
    let mut out = mesh.clone();
    let f = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for _ in 0..iterations.clamp(1, 64) {
        let orig = out.verts.clone();
        for &vi in &selected {
            if adjacency[vi].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &ni in &adjacency[vi] {
                avg = avg + orig[ni];
            }
            avg = avg * (1.0 / adjacency[vi].len() as f64);
            out.verts[vi] = orig[vi] + (avg - orig[vi]) * f;
        }
    }
    let _ = op_id;
    Ok(out)
}

/// Reverses winding of selected faces (Blender BMesh `reverse_faces` subset
/// of `normals` operator).
pub fn flip_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            face.verts.reverse();
            if face.uvs.len() == face.verts.len() {
                face.uvs.reverse();
            }
            if face.colors.len() == face.verts.len() {
                face.colors.reverse();
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}

/// Recalculates outward winding from signed volume (Blender BMesh
/// `recalc_face_normals` outside mode).
pub fn recalc_outside_normals(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    out.ensure_outward_winding();
    for face in &mut out.faces {
        face.op_id = op_id;
    }
    Ok(out)
}

/// Walks the edge loop containing `start_edge` (shared utility core for
/// loop-based operators; Blender BMesh `utils` loop extraction equivalent).
pub fn edge_loop_from_edge(mesh: &PolyMesh, start_edge: (usize, usize)) -> Vec<usize> {
    let adjacency = op_adjacency(mesh);
    // Boundary-aware walk: prefer neighbors that keep a single-face boundary
    // chain when available, else any unvisited neighbor (deterministic order).
    let mut edge_faces: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_faces.entry(key).or_insert(0) += 1;
        }
    }
    let key = if start_edge.0 < start_edge.1 {
        start_edge
    } else {
        (start_edge.1, start_edge.0)
    };
    if !edge_faces.contains_key(&key) {
        return Vec::new();
    }
    let mut loop_verts: Vec<usize> = vec![key.0, key.1];
    // Extend forward from key.1.
    let mut current = key.1;
    loop {
        let next = adjacency[current]
            .iter()
            .copied()
            .filter(|&n| !loop_verts.contains(&n))
            .find(|&n| {
                let k = if current < n { (current, n) } else { (n, current) };
                edge_faces.get(&k).copied().unwrap_or(0) == 1
            })
            .or_else(|| {
                adjacency[current]
                    .iter()
                    .copied()
                    .find(|&n| !loop_verts.contains(&n))
            });
            match next {
                Some(n) if !(loop_verts.len() > 2 && n == loop_verts[0]) => {
                    loop_verts.push(n);
                    current = n;
                }
                _ => break,
            }
        if loop_verts.len() > mesh.verts.len() + 2 {
            break;
        }
    }
    loop_verts
}

#[cfg(test)]
mod bmesh_ops_tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    #[test]
    fn poke_dissolve_and_spin_work() {
        let base = make_box(2.0, 2.0, 2.0, 1);
        let poked = poke_faces(&base, &FaceSelector::All, 5).unwrap();
        assert!(poked.faces.len() > base.faces.len());
        assert!(poked.faces.iter().all(|f| f.verts.len() == 3));
        assert!(poked.verts.len() > base.verts.len());

        // Dissolve vert 0 into its first neighbor: verts shrink, faces drop degenerates.
        let dissolved = dissolve_verts(&base, &[0], 6).unwrap();
        assert!(dissolved.verts.len() < base.verts.len());
        assert!(!dissolved.faces.is_empty());
        assert!(dissolve_verts(&base, &[9999], 6).is_err());

        // Spin the +X face verts of a box around Z by 90deg in 2 steps.
        let top_face_verts: Vec<usize> = {
            let mut v: Vec<usize> = base.faces[0].verts.iter().copied().collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let spun = spin_verts(
            &base,
            &top_face_verts,
            Vec3::ZERO,
            Vec3::Z,
            90.0,
            2,
            0.0,
            7,
        )
        .unwrap();
        assert!(spun.verts.len() > base.verts.len());
        assert!(spun.faces.len() > base.faces.len());
        assert!(spin_verts(&base, &[], Vec3::ZERO, Vec3::Z, 90.0, 2, 0.0, 7).is_err());
    }

    #[test]
    fn dissolve_edges_faces_and_join_triangles_work() {
        use crate::core::selector::EdgeSelector;
        let base = make_box(2.0, 2.0, 2.0, 1);

        // Dissolve one vertical edge of the box: two side faces merge into one.
        let one_edge = EdgeSelector::Vertical;
        let dissolved = dissolve_edges(&base, &one_edge, 9).unwrap();
        assert!(dissolved.faces.len() < base.faces.len(), "faces {} -> {}", base.faces.len(), dissolved.faces.len());
        assert!(dissolved.faces.iter().any(|f| f.verts.len() > 4), "merged face is a hexagon");

        // Dissolve the top face: hole fan-filled, faces stay non-empty.
        let no_top = dissolve_faces(&base, &FaceSelector::Top, 9).unwrap();
        assert!(!no_top.faces.is_empty());
        assert!(no_top.faces.len() >= base.faces.len(), "hole fan replaces 1 face with a fan");

        // Join triangles: triangulate box manually via poke-free fan split on first face,
        // then join its diagonal back into a quad.
        let mut manual = base.clone();
        let first = manual.faces[0].clone();
        manual.faces.remove(0);
        for i in 1..first.verts.len() - 1 {
            let mut tri = first.clone();
            tri.verts = smallvec![first.verts[0], first.verts[i], first.verts[i + 1]];
            manual.faces.push(tri);
        }
        let joined = join_triangles(&manual, &EdgeSelector::All, 9).unwrap();
        assert!(joined.faces.len() < manual.faces.len(), "joined {} vs {}", joined.faces.len(), manual.faces.len());
        assert!(joined.faces.iter().any(|f| f.verts.len() == 4), "a quad is re-formed");
    }

    #[test]
    fn parity_g37_operators_work() {
        let base = make_box(2.0, 2.0, 2.0, 1);
        let top_face = base
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap()
            .clone();
        let top_verts: Vec<usize> = top_face.verts.iter().copied().collect();

        // Triangulate / convert / rotate / beautify / unsubdivide roundtrips.
        let tris = triangulate_faces(&base, &FaceSelector::All, 3).unwrap();
        assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
        assert!(tris.faces.len() > base.faces.len());
        let rotated = rotate_edges(&tris, &EdgeSelector::All, 3).unwrap();
        assert_eq!(rotated.faces.len(), tris.faces.len());
        assert!(rotated.faces.iter().all(|f| f.verts.len() == 3));
        let beautified = beautify_faces(&tris, &FaceSelector::All, 3).unwrap();
        assert_eq!(beautified.faces.len(), tris.faces.len());
        let unsub = unsubdivide_faces(&tris, &FaceSelector::All, 3).unwrap();
        assert!(unsub.faces.len() < tris.faces.len(), "unsubdivide merges some tris: {} vs {}", unsub.faces.len(), tris.faces.len());
        let quads = mesh_convert(&tris, "quads", 3).unwrap();
        assert!(quads.faces.iter().any(|f| f.verts.len() == 4));
        assert!(mesh_convert(&base, "bogus", 3).is_err());

        // Split / subdivide edges insert verts into incident faces.
        let split = split_edges(&base, &EdgeSelector::All, 3).unwrap();
        assert!(split.verts.len() > base.verts.len());
        assert!(split.faces.iter().any(|f| f.verts.len() > 4));
        let ring = subdivide_edgering(&base, &EdgeSelector::All, 3, 3).unwrap();
        assert!(ring.verts.len() > split.verts.len());

        // Connect a diagonal of the top face; invalid pairs error.
        let connected = connect_verts(&base, &[(top_verts[0], top_verts[2])], 3).unwrap();
        assert_eq!(connected.faces.len(), base.faces.len() + 1);
        assert!(connect_verts(&base, &[(0, 9999)], 3).is_err());

        // Dupe selected faces with offset.
        let duped = dupe_faces(&base, &FaceSelector::Top, Vec3::new(0.0, 0.0, 1.0), 3).unwrap();
        assert_eq!(duped.faces.len(), base.faces.len() + 1);
        assert!(duped.verts.len() > base.verts.len());

        // Create appends geometry and validates indices.
        let created = create_geometry(
            &base,
            &[Vec3::new(3.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), Vec3::new(3.0, 1.0, 0.0)],
            &[vec![0, 1, 2]],
            3,
        )
        .unwrap();
        assert_eq!(created.verts.len(), base.verts.len() + 3);
        assert!(create_geometry(&base, &[Vec3::ZERO], &[vec![0, 5, 9]], 3).is_err());

        // Fill edgeloop between top and bottom loops; fill grid appends a patch.
        let bottom_face = base
            .faces
            .iter()
            .min_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        let looped = fill_edgeloop(&base, &top_verts, &bottom_face.verts.clone(), 3).unwrap();
        assert!(looped.faces.len() > base.faces.len());
        let grid = fill_grid(&base, Vec3::new(-1.0, -1.0, 2.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), 2, 2, 3).unwrap();
        assert_eq!(grid.verts.len(), base.verts.len() + 9);
        assert_eq!(grid.faces.len(), base.faces.len() + 4);

        // Planar/flatten/circularize restore exact coordinates.
        let mut perturbed = base.clone();
        let pv = top_verts[0];
        perturbed.verts[pv].z += 0.3;
        let planared = planar_faces(&perturbed, &FaceSelector::Top, 3).unwrap();
        assert!(planared.verts[pv] != perturbed.verts[pv], "planar moves the perturbed vert");
        // Resulting top face is coplanar (zero tetra volume).
        let top_after = planared
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap()
            .clone();
        let (p0, p1, p2, p3) = (
            planared.verts[top_after.verts[0]],
            planared.verts[top_after.verts[1]],
            planared.verts[top_after.verts[2]],
            planared.verts[top_after.verts[3]],
        );
        assert!((p1 - p0).cross(p2 - p0).dot(p3 - p0).abs() < 1e-9, "top face coplanar after planar_faces");
        let flattened = flatten_verts(&base, &[pv], Vec3::Z, 0.5, 3).unwrap();
        assert!((flattened.verts[pv].z - 0.5).abs() < 1e-12);
        let circled = circularize_verts(&base, &top_verts, Vec3::ZERO, Vec3::Z, 2.0, 3).unwrap();
        for &vi in &top_verts {
            let r = (circled.verts[vi].x.powi(2) + circled.verts[vi].y.powi(2)).sqrt();
            assert!((r - 2.0).abs() < 1e-9, "circularized radius {r}");
        }

        // Concave connect on a U-shaped octagon (two concave corners);
        // nonplanar connect on a warped quad.
        let empty = PolyMesh::new();
        let hex = create_geometry(
            &empty,
            &[
                Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.0, 2.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0), Vec3::new(2.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0),
            ],
            &[vec![0, 1, 2, 3, 4, 5, 6, 7]],
            3,
        )
        .unwrap();
        let concave_done = connect_concave(&hex, &FaceSelector::All, 3).unwrap();
        assert!(concave_done.faces.len() > 1);
        assert!(concave_done.faces.iter().all(|f| f.verts.len() == 3));
        let mut warped = base.clone();
        warped.verts[top_verts[0]].z += 0.5;
        let warped_done = connect_nonplanar(&warped, &FaceSelector::Top, 3).unwrap();
        assert!(warped_done.faces.len() > base.faces.len());

        // Annotation fit snaps Y/Z to the annotation segment.
        let fitted = fit_edge_loops_to_annotation(&base, &[0], &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)], 3).unwrap();
        assert_eq!(fitted.verts[0].y, 0.0);
        assert_eq!(fitted.verts[0].z, 0.0);

        // Hull appends extremal faces over the original mesh.
        let all_verts: Vec<usize> = (0..base.verts.len()).collect();
        let hulled = hull_verts(&base, &all_verts, 3).unwrap();
        assert!(hulled.faces.len() > base.faces.len());

        // Offset/relax/space loops move loop verts.
        let offsetted = offset_edgeloops(&base, &[top_verts.clone()], 0.5, 3).unwrap();
        let before_r = (base.verts[top_verts[0]].x.powi(2) + base.verts[top_verts[0]].y.powi(2)).sqrt();
        let after_r = (offsetted.verts[top_verts[0]].x.powi(2) + offsetted.verts[top_verts[0]].y.powi(2)).sqrt();
        assert!(after_r > before_r, "offset loop expands: {before_r} -> {after_r}");
        let relaxed = relax_edge_loops(&base, &[top_verts.clone()], 1, 3).unwrap();
        assert!(relaxed.verts.iter().zip(base.verts.iter()).any(|(a, b)| a != b));
        let spaced = space_edge_loops_evenly(&perturbed, &[top_verts.clone()], 3).unwrap();
        assert!(spaced.verts.iter().zip(perturbed.verts.iter()).any(|(a, b)| a != b));

        // Fill attribute alpha on top faces.
        let filled_attr = fill_attribute_alpha(&base, &FaceSelector::Top, 0.5, 3).unwrap();
        let top_after = filled_attr
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        assert!(top_after.colors.iter().all(|c| (c[3] - 0.5).abs() < 1e-7));

        // Primitives.
        for kind in ["cube", "uv_sphere", "cylinder", "cone", "torus", "plane", "circle"] {
            let p = primitive_mesh(kind, 2.0, 8, 3).unwrap();
            assert!(!p.verts.is_empty() && !p.faces.is_empty(), "primitive {kind}");
        }
        assert!(primitive_mesh("bogus", 2.0, 8, 3).is_err());

        // Wireframe beams from box edges.
        let wired = wireframe_faces(&base, &FaceSelector::All, 0.1, 0.0, 3).unwrap();
        assert!(!wired.verts.is_empty() && wired.faces.len() > base.faces.len());

        // Remove doubles collapses an appended duplicate vertex.
        let mut with_dup = base.clone();
        let dup_src = with_dup.verts[0];
        with_dup.verts.push(dup_src);
        let cleaned = remove_doubles(&with_dup, 0.1, 3).unwrap();
        assert_eq!(cleaned.verts.len(), base.verts.len());
        assert!(remove_doubles(&base, -1.0, 3).is_err());

        // Laplacian smooth moves selected vert only.
        let smoothed = smooth_laplacian_verts(&base, &[0], 1.0, 1, 3).unwrap();
        assert!(smoothed.verts[0] != base.verts[0]);
        assert_eq!(smoothed.verts[1], base.verts[1]);

        // Flip reverses top face winding; recalc runs clean.
        let flipped = flip_faces(&base, &FaceSelector::Top, 3).unwrap();
        let top_flipped = flipped
            .faces
            .iter()
            .max_by(|a, b| {
                let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
                let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
                ca.z.partial_cmp(&cb.z).unwrap()
            })
            .unwrap();
        let mut expected: Vec<usize> = top_verts.clone();
        expected.reverse();
        assert_eq!(top_flipped.verts.iter().copied().collect::<Vec<_>>(), expected);
        let recalculated = recalc_outside_normals(&flipped, 3).unwrap();
        assert_eq!(recalculated.faces.len(), flipped.faces.len());

        // Curve chain connects ordered co-face pairs; edgenet runs; loop util walks.
        let chained = curve_edge_loops_between_selected(&base, &[top_verts[0], top_verts[2]], 3).unwrap();
        assert!(chained.faces.len() > base.faces.len());
        let disjoint_pair = (0..base.verts.len())
            .flat_map(|a| (a + 1..base.verts.len()).map(move |b| (a, b)))
            .find(|&(a, b)| !base.faces.iter().any(|f| f.verts.contains(&a) && f.verts.contains(&b)))
            .expect("box has opposite corners sharing no face");
        assert!(curve_edge_loops_between_selected(&base, &[disjoint_pair.0, disjoint_pair.1], 3).is_err(), "opposite corners share no face");
        let netted = edgenet_faces(&base, &EdgeSelector::All, 3).unwrap();
        assert!(netted.faces.len() >= base.faces.len());
        let first_edge = crate::core::attributes::mesh_edge_list(&base)[0];
        let walked = edge_loop_from_edge(&base, first_edge);
        assert!(walked.len() >= 3, "edge loop walk: {walked:?}");
    }
}
