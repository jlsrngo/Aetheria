//! Duplicate/opposing triangle cancellation and bad-edge counting/extraction.
use super::super::prelude::*;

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
