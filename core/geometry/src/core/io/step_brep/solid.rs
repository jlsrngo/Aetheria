//! Analytic solid lifting: region clustering and `MANIFOLD_SOLID_BREP` assembly.
use crate::analytic::{
    ortho_ref_dir, project_2_surfaces, snap_3_surfaces, AnalyticSurface, SurfaceRef,
};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt::Write as _;

use super::curves::lift_edge_curve;
use super::emitters::{emit_full_sphere_solid, emit_full_torus_solid};
use super::loops::{
    assemble_region_loops, dominant_region_mat, find_interior_singular_apex, pick_outer_loop_index,
    trace_fan_next,
};
use super::types::{BRepEdge, BRepRegion, DirChain, StepSolidInfo, WorkTri};
use super::writer::{step_escape_str, StepWriter};

/// Maximum legitimate chord sagitta for a `segs >= 16` polyhedral mesh face split by CSG.
fn surface_validation_tol(surf: &AnalyticSurface, char_len: f64) -> (f64, f64) {
    let base = 1e-4 * char_len;
    // Chord sagitta of an inscribed 16-gon is R * (1 - cos(pi/16)) ~= 0.0192 * R.
    // A CSG split point on a chord face can sit inward by up to ~0.025 * R (negative signed dist)
    // and outward by at most `base`.
    match *surf {
        AnalyticSurface::Plane { .. } => (base, base),
        AnalyticSurface::Cylinder { radius, .. } | AnalyticSurface::Sphere { radius, .. } => {
            (base.max(0.036 * radius), base)
        }
        AnalyticSurface::Cone {
            base_radius,
            semi_angle,
            ..
        } => {
            let eff_r = base_radius.max(char_len * 0.25 * semi_angle.sin());
            (base.max(0.036 * eff_r), base)
        }
        AnalyticSurface::Torus {
            major_radius,
            minor_radius,
            ..
        } => (base.max(0.036 * (major_radius + minor_radius)), base),
    }
}

