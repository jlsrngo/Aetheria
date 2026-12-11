//! Deterministic post-boolean topology repair pipeline.
use super::prelude::*;

/// Seal isolated 3-edge micro-sliver boundary holes `(a -> b -> c -> a)` left when `emit_poly_tris`
/// drops a near-collinear seam triangle (height < 1e-4). Adds the matching closing triangle `[a, c, b]`
/// (inheriting material/tag from the longest adjacent edge), which `unfold_coplanar_slivers` then
/// immediately edge-flips into two healthy triangles.
pub(crate) fn seal_micro_tri_holes(mesh: &mut PolyMesh) -> bool {
    let nf = mesh.faces.len();
    if nf < 4 {
        return false;
    }
    let mut half_edges: Vec<(u64, usize, usize, u32)> = Vec::with_capacity(nf * 3);
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() != 3 {
            continue;
        }
        for ei in 0..3 {
            let u = f.verts[ei];
            let v = f.verts[(ei + 1) % 3];
            if u == v {
                continue;
            }
            let (lo, hi) = if u < v {
                (u as u64, v as u64)
            } else {
                (v as u64, u as u64)
            };
            half_edges.push(((lo << 32) | hi, u, v, fi as u32));
        }
    }
    half_edges.sort_unstable_by_key(|&(ek, _, _, fi)| (ek, fi));

    // Collect strictly naked boundary half-edges `(u -> v)` (undirected count == 1)
    let mut b_edges: Vec<(usize, usize, u32)> = Vec::new();
    let mut i = 0;
    while i < half_edges.len() {
        let ek = half_edges[i].0;
        let mut j = i + 1;
        while j < half_edges.len() && half_edges[j].0 == ek {
            j += 1;
        }
        if j - i == 1 {
            b_edges.push((half_edges[i].1, half_edges[i].2, half_edges[i].3));
        }
        i = j;
    }
    if b_edges.len() < 3 || b_edges.len() > 48 {
        return false;
    }

    // Match 3-cycles `(a -> b), (b -> c), (c -> a)` where each vertex has unique outgoing edge
    let mut used = vec![false; b_edges.len()];
    let mut added = false;
    for i0 in 0..b_edges.len() {
        if used[i0] {
            continue;
        }
        let (a, b, f0) = b_edges[i0];
        let Some(i1) = (0..b_edges.len()).find(|&k| !used[k] && b_edges[k].0 == b) else {
            continue;
        };
        let (_, c, f1) = b_edges[i1];
        if c == a || c == b {
            continue;
        }
        let Some(i2) =
            (0..b_edges.len()).find(|&k| !used[k] && b_edges[k].0 == c && b_edges[k].1 == a)
        else {
            continue;
        };
        let f2 = b_edges[i2].2;
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let pc = mesh.verts[c];
        let e0 = (pb - pa).len();
        let e1 = (pc - pb).len();
        let e2 = (pa - pc).len();
        let max_e = e0.max(e1).max(e2).max(1e-12);
        let h = (pb - pa).cross(pc - pa).len() / max_e;
        // Only seal genuine micro-sliver seam holes (height < 1e-4)
        if h < 1e-4 {
            let src_fi = if e0 >= e1 && e0 >= e2 {
                f0 as usize
            } else if e1 >= e2 {
                f1 as usize
            } else {
                f2 as usize
            };
            let src = &mesh.faces[src_fi];
            let mut nf_face = Face::new(SmallVec::from_slice(&[a, c, b]), src.lineage, src.op_id);
            nf_face.mat_id = src.mat_id;
            nf_face.surface = src.surface;
            mesh.faces.push(nf_face);
            used[i0] = true;
            used[i1] = true;
            used[i2] = true;
            added = true;
        }
    }
    // Second pass: resolve 4-edge pinched sliver boundary cycles `(m -> b -> a -> c -> m)`
    // where a single boundary triangle `[b, a, c]` owns both `(b -> a)` and `(a -> c)` and vertex
    // `m` sits within sliver tolerance along corner `a`'s two naked edges (caused when one seam side
    // split edge `(a, b)` at `m` after `(a, m)` saturated on an adjacent sheet). Morphing corner
    // `a` -> `m` produces `[b, m, c]`, closing all 4 boundary half-edges whenever winding matches.
    let mut morphed = false;
    for i0 in 0..b_edges.len() {
        if used[i0] {
            continue;
        }
        let (b, a, fi) = b_edges[i0];
        let Some(i1) = (0..b_edges.len())
            .find(|&k| !used[k] && b_edges[k].0 == a && b_edges[k].2 == fi && b_edges[k].1 != b)
        else {
            continue;
        };
        let c = b_edges[i1].1;
        let Some(i2) = (0..b_edges.len())
            .find(|&k| !used[k] && b_edges[k].0 == c && b_edges[k].1 != a && b_edges[k].1 != b)
        else {
            continue;
        };
        let m = b_edges[i2].1;
        let Some(i3) =
            (0..b_edges.len()).find(|&k| !used[k] && b_edges[k].0 == m && b_edges[k].1 == b)
        else {
            continue;
        };
        let f = &mesh.faces[fi as usize];
        if f.verts.len() != 3 {
            continue;
        }
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let pc = mesh.verts[c];
        let pm = mesh.verts[m];
        let max_ab = (pb - pa)
            .len()
            .max((pm - pa).len())
            .max((pm - pb).len())
            .max(1e-12);
        let max_ac = (pc - pa)
            .len()
            .max((pm - pa).len())
            .max((pm - pc).len())
            .max(1e-12);
        let h_ab = (pb - pa).cross(pm - pa).len() / max_ab;
        let h_ac = (pc - pa).cross(pm - pa).len() / max_ac;
        if h_ab >= 2e-4 || h_ac >= 2e-4 {
            continue;
        }
        let n_old = (pa - pb).cross(pc - pb);
        let n_new = (pm - pb).cross(pc - pb);
        let old_sq = n_old.len_sq();
        let new_sq = n_new.len_sq();
        if old_sq < 1e-24 || new_sq < 1e-24 || n_new.dot(n_old) <= 1e-6 * old_sq.min(new_sq) {
            continue;
        }
        let face = &mut mesh.faces[fi as usize];
        if let Some(pos) = face.verts.iter().position(|&v| v == a) {
            face.verts[pos] = m;
            used[i0] = true;
            used[i1] = true;
            used[i2] = true;
            used[i3] = true;
            morphed = true;
        }
    }
    added || morphed
}

