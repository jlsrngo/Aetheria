//! T-junction elimination, seam micro-edge repair, and folded-flap pruning.
use super::super::prelude::*;

use super::coplanar::unfold_coplanar_slivers;
use super::dedup::{cancel_opposing_and_dup_tris, collect_bad_edges_and_verts, count_bad_edges};
use super::point_bvh::PointBvh;

/// 3D point-BVH incremental T-junction resolver: splits boundary/unmatched triangle edges passing
/// through seam vertices, with an automatic full-edge fallback if a pinch sits on an interior edge.
pub(crate) fn eliminate_t_junctions(mesh: &mut PolyMesh, seg_tol: f64) {
    let seg_tol_sq = seg_tol * seg_tol;
    let end_tol_sq = (seg_tol * 0.25).max(1e-6).powi(2);
    let pad = seg_tol.max(1e-4);
    let max_faces = (mesh.faces.len() * 4 + 2048).min(250_000);
    let mut prev_bverts: Vec<usize> = Vec::new();
    let mut face_is_new: Vec<bool> = vec![true; mesh.faces.len()];
    let mut cand_verts: Vec<usize> = Vec::with_capacity(32);
    let mut bad_edges_only = true;

    for pass in 0..8 {
        if mesh.faces.len() >= max_faces {
            return;
        }
        let (bad_edges, bverts, bad_mask) = collect_bad_edges_and_verts(mesh);
        if bverts.is_empty() {
            return;
        }
        // Build sorted list of saturated undirected edges (`count >= 2`) so we never split an
        // edge at an acute-fan vertex whose sub-edges or interior spokes are already manifold
        // (while still allowing legitimate splits that close/cancel `count == 1` boundary slivers).
        let mut all_undir: Vec<u64> = Vec::with_capacity(mesh.faces.len() * 3);
        for f in &mesh.faces {
            let n = f.verts.len();
            for i in 0..n {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % n];
                if u != v {
                    let (lo, hi) = if u < v {
                        (u as u64, v as u64)
                    } else {
                        (v as u64, u as u64)
                    };
                    all_undir.push((lo << 32) | hi);
                }
            }
        }
        all_undir.sort_unstable();
        let mut sat_edges: Vec<u64> = Vec::with_capacity(all_undir.len() / 2);
        {
            let mut idx = 0;
            while idx < all_undir.len() {
                let ek = all_undir[idx];
                let mut end = idx + 1;
                while end < all_undir.len() && all_undir[end] == ek {
                    end += 1;
                }
                if end - idx >= 2 {
                    sat_edges.push(ek);
                }
                idx = end;
            }
        }
        let is_sat = |u: usize, v: usize| -> bool {
            let (lo, hi) = if u < v {
                (u as u64, v as u64)
            } else {
                (v as u64, u as u64)
            };
            sat_edges.binary_search(&((lo << 32) | hi)).is_ok()
        };
        let mut pass_new_dir: HashSet<u64> = HashSet::new();
        let bvh_all = if bverts.len() > 16 {
            Some(PointBvh::build(&mesh.verts, &bverts))
        } else {
            None
        };
        let bvh_new = if pass > 0 && !bad_edges_only {
            let new_bv: Vec<usize> = bverts
                .iter()
                .copied()
                .filter(|vi| prev_bverts.binary_search(vi).is_err())
                .collect();
            if new_bv.is_empty() {
                None
            } else {
                Some(PointBvh::build(&mesh.verts, &new_bv))
            }
        } else {
            None
        };

        let mut new_faces: Vec<Face> = Vec::with_capacity(mesh.faces.len() + 64);
        let mut next_is_new: Vec<bool> = Vec::with_capacity(mesh.faces.len() + 64);
        let mut did_split = false;

        // When scanning interior (`count == 2`) edges in the `!bad_edges_only` fallback, collect
        // proposals first and only split a non-bad edge if BOTH incident triangles split it at the
        // exact same vertex list. Half-splitting a manifold edge always breaks topology.
        type DeferredSplit = (usize, SmallVec<[usize; 4]>, bool);
        let mut deferred_splits: Vec<Option<DeferredSplit>> = if !bad_edges_only {
            vec![None; mesh.faces.len()]
        } else {
            Vec::new()
        };

        let nf_cur = mesh.faces.len();
        let mut old_faces = if bad_edges_only {
            std::mem::take(&mut mesh.faces)
        } else {
            Vec::new()
        };

        for fi_old in 0..nf_cur {
            let f_ref: &Face = if bad_edges_only {
                &old_faces[fi_old]
            } else {
                &mesh.faces[fi_old]
            };
            let is_new = face_is_new.get(fi_old).copied().unwrap_or(true);
            if f_ref.verts.len() != 3 || (bad_edges_only && new_faces.len() >= max_faces) {
                if bad_edges_only {
                    new_faces.push(std::mem::replace(
                        &mut old_faces[fi_old],
                        Face::new(SmallVec::new(), 0, 0),
                    ));
                    next_is_new.push(false);
                }
                continue;
            }
            let tri = [f_ref.verts[0], f_ref.verts[1], f_ref.verts[2]];
            let mut edge_bad_flags = [true; 3];
            let mut bad_edge_cnt = 3usize;
            if bad_edges_only {
                // O(1) reject: ~95% of faces have zero boundary vertices and cannot own a T-junction edge!
                if !bad_mask[tri[0]] && !bad_mask[tri[1]] && !bad_mask[tri[2]] {
                    new_faces.push(std::mem::replace(
                        &mut old_faces[fi_old],
                        Face::new(SmallVec::new(), 0, 0),
                    ));
                    next_is_new.push(false);
                    continue;
                }
                bad_edge_cnt = 0;
                for ei in 0..3 {
                    let u = tri[ei];
                    let v = tri[(ei + 1) % 3];
                    let is_bad = bad_mask[u] && bad_mask[v] && {
                        let (lo, hi) = if u < v {
                            (u as u64, v as u64)
                        } else {
                            (v as u64, u as u64)
                        };
                        bad_edges.binary_search(&((lo << 32) | hi)).is_ok()
                    };
                    edge_bad_flags[ei] = is_bad;
                    if is_bad {
                        bad_edge_cnt += 1;
                    }
                }
                if bad_edge_cnt == 0 {
                    new_faces.push(std::mem::replace(
                        &mut old_faces[fi_old],
                        Face::new(SmallVec::new(), 0, 0),
                    ));
                    next_is_new.push(false);
                    continue;
                }
            }
            if !bad_edges_only && !is_new && bvh_new.is_none() {
                continue;
            }
            let p0 = mesh.verts[tri[0]];
            let p1 = mesh.verts[tri[1]];
            let p2 = mesh.verts[tri[2]];
            // Use tight edge AABB when only 1 edge is bad (avoids pulling unrelated verts on long slivers!)
            let query_bb = if bad_edge_cnt == 1 {
                let ei = if edge_bad_flags[0] {
                    0
                } else if edge_bad_flags[1] {
                    1
                } else {
                    2
                };
                let a = mesh.verts[tri[ei]];
                let b = mesh.verts[tri[(ei + 1) % 3]];
                Aabb {
                    min: a.min(b),
                    max: a.max(b),
                }
            } else {
                Aabb {
                    min: p0.min(p1).min(p2),
                    max: p0.max(p1).max(p2),
                }
            };
            let verts_slice: &[usize] = if !bad_edges_only && !is_new {
                bvh_new
                    .as_ref()
                    .expect("bvh_new is built whenever !bad_edges_only")
                    .query_aabb(&query_bb, pad, &mut cand_verts);
                &cand_verts
            } else if let Some(ref bvh) = bvh_all {
                bvh.query_aabb(&query_bb, pad, &mut cand_verts);
                &cand_verts
            } else {
                &bverts
            };
            if verts_slice.is_empty() {
                if bad_edges_only {
                    new_faces.push(std::mem::replace(
                        &mut old_faces[fi_old],
                        Face::new(SmallVec::new(), 0, 0),
                    ));
                    next_is_new.push(false);
                }
                continue;
            }

            let n_orig = (p1 - p0).cross(p2 - p0);
            let orig_area2_sq = n_orig.len_sq();
            if orig_area2_sq < 1e-24 {
                if bad_edges_only {
                    new_faces.push(std::mem::replace(
                        &mut old_faces[fi_old],
                        Face::new(SmallVec::new(), 0, 0),
                    ));
                    next_is_new.push(false);
                }
                continue;
            }
            let min_dot = 1e-10 * orig_area2_sq;

            type EdgeSplitProposal = (usize, SmallVec<[(f64, usize); 4]>);
            let mut best_edge: Option<EdgeSplitProposal> = None;
            for ei in 0..3 {
                if !edge_bad_flags[ei] {
                    continue;
                }
                let a = mesh.verts[tri[ei]];
                let b = mesh.verts[tri[(ei + 1) % 3]];
                let c_pt = mesh.verts[tri[(ei + 2) % 3]];
                let ab = b - a;
                let ab_len_sq = ab.len_sq();
                if ab_len_sq < end_tol_sq * 4.0 {
                    continue;
                }
                let e_min = a.min(b) - Vec3::splat(pad);
                let e_max = a.max(b) + Vec3::splat(pad);
                // Endpoint exclusion as a fraction of the edge, capped to an absolute length so a
                // very long edge (large part, small cutter) still accepts seam vertices near its ends.
                let t_eps = (1e-5_f64).min(1e-5 / ab_len_sq.sqrt());
                let mut hits: SmallVec<[(f64, usize); 4]> = SmallVec::new();
                let a_id = tri[ei];
                let b_id = tri[(ei + 1) % 3];
                let c_id = tri[(ei + 2) % 3];
                for &bv in verts_slice {
                    if bv == tri[0] || bv == tri[1] || bv == tri[2] {
                        continue;
                    }
                    // Never split `[a, b, c]` at `bv` if interior diagonal `(bv, c)` is already
                    // saturated (`count >= 2`): emitting two more faces on `(bv, c)` guarantees NM.
                    if is_sat(bv, c_id) {
                        continue;
                    }
                    let q = mesh.verts[bv];
                    if q.x < e_min.x
                        || q.x > e_max.x
                        || q.y < e_min.y
                        || q.y > e_max.y
                        || q.z < e_min.z
                        || q.z > e_max.z
                    {
                        continue;
                    }
                    // Reject vertices already within snap distance of edge endpoints (prevents sliver cascades!)
                    if (q - a).len_sq() <= end_tol_sq || (q - b).len_sq() <= end_tol_sq {
                        continue;
                    }
                    let t = (q - a).dot(ab) / ab_len_sq;
                    if t > t_eps && t < 1.0 - t_eps {
                        let proj = a + ab * t;
                        if (q - proj).len_sq() < seg_tol_sq {
                            hits.push((t, bv));
                        }
                    }
                }
                if !hits.is_empty() {
                    hits.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.cmp(&y.1)));
                    // Deduplicate hits that are too close together along the edge
                    let mut filtered: SmallVec<[(f64, usize); 4]> = SmallVec::new();
                    for &(t, bv) in &hits {
                        if filtered.last().is_none_or(|&(_, prev_bv)| {
                            (mesh.verts[bv] - mesh.verts[prev_bv]).len_sq() > end_tol_sq
                        }) {
                            filtered.push((t, bv));
                        }
                    }
                    // Strip leading/trailing hits that would collide with an already-saturated
                    // (`count >= 2`) edge (classic acute-fan false positive on curved seams).
                    while let Some(&(_, first_bv)) = filtered.first() {
                        let dk = ((a_id as u64) << 32) | (first_bv as u64);
                        if is_sat(a_id, first_bv) || pass_new_dir.contains(&dk) {
                            filtered.remove(0);
                        } else {
                            break;
                        }
                    }
                    while let Some(&(_, last_bv)) = filtered.last() {
                        let dk = ((last_bv as u64) << 32) | (b_id as u64);
                        if is_sat(last_bv, b_id) || pass_new_dir.contains(&dk) {
                            filtered.pop();
                        } else {
                            break;
                        }
                    }
                    // Topology + orientation guard: reject any split whose sub-edges collide with
                    // a saturated edge or invert/collapse a sub-triangle.
                    if !filtered.is_empty() {
                        let mut valid_orient = true;
                        let mut prev_id = a_id;
                        let mut prev_pt = a;
                        for &(_, bv) in &filtered {
                            let dk = ((prev_id as u64) << 32) | (bv as u64);
                            if is_sat(prev_id, bv) || pass_new_dir.contains(&dk) {
                                valid_orient = false;
                                break;
                            }
                            let cur_pt = mesh.verts[bv];
                            if (cur_pt - prev_pt).cross(c_pt - prev_pt).dot(n_orig) <= min_dot {
                                valid_orient = false;
                                break;
                            }
                            prev_id = bv;
                            prev_pt = cur_pt;
                        }
                        let last_dk = ((prev_id as u64) << 32) | (b_id as u64);
                        if valid_orient
                            && (is_sat(prev_id, b_id)
                                || pass_new_dir.contains(&last_dk)
                                || (b - prev_pt).cross(c_pt - prev_pt).dot(n_orig) <= min_dot)
                        {
                            valid_orient = false;
                        }
                        if valid_orient {
                            best_edge = Some((ei, filtered));
                            break;
                        }
                    }
                }
            }

            if bad_edges_only {
                let f = std::mem::replace(&mut old_faces[fi_old], Face::new(SmallVec::new(), 0, 0));
                if let Some((ei, hits)) = best_edge {
                    did_split = true;
                    let a = tri[ei];
                    let b = tri[(ei + 1) % 3];
                    let c = tri[(ei + 2) % 3];
                    let mut prev = a;
                    for &(_, bv) in &hits {
                        pass_new_dir.insert(((prev as u64) << 32) | (bv as u64));
                        let mut nf = f.clone();
                        nf.verts = SmallVec::from_slice(&[prev, bv, c]);
                        new_faces.push(nf);
                        next_is_new.push(true);
                        prev = bv;
                    }
                    pass_new_dir.insert(((prev as u64) << 32) | (b as u64));
                    let mut last_f = f;
                    last_f.verts = SmallVec::from_slice(&[prev, b, c]);
                    new_faces.push(last_f);
                    next_is_new.push(true);
                } else {
                    new_faces.push(f);
                    next_is_new.push(false);
                }
            } else if let Some((ei, hits)) = best_edge {
                let u = tri[ei];
                let v = tri[(ei + 1) % 3];
                let is_bad = bad_mask[u] && bad_mask[v] && {
                    let (lo, hi) = if u < v {
                        (u as u64, v as u64)
                    } else {
                        (v as u64, u as u64)
                    };
                    bad_edges.binary_search(&((lo << 32) | hi)).is_ok()
                };
                let hit_ids: SmallVec<[usize; 4]> = hits.iter().map(|&(_, bv)| bv).collect();
                deferred_splits[fi_old] = Some((ei, hit_ids, is_bad));
            }
        }

        if !bad_edges_only {
            // Pair-match proposed splits on interior (`!is_bad`) edges: only commit if BOTH
            // incident faces propose splitting the same edge at the exact same vertices.
            let mut interior_props: Vec<(u64, usize, SmallVec<[usize; 4]>)> = Vec::new();
            for (fi, prop) in deferred_splits.iter().enumerate() {
                if let Some((ei, hit_ids, false)) = prop {
                    let fv = &mesh.faces[fi].verts;
                    let u = fv[*ei];
                    let v = fv[(*ei + 1) % 3];
                    let (ek, canon_hits) = if u < v {
                        (((u as u64) << 32) | (v as u64), hit_ids.clone())
                    } else {
                        let mut rev = hit_ids.clone();
                        rev.reverse();
                        (((v as u64) << 32) | (u as u64), rev)
                    };
                    interior_props.push((ek, fi, canon_hits));
                }
            }
            interior_props.sort_unstable_by_key(|&(ek, fi, _)| (ek, fi));
            let mut k = 0;
            while k < interior_props.len() {
                let ek = interior_props[k].0;
                let mut m = k + 1;
                while m < interior_props.len() && interior_props[m].0 == ek {
                    m += 1;
                }
                let matched_pair = (m - k) == 2 && interior_props[k].2 == interior_props[k + 1].2;
                if !matched_pair {
                    for item in &interior_props[k..m] {
                        deferred_splits[item.1] = None;
                    }
                }
                k = m;
            }

            for (fi_old, f) in mesh.faces.drain(..).enumerate() {
                if new_faces.len() < max_faces {
                    if let Some((ei, hit_ids, _)) = &deferred_splits[fi_old] {
                        did_split = true;
                        let tri = [f.verts[0], f.verts[1], f.verts[2]];
                        let a = tri[*ei];
                        let b = tri[(*ei + 1) % 3];
                        let c = tri[(*ei + 2) % 3];
                        let mut prev = a;
                        for &bv in hit_ids {
                            let mut nf = f.clone();
                            nf.verts = SmallVec::from_slice(&[prev, bv, c]);
                            new_faces.push(nf);
                            next_is_new.push(true);
                            prev = bv;
                        }
                        let mut last_f = f;
                        last_f.verts = SmallVec::from_slice(&[prev, b, c]);
                        new_faces.push(last_f);
                        next_is_new.push(true);
                        continue;
                    }
                }
                new_faces.push(f);
                next_is_new.push(false);
            }
        }
        mesh.faces = new_faces;
        face_is_new = next_is_new;
        prev_bverts = bverts;
        if !did_split {
            if bad_edges_only {
                // Rare fallback: check interior edges in case a seam vertex sits on a count==2 edge.
                bad_edges_only = false;
                face_is_new.fill(true);
                continue;
            }
            break;
        }
    }
}