/// Attempt to lift `mesh` into a watertight analytic B-Rep STEP solid (`MANIFOLD_SOLID_BREP`).
///
/// Returns `Some(msb_entity_id)` when the mesh is closed, manifold, and carries at least one
/// geometrically validated [`AnalyticSurface`]. Returns `None` without mutating `out` or `next_id`
/// if the mesh has no analytic surfaces, is non-manifold/open, or fails geometric lifting
/// verification—allowing callers to fall back seamlessly to faceted planar STEP export.
pub(crate) fn append_analytic_step_solid(
    mesh: &PolyMesh,
    solid_name: &str,
    out: &mut String,
    next_id: &mut usize,
) -> Option<StepSolidInfo> {
    if mesh.verts.is_empty()
        || mesh.faces.is_empty()
        || mesh.surfaces.is_empty()
        || !mesh.faces.iter().any(|f| f.surface.is_some())
    {
        return None;
    }

    let bb = mesh.aabb();
    if !bb.is_valid() {
        return None;
    }
    let char_len = bb.size().len().max(1.0);
    let merge_tol = 1e-6 * char_len;

    // 1. Canonicalize equivalent oriented surfaces (merges coplanar planes & coincident quadrics
    //    from distinct CSG operands into single B-Rep faces).
    let mut canon_surfs: Vec<AnalyticSurface> = Vec::new();
    let mut canon_map: HashMap<(u32, bool), SurfaceRef> = HashMap::new();
    let mut canonicalize = |sr: SurfaceRef| -> Option<SurfaceRef> {
        if let Some(&mapped) = canon_map.get(&(sr.id, sr.same_sense)) {
            return Some(mapped);
        }
        let s = *mesh.surfaces.get(sr.id as usize)?;
        if !s.is_valid() {
            return None;
        }
        for (idx, existing) in canon_surfs.iter().enumerate() {
            if matches!(s, AnalyticSurface::Plane { .. })
                && existing.same_oriented_plane(true, &s, sr.same_sense, merge_tol)
            {
                let mapped = SurfaceRef::new(idx as u32, true);
                canon_map.insert((sr.id, sr.same_sense), mapped);
                return Some(mapped);
            }
            if existing.same_oriented_quadric(true, &s, true, merge_tol) {
                let mapped = SurfaceRef::new(idx as u32, sr.same_sense);
                canon_map.insert((sr.id, sr.same_sense), mapped);
                return Some(mapped);
            }
        }
        // Normalize Plane so stored normal matches its effective outward orientation (`same_sense = true`).
        let (stored, sense) = match s {
            AnalyticSurface::Plane {
                origin,
                normal,
                ref_dir,
            } if !sr.same_sense => {
                let n = -normal;
                (
                    AnalyticSurface::Plane {
                        origin,
                        normal: n,
                        ref_dir: ortho_ref_dir(n, Some(ref_dir)),
                    },
                    true,
                )
            }
            _ => (s, sr.same_sense),
        };
        let new_id = canon_surfs.len() as u32;
        canon_surfs.push(stored);
        let mapped = SurfaceRef::new(new_id, sense);
        canon_map.insert((sr.id, sr.same_sense), mapped);
        Some(mapped)
    };

    // Pre-canonicalize all face surface refs so `canon_surfs` can be frozen before validation.
    let face_canon_surfs: Vec<Option<SurfaceRef>> = mesh
        .faces
        .iter()
        .map(|f| f.surface.and_then(&mut canonicalize))
        .collect();
    let canon_surfs = canon_surfs;

    // 2. Triangulate & validate every triangle against its tagged AnalyticSurface.
    let mut tris: Vec<WorkTri> = Vec::with_capacity(mesh.faces.len() * 2);
    let mut any_valid_analytic = false;
    for (fi, canon_sr) in face_canon_surfs.iter().copied().enumerate() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            if a == b || b == c || c == a {
                continue;
            }
            let pa = mesh.verts[a];
            let pb = mesh.verts[b];
            let pc = mesh.verts[c];
            let cross = (pb - pa).cross(pc - pa);
            let cl = cross.len();
            if !cl.is_finite() || cl <= 1e-24 {
                continue;
            }
            let n_tri = cross / cl;
            let centroid = (pa + pb + pc) * (1.0 / 3.0);
            let validated = canon_sr.filter(|sr| {
                let s = &canon_surfs[sr.id as usize];
                let (in_tol, out_tol) = surface_validation_tol(s, char_len);
                let in_band = |p: Vec3| {
                    let d = s.signed_distance(p);
                    d >= -in_tol && d <= out_tol
                };
                let d_ok = in_band(pa) && in_band(pb) && in_band(pc);
                let n_surf = s.oriented_normal(centroid, sr.same_sense);
                d_ok && n_tri.dot(n_surf) > 0.65
            });
            if validated.is_some() {
                any_valid_analytic = true;
            }
            tris.push(WorkTri {
                v: [a, b, c],
                surf: validated,
                mat_id: mesh.faces[fi].mat_id,
            });
        }
    }
    if !any_valid_analytic || tris.len() < 4 {
        return None;
    }

    // 3. Build manifold half-edge table: every directed edge `(u, v)` must appear once with a
    //    unique opposite twin `(v, u)`. Non-manifold/open meshes fall back to faceted STEP.
    let mut half_edge_tri: HashMap<(usize, usize), usize> = HashMap::with_capacity(tris.len() * 3);
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let u = t.v[k];
            let v = t.v[(k + 1) % 3];
            if half_edge_tri.insert((u, v), ti).is_some() {
                return None;
            }
        }
    }
    for &(u, v) in half_edge_tri.keys() {
        if !half_edge_tri.contains_key(&(v, u)) {
            return None;
        }
    }

    // 4. Cluster connected manifold triangles sharing the same validated `SurfaceRef` into
    //    B-Rep face regions. Untagged (`None`) triangles remain individual planar facets.
    let mut tri_region = vec![usize::MAX; tris.len()];
    let mut regions: Vec<BRepRegion> = Vec::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    for start in 0..tris.len() {
        if tri_region[start] != usize::MAX {
            continue;
        }
        let reg_id = regions.len();
        let surf = tris[start].surf;
        if surf.is_none() {
            tri_region[start] = reg_id;
            regions.push(BRepRegion {
                surf: None,
                tris: vec![start],
            });
            continue;
        }
        tri_region[start] = reg_id;
        queue.push_back(start);
        let mut r_tris = Vec::new();
        while let Some(ti) = queue.pop_front() {
            r_tris.push(ti);
            let tv = tris[ti].v;
            for k in 0..3 {
                let nbr = half_edge_tri[&(tv[(k + 1) % 3], tv[k])];
                if tri_region[nbr] == usize::MAX && tris[nbr].surf == surf {
                    tri_region[nbr] = reg_id;
                    queue.push_back(nbr);
                }
            }
        }
        regions.push(BRepRegion { surf, tris: r_tris });
    }

    // Buffer into a staging string so any abort leaves caller's `out` and `next_id` untouched.
    let mut stage = String::with_capacity(mesh.verts.len() * 80 + regions.len() * 512 + 512);
    let mut stage_id = *next_id;

    // Special case: closed periodic solid with zero boundary edges (complete Sphere or Torus).
    if regions.len() == 1 {
        if let Some(sr) = regions[0].surf {
            let mut w = StepWriter {
                out: &mut stage,
                next_id: &mut stage_id,
            };
            let default_mat = mesh.faces[0].mat_id;
            let info_opt = match canon_surfs[sr.id as usize] {
                AnalyticSurface::Sphere {
                    center,
                    axis,
                    ref_dir,
                    radius,
                } => Some(emit_full_sphere_solid(
                    &mut w,
                    solid_name,
                    center,
                    axis,
                    ref_dir,
                    radius,
                    sr.same_sense,
                    default_mat,
                )),
                AnalyticSurface::Torus {
                    center,
                    axis,
                    ref_dir,
                    major_radius,
                    minor_radius,
                } => Some(emit_full_torus_solid(
                    &mut w,
                    solid_name,
                    center,
                    axis,
                    ref_dir,
                    major_radius,
                    minor_radius,
                    sr.same_sense,
                    default_mat,
                )),
                _ => None,
            };
            if let Some(info) = info_opt {
                out.push_str(&stage);
                *next_id = stage_id;
                return Some(info);
            }
        }
        return None;
    }

    // 5. Extract all B-Rep boundary half-edges `(u -> v)` where `reg_left != reg_right`.
    //    Store per-region outgoing boundary edges and per-vertex incident region/edge counts.
    let mut boundary_he: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
    let mut vert_regions: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    let mut vert_undir_deg: Vec<usize> = vec![0; mesh.verts.len()];
    let mut reg_out_edges: Vec<BTreeMap<usize, Vec<usize>>> = vec![BTreeMap::new(); regions.len()];

    for (ti_l, t) in tris.iter().enumerate() {
        let rl = tri_region[ti_l];
        for k in 0..3 {
            let u = t.v[k];
            let v = t.v[(k + 1) % 3];
            let ti_r = half_edge_tri[&(v, u)];
            let rr = tri_region[ti_r];
            if rl != rr {
                boundary_he.insert((u, v), (rl, rr));
                vert_regions[u].insert(rl);
                vert_regions[u].insert(rr);
                vert_regions[v].insert(rl);
                vert_regions[v].insert(rr);
                if u < v {
                    vert_undir_deg[u] += 1;
                    vert_undir_deg[v] += 1;
                }
                reg_out_edges[rl].entry(u).or_default().push(v);
            }
        }
    }
    if boundary_he.is_empty() {
        return None;
    }

    // Helper: given an incoming boundary half-edge `(u -> v)` on region `rl`, walk the manifold
    // triangle fan of `rl` around vertex `v` to find the unique non-crossing outgoing boundary
    // half-edge `(v -> w)` of `rl`.
    let next_boundary_vert = |rl: usize, u: usize, v: usize| -> Option<usize> {
        trace_fan_next(&tris, &half_edge_tri, &tri_region, rl, u, v)
    };

    // 6. Identify true B-Rep topological corner vertices:
    //    - incident to >= 3 distinct regions, OR
    //    - undirected boundary degree != 2 (pinch / saddle vertex), OR
    //    - sharp tangent kink (> ~45 deg) between the two incident boundary chords.
    let mut is_brep_vert = vec![false; mesh.verts.len()];
    for vi in 0..mesh.verts.len() {
        if vert_undir_deg[vi] == 0 {
            continue;
        }
        if vert_regions[vi].len() >= 3 || vert_undir_deg[vi] != 2 {
            is_brep_vert[vi] = true;
            continue;
        }
        // Check turning angle across degree-2 boundary vertex.
        let mut nbrs: [usize; 2] = [0; 2];
        let mut cnt = 0usize;
        for &rl in &vert_regions[vi] {
            if let Some(outs) = reg_out_edges[rl].get(&vi) {
                for &w in outs {
                    if cnt < 2 && (cnt == 0 || nbrs[0] != w) {
                        nbrs[cnt] = w;
                        cnt += 1;
                    }
                }
            }
        }
        if cnt == 2 {
            let d0 = (mesh.verts[vi] - mesh.verts[nbrs[0]]).normalized();
            let d1 = (mesh.verts[nbrs[1]] - mesh.verts[vi]).normalized();
            if d0.dot(d1) < 0.70 {
                is_brep_vert[vi] = true;
            }
        }
    }

    // 7. Trace maximal directed boundary chains for every region, preserving exact manifold loop
    //    ordering around pinch vertices via the triangle-fan successor rule.
    let mut visited_he: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut reg_dir_chains: Vec<Vec<DirChain>> = vec![Vec::new(); regions.len()];

    // 7a. First trace all open chains starting from B-Rep corner vertices.
    for (&(u0, v0), &(rl, rr)) in &boundary_he {
        if !is_brep_vert[u0] || visited_he.contains(&(u0, v0)) {
            continue;
        }
        let mut verts = vec![u0, v0];
        visited_he.insert((u0, v0));
        let mut prev = u0;
        let mut curr = v0;
        let mut is_closed = false;
        while !is_brep_vert[curr] {
            let next = next_boundary_vert(rl, prev, curr)?;
            let &(nrl, nrr) = boundary_he.get(&(curr, next))?;
            if nrl != rl || nrr != rr || visited_he.contains(&(curr, next)) {
                return None;
            }
            visited_he.insert((curr, next));
            verts.push(next);
            prev = curr;
            curr = next;
            if curr == u0 {
                is_closed = true;
                break;
            }
        }
        if curr == u0 {
            is_closed = true;
        }
        reg_dir_chains[rl].push(DirChain {
            verts,
            is_closed,
            reg_left: rl,
            reg_right: rr,
        });
    }

    // 7b. Next trace any remaining closed loops with zero B-Rep corner vertices (e.g., full 360°
    //     cylinder cap circles, through-hole circles, or closed cross-drill SSI loops).
    for (&(u0, v0), &(rl, rr)) in &boundary_he {
        if visited_he.contains(&(u0, v0)) {
            continue;
        }
        let mut verts = vec![u0, v0];
        visited_he.insert((u0, v0));
        let mut prev = u0;
        let mut curr = v0;
        while curr != u0 {
            let next = next_boundary_vert(rl, prev, curr)?;
            let &(nrl, nrr) = boundary_he.get(&(curr, next))?;
            if nrl != rl || nrr != rr || visited_he.contains(&(curr, next)) {
                return None;
            }
            visited_he.insert((curr, next));
            verts.push(next);
            prev = curr;
            curr = next;
        }
        // Canonicalize closed loop start to its minimum mesh vertex index so twin loops on
        // `rl` and `rr` share the exact same single `VERTEX_POINT`!
        let ring = &verts[..verts.len() - 1];
        let min_pos = ring
            .iter()
            .enumerate()
            .min_by_key(|&(_, &vi)| vi)
            .map(|(i, _)| i)?;
        let mut rotated = Vec::with_capacity(verts.len());
        rotated.extend_from_slice(&ring[min_pos..]);
        rotated.extend_from_slice(&ring[..min_pos]);
        rotated.push(ring[min_pos]);
        is_brep_vert[ring[min_pos]] = true;
        reg_dir_chains[rl].push(DirChain {
            verts: rotated,
            is_closed: true,
            reg_left: rl,
            reg_right: rr,
        });
    }

    // 8. Deduplicate directed chains into canonical undirected B-Rep edges shared by twin regions.
    //    Key a directed chain by `(first_half_edge)` and match against its exact reverse twin
    //    `(last_v, second_to_last_v)`!
    let mut he_to_edge: HashMap<(usize, usize), (usize, bool)> = HashMap::new();
    let mut brep_edges: Vec<BRepEdge> = Vec::new();
    let mut reg_oriented_chains: Vec<Vec<(usize, bool, usize, usize)>> =
        vec![Vec::new(); regions.len()];

    for rl in 0..regions.len() {
        for ch in &reg_dir_chains[rl] {
            if ch.verts.len() < 2 {
                return None;
            }
            let first_he = (ch.verts[0], ch.verts[1]);
            let rev_first_he = (ch.verts[ch.verts.len() - 1], ch.verts[ch.verts.len() - 2]);
            let (e_idx, same_sense) = if let Some(&(idx, _)) = he_to_edge.get(&rev_first_he) {
                // Verify twin matches exact reversed vertex sequence.
                let canonical = &brep_edges[idx].verts;
                if canonical.len() != ch.verts.len()
                    || !canonical
                        .iter()
                        .rev()
                        .zip(ch.verts.iter())
                        .all(|(a, b)| a == b)
                {
                    return None;
                }
                he_to_edge.insert(first_he, (idx, false));
                (idx, false)
            } else {
                let idx = brep_edges.len();
                brep_edges.push(BRepEdge {
                    verts: ch.verts.clone(),
                    is_closed: ch.is_closed,
                    reg_a: ch.reg_left,
                    reg_b: ch.reg_right,
                    step_edge_curve_id: 0,
                });
                he_to_edge.insert(first_he, (idx, true));
                (idx, true)
            };
            let v_start = ch.verts[0];
            let v_end = *ch.verts.last()?;
            reg_oriented_chains[rl].push((e_idx, same_sense, v_start, v_end));
        }
    }

    // Verify every single B-Rep edge has exact twin usage (1 `.T.` + 1 `.F.`).
    let mut edge_use_counts = vec![(0u8, 0u8); brep_edges.len()];
    for chains in &reg_oriented_chains {
        for &(e_idx, ss, _, _) in chains {
            if ss {
                edge_use_counts[e_idx].0 += 1;
            } else {
                edge_use_counts[e_idx].1 += 1;
            }
        }
    }
    if edge_use_counts.iter().any(|&(t, f)| t != 1 || f != 1) {
        return None;
    }

    // 9. Snap all B-Rep corner vertices onto their exact analytic surface intersections.
    let mut snapped_vert: HashMap<usize, Vec3> = HashMap::new();
    let max_snap = 0.03 * char_len;
    for vi in 0..mesh.verts.len() {
        if !is_brep_vert[vi] {
            continue;
        }
        let seed = mesh.verts[vi];
        // If this vertex touches ANY untagged planar facet, keep its exact polyhedral position so
        // adjacent planar facets never tilt out of plane.
        let touches_untagged = vert_regions[vi]
            .iter()
            .any(|&ri| regions[ri].surf.is_none());
        if touches_untagged {
            snapped_vert.insert(vi, seed);
            continue;
        }
        // Collect unique analytic surfaces incident to `vi`.
        let mut inc_surfs: Vec<AnalyticSurface> = Vec::new();
        let mut seen_ids: Vec<u32> = Vec::new();
        for &ri in &vert_regions[vi] {
            if let Some(sr) = regions[ri].surf {
                if !seen_ids.contains(&sr.id) {
                    seen_ids.push(sr.id);
                    inc_surfs.push(canon_surfs[sr.id as usize]);
                }
            }
        }
        let p_final = if inc_surfs.len() >= 3 {
            // Pick the 3 best-conditioned incident surfaces maximizing |det([g0, g1, g2])|.
            let mut best_triple: Option<(usize, usize, usize, f64)> = None;
            let k = inc_surfs.len().min(8);
            for a in 0..k {
                let ga = inc_surfs[a].unit_normal(seed);
                for b in (a + 1)..k {
                    let gb = inc_surfs[b].unit_normal(seed);
                    let ab = ga.cross(gb);
                    for (off, sc) in inc_surfs[(b + 1)..k].iter().enumerate() {
                        let c = b + 1 + off;
                        let det = ab.dot(sc.unit_normal(seed)).abs();
                        if best_triple.is_none_or(|bt| det > bt.3) {
                            best_triple = Some((a, b, c, det));
                        }
                    }
                }
            }
            if let Some((ia, ib, ic, _)) = best_triple.filter(|bt| bt.3 > 1e-4) {
                snap_3_surfaces(
                    &inc_surfs[ia],
                    &inc_surfs[ib],
                    &inc_surfs[ic],
                    seed,
                    max_snap,
                )
                .filter(|&p| {
                    inc_surfs
                        .iter()
                        .all(|s| s.signed_distance(p).abs() <= 1e-6 * char_len)
                })
                .unwrap_or(seed)
            } else {
                project_2_surfaces(&inc_surfs[0], &inc_surfs[1], seed, max_snap)
            }
        } else if inc_surfs.len() == 2 {
            project_2_surfaces(&inc_surfs[0], &inc_surfs[1], seed, max_snap)
        } else if inc_surfs.len() == 1 {
            let proj = inc_surfs[0].project_point(seed);
            if (proj - seed).len() <= max_snap {
                proj
            } else {
                seed
            }
        } else {
            seed
        };
        snapped_vert.insert(vi, p_final);
    }

    // 10. Emit STEP VERTEX_POINT entities for every B-Rep corner vertex (in deterministic index order).
    let mut w = StepWriter {
        out: &mut stage,
        next_id: &mut stage_id,
    };
    let mut vert_step_ids: HashMap<usize, (usize, usize)> =
        HashMap::with_capacity(snapped_vert.len());
    let mut sorted_bverts: Vec<usize> = snapped_vert.keys().copied().collect();
    sorted_bverts.sort_unstable();
    for vi in sorted_bverts {
        let (cp_id, vp_id) = w.vertex_point(snapped_vert[&vi]);
        vert_step_ids.insert(vi, (cp_id, vp_id));
    }

    // 11. Emit STEP EDGE_CURVE entities for every canonical B-Rep edge (LINE / CIRCLE / ELLIPSE /
    //     C1 Hermite cubic B_SPLINE_CURVE_WITH_KNOTS).
    let curve_tol = 2e-4 * char_len;
    let region_plane = |ri: usize| -> Option<AnalyticSurface> {
        let t = &tris[*regions[ri].tris.first()?];
        let p0 = mesh.verts[t.v[0]];
        let p1 = mesh.verts[t.v[1]];
        let p2 = mesh.verts[t.v[2]];
        let n = (p1 - p0).cross(p2 - p0).normalized();
        (n.len_sq() >= 0.5).then(|| AnalyticSurface::Plane {
            origin: p0,
            normal: n,
            ref_dir: ortho_ref_dir(n, Some(p1 - p0)),
        })
    };
    for edge in &mut brep_edges {
        let v_start = edge.verts[0];
        let v_end = *edge.verts.last()?;
        let (cp_start, vp_start) = vert_step_ids[&v_start];
        let (_, vp_end) = vert_step_ids[&v_end];
        let p_start = snapped_vert[&v_start];
        let p_end = snapped_vert[&v_end];

        let surf_a = regions[edge.reg_a]
            .surf
            .map(|sr| canon_surfs[sr.id as usize]);
        let surf_b = regions[edge.reg_b]
            .surf
            .map(|sr| canon_surfs[sr.id as usize]);

        // When an untagged planar facet borders a curved analytic surface, pass its exact facet
        // Plane so the seam edge lifts to an exact Plane∩Quadric CIRCLE/ELLIPSE arc (zero sagitta!).
        let eff_a = surf_a.or_else(|| surf_b.and_then(|_| region_plane(edge.reg_a)));
        let eff_b = surf_b.or_else(|| surf_a.and_then(|_| region_plane(edge.reg_b)));

        let curve_id = lift_edge_curve(
            &mut w,
            mesh,
            &edge.verts,
            edge.is_closed,
            cp_start,
            p_start,
            p_end,
            eff_a.as_ref(),
            eff_b.as_ref(),
            surf_a.is_none() || surf_b.is_none(),
            char_len,
            curve_tol,
        )?;
        edge.step_edge_curve_id = w.edge_curve(vp_start, vp_end, curve_id);
    }

    // 12. Emit STEP surfaces and ADVANCED_FACEs for every B-Rep region.
    let mut canon_surf_step_id: Vec<Option<usize>> = vec![None; canon_surfs.len()];
    let mut face_ids: Vec<usize> = Vec::with_capacity(regions.len());
    let mut face_mats: Vec<(usize, u16)> = Vec::with_capacity(regions.len());

    for (ri, region) in regions.iter().enumerate() {
        // Assemble directed B-Rep chains of `ri` into closed `EDGE_LOOP`s using exact manifold
        // triangle-fan pairing at any pinch vertex.
        let loops = assemble_region_loops(
            ri,
            &reg_dir_chains[ri],
            &reg_oriented_chains[ri],
            &snapped_vert,
            mesh,
            &tris,
            &half_edge_tri,
            &tri_region,
        )?;
        if loops.is_empty() {
            return None;
        }

        // Determine surface entity and outer-bound index.
        let (surf_step_id, same_sense, outer_idx) = if let Some(sr) = region.surf {
            let sid = match canon_surf_step_id[sr.id as usize] {
                Some(id) => id,
                None => {
                    let id = w.surface(&canon_surfs[sr.id as usize]);
                    canon_surf_step_id[sr.id as usize] = Some(id);
                    id
                }
            };
            let surf = &canon_surfs[sr.id as usize];
            let outer_i = pick_outer_loop_index(surf, sr.same_sense, &loops);
            (sid, sr.same_sense, outer_i)
        } else {
            // Untagged single triangle facet -> exact PLANE.
            let t = &tris[region.tris[0]];
            let p0 = mesh.verts[t.v[0]];
            let p1 = mesh.verts[t.v[1]];
            let p2 = mesh.verts[t.v[2]];
            let n = (p1 - p0).cross(p2 - p0).normalized();
            if n.len_sq() < 0.5 {
                return None;
            }
            let pl = AnalyticSurface::Plane {
                origin: p0,
                normal: n,
                ref_dir: ortho_ref_dir(n, Some(p1 - p0)),
            };
            (w.surface(&pl), true, Some(0))
        };

        let mut bound_ids = Vec::with_capacity(loops.len() + 1);
        for (li, lp) in loops.iter().enumerate() {
            let mut oe_ids = Vec::with_capacity(lp.edges.len());
            for &(e_idx, ss) in &lp.edges {
                oe_ids.push(w.oriented_edge(brep_edges[e_idx].step_edge_curve_id, ss));
            }
            let el_id = w.edge_loop(&oe_ids);
            let is_outer = outer_idx == Some(li);
            bound_ids.push(w.face_bound(el_id, is_outer));
        }

        // Conical apex / spherical pole interior singular vertex -> ISO 10303-21 VERTEX_LOOP.
        if let Some(sr) = region.surf {
            if let Some(apex_pt) = find_interior_singular_apex(
                &canon_surfs[sr.id as usize],
                &region.tris,
                &tris,
                mesh,
                &is_brep_vert,
                char_len,
            ) {
                let (_, vp_apex) = w.vertex_point(apex_pt);
                let vl_id = w.vertex_loop(vp_apex);
                bound_ids.push(w.face_bound(vl_id, false));
            }
        }

        let af_id = w.advanced_face(&bound_ids, surf_step_id, same_sense);
        face_ids.push(af_id);
        let dominant_mat = dominant_region_mat(&region.tris, &tris);
        face_mats.push((af_id, dominant_mat));
    }

    if face_ids.is_empty() {
        return None;
    }

    let sh_id = w.alloc();
    let msb_id = w.alloc();
    let f_list: Vec<String> = face_ids.iter().map(|id| format!("#{id}")).collect();
    let _ = writeln!(w.out, "#{sh_id}=CLOSED_SHELL('',({}));", f_list.join(","));
    let _ = writeln!(
        w.out,
        "#{msb_id}=MANIFOLD_SOLID_BREP('{}',#{sh_id});",
        step_escape_str(solid_name)
    );

    out.push_str(&stage);
    *next_id = stage_id;
    Some(StepSolidInfo { msb_id, face_mats })
}