/// On a closed undirected 2-manifold (`NM == 0 && B == 0`), flip any isolated triangle whose 3
/// edges ALL share the same half-edge direction as their manifold neighbors (e.g., a micro-sliver
/// whose vertices were snapped past collinearity). Subsequent `unfold_coplanar_slivers` then
/// replaces any resulting 180Â°-folded coplanar pair with two properly oriented triangles.
pub(crate) fn fix_isolated_flipped_faces(mesh: &mut PolyMesh) {
    let nf = mesh.faces.len();
    if nf < 4 {
        return;
    }
    let mut half_edges: Vec<(u64, u32, u8)> = Vec::with_capacity(nf * 3);
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() != 3 {
            continue;
        }
        for ei in 0..3 {
            let u = f.verts[ei];
            let v = f.verts[(ei + 1) % 3];
            if u == v {
                continue;
            }
            if u < v {
                half_edges.push((((u as u64) << 32) | (v as u64), fi as u32, 0));
            } else {
                half_edges.push((((v as u64) << 32) | (u as u64), fi as u32, 1));
            }
        }
    }
    half_edges.sort_unstable_by_key(|&(ek, fi, _)| (ek, fi));
    let mut bad_edge_cnt = vec![0u8; nf];
    let mut i = 0;
    while i < half_edges.len() {
        let ek = half_edges[i].0;
        let mut j = i + 1;
        while j < half_edges.len() && half_edges[j].0 == ek {
            j += 1;
        }
        if j - i == 2 && half_edges[i].2 == half_edges[i + 1].2 {
            bad_edge_cnt[half_edges[i].1 as usize] += 1;
            bad_edge_cnt[half_edges[i + 1].1 as usize] += 1;
        }
        i = j;
    }
    for (fi, &cnt) in bad_edge_cnt.iter().enumerate() {
        if cnt == 3 && mesh.faces[fi].verts.len() == 3 {
            mesh.faces[fi].verts.swap(1, 2);
            if let Some(sr) = mesh.faces[fi].surface {
                mesh.faces[fi].surface = Some(sr.flipped());
            }
        }
    }
}

