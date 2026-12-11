//! Connected-component pruning (largest components / per-part preservation).
use crate::mesh::Mesh;
use std::collections::{HashMap, HashSet, VecDeque};

use super::weld::compact_unused_verts;

/// Partition triangles into edge-connected components and keep only the largest `max_keep`
/// components (or all components with at least `min_ratio * total_tris` triangles).
pub fn prune_components(mesh: &mut Mesh, max_keep: Option<usize>, min_ratio: f64) {
    prune_components_ex(mesh, max_keep, min_ratio, false);
}

/// Component pruning with optional `preserve_parts`: when `true`, applies `max_keep` / `min_ratio`
/// independently inside each named sub-part so stray floaters are stripped without deleting smaller
/// legitimate assembly parts.
pub fn prune_components_ex(
    mesh: &mut Mesh,
    max_keep: Option<usize>,
    min_ratio: f64,
    preserve_parts: bool,
) {
    let n = mesh.tris.len();
    if n == 0 {
        return;
    }
    let keep_parts = mesh.has_parts();
    let per_part = preserve_parts && keep_parts;
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(n * 2);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let k = if u < v { (u, v) } else { (v, u) };
            edge_tris.entry(k).or_default().push(ti);
        }
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for ts in edge_tris.values() {
        if ts.len() >= 2 {
            for &a in ts {
                for &b in ts {
                    if a != b && (!per_part || mesh.tri_part[a] == mesh.tri_part[b]) {
                        adj[a].push(b);
                    }
                }
            }
        }
    }

    let mut comp_id = vec![usize::MAX; n];
    let mut comp_sizes: Vec<(usize, usize, u16)> = Vec::new();
    let mut q = VecDeque::new();
    for i in 0..n {
        if comp_id[i] != usize::MAX {
            continue;
        }
        let cid = comp_sizes.len();
        let mut sz = 0usize;
        let pid = if keep_parts { mesh.tri_part[i] } else { 0 };
        comp_id[i] = cid;
        q.push_back(i);
        while let Some(u) = q.pop_front() {
            sz += 1;
            for &v in &adj[u] {
                if comp_id[v] == usize::MAX {
                    comp_id[v] = cid;
                    q.push_back(v);
                }
            }
        }
        comp_sizes.push((cid, sz, pid));
    }

    let mut keep_cids: HashSet<usize> = HashSet::new();
    if per_part {
        let mut by_part: HashMap<u16, Vec<(usize, usize)>> = HashMap::new();
        for (cid, sz, pid) in comp_sizes {
            by_part.entry(pid).or_default().push((cid, sz));
        }
        for (_, mut list) in by_part {
            list.sort_by(|a, b| b.1.cmp(&a.1));
            let part_total: usize = list.iter().map(|(_, s)| *s).sum();
            let min_tris = ((part_total as f64) * min_ratio).ceil() as usize;
            for (rank, &(cid, sz)) in list.iter().enumerate() {
                if let Some(mk) = max_keep {
                    if rank < mk {
                        keep_cids.insert(cid);
                    }
                } else if sz >= min_tris || rank == 0 {
                    keep_cids.insert(cid);
                }
            }
        }
    } else {
        comp_sizes.sort_by(|a, b| b.1.cmp(&a.1));
        let min_tris = ((n as f64) * min_ratio).ceil() as usize;
        for (rank, &(cid, sz, _)) in comp_sizes.iter().enumerate() {
            if let Some(mk) = max_keep {
                if rank < mk {
                    keep_cids.insert(cid);
                }
            } else if sz >= min_tris || rank == 0 {
                keep_cids.insert(cid);
            }
        }
    }

    let keep_uvs = mesh.has_uvs();
    let keep_mats = mesh.has_materials();
    let mut new_tris = Vec::with_capacity(n);
    let mut new_uvs = Vec::new();
    let mut new_mats = Vec::new();
    let mut new_parts = Vec::new();
    for (ti, t) in mesh.tris.iter().copied().enumerate() {
        if keep_cids.contains(&comp_id[ti]) {
            new_tris.push(t);
            if keep_uvs {
                new_uvs.push(mesh.uvs[ti]);
            }
            if keep_mats {
                new_mats.push(mesh.tri_mat[ti]);
            }
            if keep_parts {
                new_parts.push(mesh.tri_part[ti]);
            }
        }
    }
    mesh.tris = new_tris;
    mesh.uvs = new_uvs;
    mesh.tri_mat = new_mats;
    mesh.tri_part = new_parts;
    compact_unused_verts(mesh);
}
