//! Coplanar sliver unfolding and manifold-preserving coplanar simplification.
use super::super::prelude::*;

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