/// Unfold 180Â°-folded coplanar sliver triangles across shared interior manifold edges via exact
/// zero-geometry-change edge flips `(a, b) -> (c, d)`. Preserves manifoldness, winding, and volume
/// while eliminating self-intersections caused by seam snapping across ultra-thin coplanar wedges.
pub(crate) fn unfold_coplanar_slivers(mesh: &mut PolyMesh) {
    let nf = mesh.faces.len();
    if nf < 4 {
        return;
    }
    for _pass in 0..4 {
        // Build sorted undirected edge -> incident face list (zero HashMap)
        let mut edge_inc: Vec<(u64, u32, u8)> = Vec::with_capacity(nf * 3);
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.verts.len() != 3 {
                continue;
            }
            for ei in 0..3 {
                let u = f.verts[ei];
                let v = f.verts[(ei + 1) % 3];
                if u == v {
                    continue;
                }
                let (lo, hi) = if u < v {
                    (u as u64, v as u64)
                } else {
                    (v as u64, u as u64)
                };
                edge_inc.push(((lo << 32) | hi, fi as u32, ei as u8));
            }
        }
        edge_inc.sort_unstable();
        let has_edge = |u: usize, v: usize| -> bool {
            let (lo, hi) = if u < v {
                (u as u64, v as u64)
            } else {
                (v as u64, u as u64)
            };
            let ek = (lo << 32) | hi;
            edge_inc.binary_search_by_key(&ek, |&(k, _, _)| k).is_ok()
        };

        let mut flipped_face = vec![false; nf];
        let mut added_edges: Vec<u64> = Vec::new();
        let mut flipped_any = false;

        let mut i = 0;
        while i < edge_inc.len() {
            let ek = edge_inc[i].0;
            let mut j = i + 1;
            while j < edge_inc.len() && edge_inc[j].0 == ek {
                j += 1;
            }
            if j - i == 2 {
                let f1 = edge_inc[i].1 as usize;
                let e1 = edge_inc[i].2 as usize;
                let f2 = edge_inc[i + 1].1 as usize;
                let e2 = edge_inc[i + 1].2 as usize;
                if !flipped_face[f1]
                    && !flipped_face[f2]
                    && mesh.faces[f1].mat_id == mesh.faces[f2].mat_id
                    && mesh.faces[f1].op_id == mesh.faces[f2].op_id
                {
                    let a = mesh.faces[f1].verts[e1];
                    let b = mesh.faces[f1].verts[(e1 + 1) % 3];
                    let c = mesh.faces[f1].verts[(e1 + 2) % 3];
                    let a2 = mesh.faces[f2].verts[e2];
                    let b2 = mesh.faces[f2].verts[(e2 + 1) % 3];
                    let d = mesh.faces[f2].verts[(e2 + 2) % 3];
                    // Must be consistently opposed half-edges: f1 has (a -> b), f2 has (b -> a)
                    if a2 == b
                        && b2 == a
                        && c != d
                        && mesh.faces[f1].surface == mesh.faces[f2].surface
                    {
                        let pa = mesh.verts[a];
                        let pb = mesh.verts[b];
                        let pc = mesh.verts[c];
                        let pd = mesh.verts[d];
                        let n1 = (pb - pa).cross(pc - pa);
                        let n2 = (pa - pb).cross(pd - pb);
                        let l1 = n1.len();
                        let l2 = n2.len();
                        // Detect either:
                        // (1) 180Â°-folded coplanar pair (opposite normals on the same plane), OR
                        // (2) Zero-area / collinear bridge sliver lying on the shared edge of a larger
                        //     coplanar triangle (which blocks direct vertex sharing across a rim!).
                        let is_folded =
                            l1 > 1e-18 && l2 > 1e-18 && n1.dot(n2) < -(1.0 - 1e-4) * l1 * l2;
                        let is_collinear_cap =
                            (l1 > 1e-14 && l2 <= 1e-10 * l1) || (l2 > 1e-14 && l1 <= 1e-10 * l2);
                        if is_folded || is_collinear_cap {
                            let n_true = if l2 >= l1 { n2 / l2 } else { n1 / l1 };
                            let plane_ok = (pc - pa).dot(n_true).abs() < 1e-6
                                && (pd - pa).dot(n_true).abs() < 1e-6;
                            if plane_ok {
                                let nt1 = (pd - pa).cross(pc - pa);
                                let nt2 = (pb - pd).cross(pc - pd);
                                let lt1 = nt1.len();
                                let lt2 = nt2.len();
                                let min_a = if is_folded {
                                    1e-12 * l1.max(l2)
                                } else {
                                    (1e-10 * l1.max(l2)).max(l1.min(l2) * 10.0)
                                };
                                if lt1 > min_a
                                    && lt2 > min_a
                                    && nt1.dot(n_true) > lt1 * (1.0 - 1e-4)
                                    && nt2.dot(n_true) > lt2 * (1.0 - 1e-4)
                                    && !has_edge(c, d)
                                {
                                    let (lo, hi) = if c < d {
                                        (c as u64, d as u64)
                                    } else {
                                        (d as u64, c as u64)
                                    };
                                    let new_ek = (lo << 32) | hi;
                                    if !added_edges.contains(&new_ek) {
                                        mesh.faces[f1].verts = SmallVec::from_slice(&[a, d, c]);
                                        mesh.faces[f2].verts = SmallVec::from_slice(&[d, b, c]);
                                        flipped_face[f1] = true;
                                        flipped_face[f2] = true;
                                        added_edges.push(new_ek);
                                        flipped_any = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            i = j;
        }
        if !flipped_any {
            break;
        }
    }
}

/// Strictly manifold-preserving, zero-error coplanar & collinear-ridge half-edge collapse.
/// Enforces the exact Edelsbrunner Link Condition (`|N(u) âˆ© N(v)| == 2`, `shared_faces == 2`)
/// plus positive oriented area preservation so `WT=true, NM=0` and exact volume are invariant.
pub(crate) fn simplify_coplanar_mesh(mesh: &mut PolyMesh) {
    let nv = mesh.verts.len();
    let nf = mesh.faces.len();
    if nf < 12 || nv < 8 {
        return;
    }
    let mut alive = vec![true; nf];
    let mut f_norm: Vec<Vec3> = Vec::with_capacity(nf);
    let mut v_faces: Vec<SmallVec<[u32; 8]>> = vec![SmallVec::new(); nv];

    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.verts.len() != 3 {
            alive[fi] = false;
            f_norm.push(Vec3::ZERO);
            continue;
        }
        let a = mesh.verts[f.verts[0]];
        let b = mesh.verts[f.verts[1]];
        let c = mesh.verts[f.verts[2]];
        let n = (b - a).cross(c - a).normalized();
        f_norm.push(n);
        for &vi in &f.verts {
            v_faces[vi].push(fi as u32);
        }
    }

    let mut total_collapsed = 0usize;
    let mut nbrs_u: SmallVec<[usize; 16]> = SmallVec::new();
    let mut nbrs_v: SmallVec<[usize; 16]> = SmallVec::new();
    // Track which vertices are dirty (need re-checking) and which have dead faces to prune.
    let mut dirty_v = vec![true; nv];
    let mut needs_prune = vec![false; nv];

    for _pass in 0..3 {
        let mut pass_collapsed = 0usize;
        for u in 0..nv {
            if !dirty_v[u] {
                continue;
            }
            dirty_v[u] = false;
            if needs_prune[u] {
                v_faces[u].retain(|fi| alive[*fi as usize]);
                needs_prune[u] = false;
            }
            if v_faces[u].len() < 3 {
                continue;
            }
            // Check distinct plane normals, consistent material, and analytic surface groups across incident faces of `u`
            let mut planes: SmallVec<[Vec3; 3]> = SmallVec::new();
            let mut surfs: SmallVec<[Option<SurfaceRef>; 3]> = SmallVec::new();
            let mat0 = mesh.faces[v_faces[u][0] as usize].mat_id;
            let mut skip = false;
            for &fi32 in &v_faces[u] {
                let fi = fi32 as usize;
                if mesh.faces[fi].mat_id != mat0 {
                    skip = true;
                    break;
                }
                let s = mesh.faces[fi].surface;
                if !surfs.contains(&s) {
                    if surfs.len() >= 2 {
                        skip = true;
                        break;
                    }
                    surfs.push(s);
                }
                let n = f_norm[fi];
                if n.len_sq() < 0.5 {
                    skip = true;
                    break;
                }
                if !planes.iter().any(|p| p.dot(n) > 1.0 - 1e-6) {
                    if planes.len() >= 2 {
                        // Corner with >=3 distinct planes: preserve exact geometry!
                        skip = true;
                        break;
                    }
                    planes.push(n);
                }
            }
            if skip || planes.is_empty() || surfs.len() > planes.len() {
                continue;
            }

            // Collect deterministic sorted neighbor vertices of `u`
            nbrs_u.clear();
            for &fi32 in &v_faces[u] {
                for &vi in &mesh.faces[fi32 as usize].verts {
                    if vi != u && !nbrs_u.contains(&vi) {
                        nbrs_u.push(vi);
                    }
                }
            }
            nbrs_u.sort_unstable();

            let pu = mesh.verts[u];
            let mut target_v = None;
            let mut shared_pair = [0usize; 2];

            'try_nbr: for &v in &nbrs_u {
                let dir = mesh.verts[v] - pu;
                let dlen = dir.len();
                if dlen < 1e-10 {
                    continue;
                }
                let udir = dir / dlen;
                // Exact zero-error plane/ridge constraint
                if planes.iter().any(|p| p.dot(udir).abs() > 1e-5) {
                    continue;
                }
                // Count shared alive faces between u and v (must be exactly 2)
                let mut scnt = 0usize;
                for &fi32 in &v_faces[u] {
                    let fv = &mesh.faces[fi32 as usize].verts;
                    if fv[0] == v || fv[1] == v || fv[2] == v {
                        if scnt < 2 {
                            shared_pair[scnt] = fi32 as usize;
                        }
                        scnt += 1;
                    }
                }
                if scnt != 2 {
                    continue;
                }

                // Only prune `v_faces[v]` when one of `v`'s faces was actually killed
                if needs_prune[v] {
                    v_faces[v].retain(|fi| alive[*fi as usize]);
                    needs_prune[v] = false;
                }
                nbrs_v.clear();
                for &fi32 in &v_faces[v] {
                    for &vi in &mesh.faces[fi32 as usize].verts {
                        if vi != v && !nbrs_v.contains(&vi) {
                            nbrs_v.push(vi);
                        }
                    }
                }
                let common = nbrs_u.iter().filter(|x| nbrs_v.contains(x)).count();
                if common != 2 {
                    continue;
                }

                // Ensure every remaining triangle incident to `u` stays valid & unflipped after `u -> v`
                let pv = mesh.verts[v];
                for &fi32 in &v_faces[u] {
                    let fi = fi32 as usize;
                    if fi == shared_pair[0] || fi == shared_pair[1] {
                        continue;
                    }
                    let fv = &mesh.faces[fi].verts;
                    let a = if fv[0] == u { pv } else { mesh.verts[fv[0]] };
                    let b = if fv[1] == u { pv } else { mesh.verts[fv[1]] };
                    let c = if fv[2] == u { pv } else { mesh.verts[fv[2]] };
                    let cross = (b - a).cross(c - a);
                    let cl = cross.len();
                    if cl < 1e-10 || cross.dot(f_norm[fi]) < cl * (1.0 - 1e-4) {
                        continue 'try_nbr;
                    }
                }

                target_v = Some(v);
                break;
            }

            if let Some(v) = target_v {
                alive[shared_pair[0]] = false;
                alive[shared_pair[1]] = false;
                for &dead_fi in &shared_pair {
                    for &vi in &mesh.faces[dead_fi].verts {
                        needs_prune[vi] = true;
                        dirty_v[vi] = true;
                    }
                }
                let moved: SmallVec<[u32; 8]> = std::mem::take(&mut v_faces[u]);
                for fi32 in moved {
                    let fi = fi32 as usize;
                    if !alive[fi] {
                        continue;
                    }
                    for vi in &mut mesh.faces[fi].verts {
                        if *vi == u {
                            *vi = v;
                        } else {
                            dirty_v[*vi] = true;
                        }
                    }
                    v_faces[v].push(fi32);
                }
                dirty_v[v] = true;
                pass_collapsed += 1;
                total_collapsed += 1;
            }
        }
        if pass_collapsed == 0 {
            break;
        }
    }

    if total_collapsed > 0 {
        let mut idx = 0usize;
        mesh.faces.retain(|_| {
            let keep = alive[idx];
            idx += 1;
            keep
        });
        mesh.compact_unused_verts();
    }
}

/// Fast sort-based count of boundary + non-manifold edges (zero HashMaps).
pub(crate) fn count_bad_edges(mesh: &PolyMesh) -> usize {
    if mesh.faces.is_empty() {
        return 1;
    }
    let mut edges: Vec<u64> = Vec::with_capacity(mesh.faces.len() * 3);
    for f in &mesh.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            if u != v {
                let (a, b) = if u < v { (u, v) } else { (v, u) };
                edges.push(((a as u64) << 32) | (b as u64));
            }
        }
    }
    edges.sort_unstable();
    let mut bad = 0usize;
    let mut i = 0;
    let m = edges.len();
    while i < m {
        let e = edges[i];
        let mut j = i + 1;
        while j < m && edges[j] == e {
            j += 1;
        }
        if j - i != 2 {
            bad += 1;
        }
        i = j;
    }
    bad
}

/// Sort-based deterministic opposing/duplicate triangle cancellation (16B packed entries, zero String clones).
pub(crate) fn cancel_opposing_and_dup_tris(mesh: &mut PolyMesh) {
    let mut old_faces: Vec<Option<Face>> = mesh.faces.drain(..).map(Some).collect();
    // Pack ([a, b, c]: [u32; 3], idx_sign: u32) = 16 bytes (half the size of ([usize; 3], u32, i32))
    let mut entries: Vec<([u32; 3], u32)> = Vec::with_capacity(old_faces.len());
    for (idx, opt_f) in old_faces.iter().enumerate() {
        let Some(f) = opt_f.as_ref() else {
            continue;
        };
        if f.verts.len() != 3 {
            continue;
        }
        let [a, b, c] = [f.verts[0], f.verts[1], f.verts[2]];
        if a == b || b == c || c == a {
            continue;
        }
        let (key, sign) = canonical_tri(a, b, c);
        let idx_sign = ((idx as u32) << 1) | if sign > 0 { 1 } else { 0 };
        entries.push(([key[0] as u32, key[1] as u32, key[2] as u32], idx_sign));
    }
    entries.sort_unstable_by(|x, y| x.0.cmp(&y.0).then_with(|| (x.1 >> 1).cmp(&(y.1 >> 1))));

    mesh.faces.reserve(entries.len());
    let mut i = 0;
    while i < entries.len() {
        let key = entries[i].0;
        let rep_idx = (entries[i].1 >> 1) as usize;
        let mut cnt: i32 = if (entries[i].1 & 1) != 0 { 1 } else { -1 };
        let mut j = i + 1;
        while j < entries.len() && entries[j].0 == key {
            cnt += if (entries[j].1 & 1) != 0 { 1 } else { -1 };
            j += 1;
        }
        if cnt != 0 {
            if let Some(mut f) = old_faces[rep_idx].take() {
                let [a, b, c] = [key[0] as usize, key[1] as usize, key[2] as usize];
                f.verts = if cnt > 0 {
                    SmallVec::from_slice(&[a, b, c])
                } else {
                    SmallVec::from_slice(&[a, c, b])
                };
                mesh.faces.push(f);
            }
        }
        i = j;
    }
}

#[inline]
pub(crate) fn canonical_tri(a: usize, b: usize, c: usize) -> ([usize; 3], i32) {
    let rot = if a <= b && a <= c {
        [a, b, c]
    } else if b <= a && b <= c {
        [b, c, a]
    } else {
        [c, a, b]
    };
    if rot[1] < rot[2] {
        (rot, 1)
    } else {
        ([rot[0], rot[2], rot[1]], -1)
    }
}

/// Fast single-pass packed-u64 boundary edge & vertex extraction (zero HashMaps).
pub(crate) fn collect_bad_edges_and_verts(mesh: &PolyMesh) -> (Vec<u64>, Vec<usize>, Vec<bool>) {
    let mut edges: Vec<u64> = Vec::with_capacity(mesh.faces.len() * 3);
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
                edges.push((lo << 32) | hi);
            }
        }
    }
    edges.sort_unstable();
    let mut bad_edges: Vec<u64> = Vec::new();
    let mut bad_verts: Vec<usize> = Vec::new();
    let mut bad_mask = vec![false; mesh.verts.len()];
    let mut i = 0;
    while i < edges.len() {
        let e = edges[i];
        let mut j = i + 1;
        while j < edges.len() && edges[j] == e {
            j += 1;
        }
        if j - i != 2 {
            bad_edges.push(e);
            let u = (e >> 32) as usize;
            let v = (e & 0xFFFF_FFFF) as usize;
            if !bad_mask[u] {
                bad_mask[u] = true;
                bad_verts.push(u);
            }
            if !bad_mask[v] {
                bad_mask[v] = true;
                bad_verts.push(v);
            }
        }
        i = j;
    }
    bad_verts.sort_unstable();
    (bad_edges, bad_verts, bad_mask)
}

