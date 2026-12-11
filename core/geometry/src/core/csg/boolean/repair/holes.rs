//! Micro-hole sealing and isolated flipped-face correction.
use super::super::prelude::*;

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