pub(crate) fn repair_seam_micro_edges(mesh: &mut PolyMesh) {
    for &snap_tol in &[5e-6_f64, 2e-5_f64, 8e-5_f64, 2e-4_f64] {
        let mut blist = collect_bad_edges_and_verts(mesh).1;
        if blist.is_empty() {
            return;
        }
        // Sort by X for O(B log B) spatial sweep instead of O(B^2) pairwise checks
        blist.sort_unstable_by(|&a, &b| {
            mesh.verts[a]
                .x
                .total_cmp(&mesh.verts[b].x)
                .then_with(|| a.cmp(&b))
        });
        let mut remap: Vec<usize> = (0..mesh.verts.len()).collect();
        let tol_sq = snap_tol * snap_tol;
        let mut merged_any = false;
        for i in 0..blist.len() {
            let vi = blist[i];
            if remap[vi] != vi {
                continue;
            }
            let pi = mesh.verts[vi];
            let max_x = pi.x + snap_tol;
            for &vj in &blist[(i + 1)..] {
                if mesh.verts[vj].x > max_x {
                    break;
                }
                if remap[vj] != vj {
                    continue;
                }
                if (mesh.verts[vj] - pi).len_sq() <= tol_sq {
                    remap[vj] = vi;
                    merged_any = true;
                }
            }
        }
        if merged_any {
            for f in &mut mesh.faces {
                for vi in &mut f.verts {
                    *vi = remap[*vi];
                }
            }
            mesh.faces.retain(|f| {
                f.verts.len() == 3
                    && f.verts[0] != f.verts[1]
                    && f.verts[1] != f.verts[2]
                    && f.verts[2] != f.verts[0]
            });
            cancel_opposing_and_dup_tris(mesh);
            unfold_coplanar_slivers(mesh);
            eliminate_t_junctions(mesh, snap_tol.clamp(1e-5, 2e-5));
            cancel_opposing_and_dup_tris(mesh);
        } else if snap_tol > 1e-5 && snap_tol <= 2e-5 {
            eliminate_t_junctions(mesh, snap_tol);
            cancel_opposing_and_dup_tris(mesh);
        }
    }
}