pub(crate) struct PtBvhNode {
    aabb: Aabb,
    left: u32,
    right: u32,
    count: u32,
}

/// Compact 3D point-BVH over boundary vertex indices for O(log B + k) T-junction queries.
pub(crate) struct PointBvh {
    nodes: Vec<PtBvhNode>,
    verts: Vec<usize>,
}

impl PointBvh {
    fn build(positions: &[Vec3], indices: &[usize]) -> Self {
        let mut verts = indices.to_vec();
        let mut nodes = Vec::with_capacity(verts.len() / 4 + 1);
        if !verts.is_empty() {
            let len = verts.len();
            Self::build_node(positions, &mut verts, 0, len, &mut nodes);
        }
        Self { nodes, verts }
    }

    fn build_node(
        positions: &[Vec3],
        verts: &mut [usize],
        start: usize,
        end: usize,
        nodes: &mut Vec<PtBvhNode>,
    ) -> u32 {
        let mut aabb = Aabb::empty();
        for &vi in &verts[start..end] {
            aabb.include(positions[vi]);
        }
        let node_idx = nodes.len() as u32;
        let count = end - start;
        if count <= 8 {
            nodes.push(PtBvhNode {
                aabb,
                left: start as u32,
                right: 0,
                count: count as u32,
            });
            return node_idx;
        }
        let ext = aabb.size();
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let mid = start + count / 2;
        verts[start..end].select_nth_unstable_by(mid - start, |&a, &b| {
            let pa = positions[a];
            let pb = positions[b];
            let (ca, cb) = match axis {
                0 => (pa.x, pb.x),
                1 => (pa.y, pb.y),
                _ => (pa.z, pb.z),
            };
            ca.total_cmp(&cb).then_with(|| a.cmp(&b))
        });
        nodes.push(PtBvhNode {
            aabb,
            left: 0,
            right: 0,
            count: 0,
        });
        let left = Self::build_node(positions, verts, start, mid, nodes);
        let right = Self::build_node(positions, verts, mid, end, nodes);
        nodes[node_idx as usize].left = left;
        nodes[node_idx as usize].right = right;
        node_idx
    }