pub(crate) fn prune_folded_flaps(mesh: &mut PolyMesh) {
    for _ in 0..8 {
        if count_bad_edges(mesh) == 0 {
            return;
        }
        // Build edge -> incident faces lookup (zero HashMap via sort)
        let nf = mesh.faces.len();
        let mut edge_inc: Vec<(u64, usize)> = Vec::with_capacity(nf * 3);
        for (fi, f) in mesh.faces.iter().enumerate() {
            let n = f.verts.len();
            for i in 0..n {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % n];
                if u != v {
                    let (a, b) = if u < v { (u, v) } else { (v, u) };
                    edge_inc.push((((a as u64) << 32) | (b as u64), fi));
                }
            }
        }
        edge_inc.sort_unstable();
        let mut counts: Vec<(u64, u32, usize, usize)> = Vec::with_capacity(edge_inc.len() / 2 + 1);
        let mut i = 0;
        while i < edge_inc.len() {
            let k = edge_inc[i].0;
            let mut j = i + 1;
            while j < edge_inc.len() && edge_inc[j].0 == k {
                j += 1;
            }
            counts.push((k, (j - i) as u32, i, j));
            i = j;
        }
        let edge_key_u64 = |u: usize, v: usize| -> u64 {
            let (a, b) = if u < v { (u, v) } else { (v, u) };
            ((a as u64) << 32) | (b as u64)
        };
        let lookup = |k: u64| -> (u32, usize, usize) {
            counts
                .binary_search_by_key(&k, |&(ek, _, _, _)| ek)
                .map_or((0, 0, 0), |idx| {
                    (counts[idx].1, counts[idx].2, counts[idx].3)
                })
        };

        let is_sliver = |fi: usize| -> bool {
            let f = &mesh.faces[fi];
            if f.verts.len() != 3 {
                return false;
            }
            let pa = mesh.verts[f.verts[0]];
            let pb = mesh.verts[f.verts[1]];
            let pc = mesh.verts[f.verts[2]];
            let area2 = (pb - pa).cross(pc - pa).len();
            let max_e = (pb - pa)
                .len()
                .max((pc - pb).len())
                .max((pa - pc).len())
                .max(1e-12);
            area2 / max_e < 2e-3
        };

        let mut to_remove: HashSet<usize> = HashSet::new();
        let mut visited = vec![false; nf];
        for seed in 0..nf {
            if visited[seed] || !is_sliver(seed) {
                continue;
            }
            let f = &mesh.faces[seed];
            let es = [
                edge_key_u64(f.verts[0], f.verts[1]),
                edge_key_u64(f.verts[1], f.verts[2]),
                edge_key_u64(f.verts[2], f.verts[0]),
            ];
            let cs = [lookup(es[0]).0, lookup(es[1]).0, lookup(es[2]).0];
            // Seed must touch at least one boundary (1) edge
            if !cs.contains(&1) {
                continue;
            }
            // Fast path: classic single-triangle [1, >=3, >=3] flap
            let mut cs_sorted = cs;
            cs_sorted.sort_unstable();
            if cs_sorted[0] == 1 && cs_sorted[1] >= 3 && cs_sorted[2] >= 3 {
                visited[seed] = true;
                to_remove.insert(seed);
                continue;
            }
            // Generalized path: flood-fill small connected sliver-flap component (up to 16 tris)
            // across internal count==2 edges. Valid to remove iff EVERY outer perimeter edge of
            // the component has mesh count == 1 or >= 3 (leaves zero new host boundary edges!).
            let mut comp: SmallVec<[usize; 16]> = SmallVec::new();
            let mut queue: SmallVec<[usize; 16]> = SmallVec::new();
            visited[seed] = true;
            queue.push(seed);
            let mut valid_comp = true;
            while let Some(cur) = queue.pop() {
                comp.push(cur);
                if comp.len() > 16 {
                    valid_comp = false;
                    break;
                }
                let cf = &mesh.faces[cur];
                for e_idx in 0..3 {
                    let ek = edge_key_u64(cf.verts[e_idx], cf.verts[(e_idx + 1) % 3]);
                    let (cnt, s, e) = lookup(ek);
                    if cnt == 2 {
                        let mut found_sliver_nbr = false;
                        for &(_, nbr) in &edge_inc[s..e] {
                            if nbr == cur {
                                continue;
                            }
                            if is_sliver(nbr) {
                                found_sliver_nbr = true;
                                if !visited[nbr] {
                                    visited[nbr] = true;
                                    queue.push(nbr);
                                }
                            }
                        }
                        if !found_sliver_nbr {
                            // Would expose a non-sliver host manifold edge!
                            valid_comp = false;
                            break;
                        }
                    }
                }
                if !valid_comp {
                    break;
                }
            }
            if !valid_comp || comp.is_empty() {
                continue;
            }
            // Verify external boundary of `comp`: must touch at least one count==1 and one count>=3 edge,
            // and ZERO count==2 edges leaving `comp`.
            let mut comp_edges: SmallVec<[u64; 32]> = SmallVec::new();
            for &fi in &comp {
                let cf = &mesh.faces[fi];
                for e_idx in 0..3 {
                    comp_edges.push(edge_key_u64(cf.verts[e_idx], cf.verts[(e_idx + 1) % 3]));
                }
            }
            comp_edges.sort_unstable();
            let mut has_b = false;
            let mut has_nm = false;
            let mut touches_host_2 = false;
            let mut ei = 0;
            while ei < comp_edges.len() {
                let ek = comp_edges[ei];
                let mut ej = ei + 1;
                while ej < comp_edges.len() && comp_edges[ej] == ek {
                    ej += 1;
                }
                if ej - ei == 1 {
                    let cnt = lookup(ek).0;
                    if cnt == 1 {
                        has_b = true;
                    } else if cnt >= 3 {
                        has_nm = true;
                    } else {
                        touches_host_2 = true;
                        break;
                    }
                }
                ei = ej;
            }
            if has_b && has_nm && !touches_host_2 {
                for &fi in &comp {
                    to_remove.insert(fi);
                }
            }
        }
        if to_remove.is_empty() {
            break;
        }
        let mut idx = 0usize;
        mesh.faces.retain(|_| {
            let keep = !to_remove.contains(&idx);
            idx += 1;
            keep
        });
    }
}