    fn query_aabb(&self, q: &Aabb, pad: f64, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack: SmallVec<[u32; 64]> = SmallVec::new();
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            if !node.aabb.overlaps(q, pad) {
                continue;
            }
            if node.count > 0 {
                let s = node.left as usize;
                let e = s + node.count as usize;
                out.extend_from_slice(&self.verts[s..e]);
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
    }
}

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

/// Fast manifold + consistent-winding check (returns number of bad undirected/unoriented edges).
pub(crate) fn count_bad_or_unoriented_edges(mesh: &PolyMesh) -> usize {
    if mesh.faces.is_empty() {
        return 1;
    }
    // Pack (lo: 31 bits, hi: 32 bits, dir: 1 bit) into a single u64 for 2x faster cache-dense sort.
    let mut half_edges: Vec<u64> = Vec::with_capacity(mesh.faces.len() * 3);
    for f in &mesh.faces {
        let n = f.verts.len();
        for i in 0..n {
            let u = f.verts[i];
            let v = f.verts[(i + 1) % n];
            if u == v {
                continue;
            }
            if u < v {
                half_edges.push(((u as u64) << 33) | ((v as u64) << 1));
            } else {
                half_edges.push(((v as u64) << 33) | ((u as u64) << 1) | 1);
            }
        }
    }
    half_edges.sort_unstable();
    let mut bad = 0usize;
    let mut i = 0;
    let m = half_edges.len();
    while i < m {
        let ek = half_edges[i] >> 1;
        let mut j = i + 1;
        while j < m && (half_edges[j] >> 1) == ek {
            j += 1;
        }
        if (j - i) != 2 || (half_edges[i] ^ half_edges[i + 1]) != 1 {
            bad += 1;
        }
        i = j;
    }
    bad
}
